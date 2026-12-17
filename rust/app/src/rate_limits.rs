//! Source response-header parsing and Usage.rates normalization.
use chrono::{DateTime, Datelike, Local, NaiveDate, NaiveDateTime, TimeZone, Utc};
use regex::Regex;
use serde_json::{Value, json};
use std::sync::LazyLock;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Style {
    OpenAi,
    DeepSeek,
}
pub fn from_headers(headers: &reqwest::header::HeaderMap, style: Style) -> Option<Value> {
    parse_at(
        |name| {
            let values = headers
                .get_all(name)
                .iter()
                .map(|header| header.to_str().ok())
                .collect::<Option<Vec<_>>>()?;
            (!values.is_empty()).then(|| values.join(", "))
        },
        style,
        Utc::now().timestamp_millis(),
    )
}
pub fn parse_at(
    mut get: impl FnMut(&str) -> Option<String>,
    style: Style,
    now: i64,
) -> Option<Value> {
    let mut out = serde_json::Map::new();
    for name in ["requests", "tokens"] {
        let left = get(&format!("x-ratelimit-remaining-{name}"))
            .and_then(|raw| numeric(&raw))
            .filter(|n| n.is_finite());
        let Some(left) = left else { continue };
        let limit = get(&format!("x-ratelimit-limit-{name}"))
            .and_then(|raw| numeric(&raw))
            .filter(|n| n.is_finite());
        let raw = get(&format!("x-ratelimit-reset-{name}"));
        let seconds = raw
            .as_deref()
            .map(|raw| reset_seconds(raw, style, now))
            .unwrap_or(0.);
        let mut row = json!({"left":number(left),"limit":limit.map(number)});
        match style {
            Style::OpenAi => {
                let rounded = seconds.round();
                if rounded > 0. {
                    row["resetAfterSec"] = number(rounded);
                }
            }
            Style::DeepSeek => {
                if seconds > 0. {
                    row["resetAfterSec"] = number(seconds.round());
                }
            }
        }
        out.insert(name.into(), row);
    }
    (!out.is_empty()).then_some(Value::Object(out))
}
fn whitespace(c: char) -> bool {
    (c.is_whitespace() && c != '\u{85}') || c == '\u{feff}'
}
fn trim(text: &str) -> &str {
    text.trim_matches(whitespace)
}
fn numeric(raw: &str) -> Option<f64> {
    let raw = trim(raw);
    if raw.is_empty() {
        return Some(0.);
    }
    for (prefix, radix) in [
        ("0x", 16),
        ("0X", 16),
        ("0o", 8),
        ("0O", 8),
        ("0b", 2),
        ("0B", 2),
    ] {
        if let Some(digits) = raw.strip_prefix(prefix) {
            if digits.is_empty() {
                return None;
            }
            return digits.chars().try_fold(0., |n, c| {
                Some(n * f64::from(radix) + f64::from(c.to_digit(radix)?))
            });
        }
    }
    if matches!(raw, "Infinity" | "+Infinity") {
        return Some(f64::INFINITY);
    }
    if raw == "-Infinity" {
        return Some(f64::NEG_INFINITY);
    }
    if raw.to_ascii_lowercase().contains("inf") {
        return None;
    }
    raw.parse().ok().filter(|n: &f64| !n.is_nan())
}
fn number(n: f64) -> Value {
    if n.fract() == 0. {
        if n >= 0. && n < u64::MAX as f64 {
            return json!(n as u64);
        }
        if n >= i64::MIN as f64 && n < i64::MAX as f64 {
            return json!(n as i64);
        }
    }
    json!(n)
}
fn reset_seconds(raw: &str, style: Style, now: i64) -> f64 {
    static SECONDS: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"^[0-9]+(?:\.[0-9]+)?$").unwrap());
    static DURATION: LazyLock<Regex> = LazyLock::new(|| {
        let space = r"[\t\n\x0b\x0c\r \u{a0}\u{1680}\u{2000}-\u{200a}\u{2028}\u{2029}\u{202f}\u{205f}\u{3000}\u{feff}]*";
        Regex::new(&format!(
            r"^(?:([0-9]+)d)?{space}(?:([0-9]+)h)?{space}(?:([0-9]+)m)?{space}(?:([0-9.]+)s)?$"
        ))
        .unwrap()
    });
    let raw = trim(raw);
    if SECONDS.is_match(raw) {
        return numeric(raw).unwrap_or(0.);
    }
    if style == Style::DeepSeek {
        return 0.;
    }
    if let Some(parts) = DURATION.captures(raw)
        && (1..=4).any(|at| parts.get(at).is_some())
    {
        return [86400., 3600., 60., 1.]
            .into_iter()
            .enumerate()
            .map(|(at, multiplier)| {
                parts
                    .get(at + 1)
                    .and_then(|s| numeric(s.as_str()))
                    .unwrap_or(0.)
                    * multiplier
            })
            .sum();
    }
    date_millis(raw)
        .map(|at| ((at as f64 - now as f64) / 1000.).max(0.))
        .unwrap_or(0.)
}
fn date_millis(raw: &str) -> Option<i64> {
    static ISO: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r"^([+-][0-9]{6}|[0-9]{4})-([0-9]{2})(?:-([0-9]{2}))?(?:T([0-9]{2}):([0-9]{2})(?::([0-9]{2})(?:\.([0-9]+))?)?(Z|[+-][0-9]{2}:?[0-9]{2})?)?$").unwrap()
    });
    if let Some(parts) = ISO.captures(raw) {
        if &parts[1] == "-000000" {
            return None;
        }
        let year = parts[1].parse::<i32>().ok()?;
        let month = parts[2].parse::<u32>().ok()?;
        let day = parts
            .get(3)
            .map(|v| v.as_str().parse::<u32>())
            .transpose()
            .ok()?
            .unwrap_or(1);
        if !(1..=31).contains(&day) {
            return None;
        }
        let date = NaiveDate::from_ymd_opt(year, month, 1)?
            .checked_add_signed(chrono::Duration::days(i64::from(day) - 1))?;
        let Some(hour) = parts.get(4) else {
            return date
                .and_hms_opt(0, 0, 0)
                .map(|date| Utc.from_utc_datetime(&date).timestamp_millis());
        };
        let hour = hour.as_str().parse::<u32>().ok()?;
        let minute = parts[5].parse::<u32>().ok()?;
        let second = parts
            .get(6)
            .map(|v| v.as_str().parse::<u32>())
            .transpose()
            .ok()?
            .unwrap_or(0);
        let fraction = parts.get(7).map_or("", |v| v.as_str());
        let millis = format!("{:0<3}", fraction.chars().take(3).collect::<String>())
            .parse::<u32>()
            .ok()?;
        if hour > 24
            || minute > 59
            || second > 59
            || hour == 24 && (minute != 0 || second != 0 || fraction.bytes().any(|b| b != b'0'))
        {
            return None;
        }
        let date = date
            .and_hms_milli_opt(hour % 24, minute, second, millis)?
            .checked_add_signed(chrono::Duration::days(i64::from(hour == 24)))?;
        match parts.get(8).map(|v| v.as_str()) {
            Some("Z") => return Some(Utc.from_utc_datetime(&date).timestamp_millis()),
            Some(zone) => {
                let digits = zone[1..].replace(':', "");
                let hours = digits[..2].parse::<i64>().ok()?;
                let minutes = digits[2..].parse::<i64>().ok()?;
                if hours > 23 || minutes > 59 {
                    return None;
                }
                let seconds =
                    (hours * 60 + minutes) * 60 * if zone.starts_with('-') { -1 } else { 1 };
                return Some(date.and_utc().timestamp_millis() - seconds * 1000);
            }
            None => return local_millis(date),
        }
    }
    if let Ok(date) = DateTime::parse_from_rfc3339(raw) {
        return Some(date.timestamp_millis());
    }
    if let Ok(date) = DateTime::parse_from_rfc2822(raw) {
        return Some(date.timestamp_millis());
    }
    // V8 ignores a weekday label when parsing these HTTP-date forms.
    let without_weekday = raw.split_once(',').map_or(raw, |(_, tail)| trim(tail));
    if let Ok(date) = DateTime::parse_from_rfc2822(without_weekday) {
        return Some(date.timestamp_millis());
    }
    for format in ["%d-%b-%y %H:%M:%S GMT", "%d-%b-%Y %H:%M:%S GMT"] {
        if let Ok(mut date) = NaiveDateTime::parse_from_str(without_weekday, format) {
            if format.contains("%y") && date.year() >= 2050 {
                date = date.with_year(date.year() - 100)?;
            }
            return Some(Utc.from_utc_datetime(&date).timestamp_millis());
        }
    }
    for format in ["%Y-%m-%d", "%m/%d/%Y", "%Y/%m/%d", "%b %e %Y", "%B %e, %Y"] {
        if let Ok(date) = NaiveDate::parse_from_str(raw, format) {
            return local_millis(date.and_hms_opt(0, 0, 0)?);
        }
    }
    for format in [
        "%Y-%m-%dT%H:%M:%S%.f",
        "%Y-%m-%d %H:%M:%S%.f",
        "%a %b %e %H:%M:%S %Y",
    ] {
        if let Ok(date) = NaiveDateTime::parse_from_str(raw, format) {
            return local_millis(date);
        }
    }
    None
}
fn local_millis(date: NaiveDateTime) -> Option<i64> {
    let date =
        DateTime::<Utc>::from_timestamp_millis(date.and_utc().timestamp_millis())?.naive_utc();
    let direct = Local.from_local_datetime(&date).earliest();
    let guess = direct.as_ref().map_or_else(
        || date.and_utc().timestamp_millis(),
        DateTime::timestamp_millis,
    );
    let mut first = direct.map(|at| at.timestamp_millis());
    // Some system local-time resolvers return one side of a repeated clock.
    // Verify adjacent UTC offsets so Date.parse's first occurrence is retained.
    for hours in [-48, -24, 0, 24, 48] {
        let sample = Local
            .timestamp_millis_opt(guess + hours * 3600000)
            .single()?;
        let candidate =
            date.and_utc().timestamp_millis() - i64::from(sample.offset().local_minus_utc()) * 1000;
        if Local
            .timestamp_millis_opt(candidate)
            .single()?
            .naive_local()
            == date
        {
            first = Some(first.map_or(candidate, |previous| previous.min(candidate)));
        }
    }
    if first.is_some() {
        return first;
    }
    // Date.parse advances a local clock through a skipped DST interval using
    // the preceding offset, while an ambiguous repeated clock picks the first.
    for hours in 1..=48 {
        let before = date.checked_sub_signed(chrono::Duration::hours(hours))?;
        if let Some(at) = Local.from_local_datetime(&before).earliest() {
            return Some(
                date.and_utc().timestamp_millis() - i64::from(at.offset().local_minus_utc()) * 1000,
            );
        }
    }
    None
}
fn value_number(value: Option<&Value>) -> Option<f64> {
    match value? {
        Value::Null => Some(0.),
        Value::Bool(v) => Some(if *v { 1. } else { 0. }),
        Value::Number(v) => v.as_f64(),
        Value::String(v) => numeric(v),
        Value::Array(values) => numeric(
            &values
                .iter()
                .map(|v| {
                    if v.is_null() {
                        String::new()
                    } else {
                        string(v)
                    }
                })
                .collect::<Vec<_>>()
                .join(","),
        ),
        _ => None,
    }
}
fn string(value: &Value) -> String {
    match value {
        Value::String(v) => v.clone(),
        Value::Object(_) => "[object Object]".into(),
        Value::Array(values) => values
            .iter()
            .map(|v| {
                if v.is_null() {
                    String::new()
                } else {
                    string(v)
                }
            })
            .collect::<Vec<_>>()
            .join(","),
        _ => value.to_string(),
    }
}
pub fn clean(value: &Value, at: i64) -> Option<Value> {
    let mut rows = serde_json::Map::new();
    for key in ["requests", "tokens"] {
        let Some(row) = value.get(key) else { continue };
        let Some(left) = value_number(row.get("left")).filter(|n| n.is_finite()) else {
            continue;
        };
        let limit = value_number(row.get("limit")).filter(|n| n.is_finite());
        let reset = value_number(row.get("resetAfterSec"))
            .filter(|n| *n > 0.)
            .unwrap_or(0.);
        rows.insert(key.into(),json!({"left":number(left),"limit":limit.map(number),"resetAfterSec":number(reset),"at":at}));
    }
    (!rows.is_empty()).then_some(Value::Object(rows))
}
