//! JavaScript value coercion used by characterized provider and catalogue helpers.
use serde_json::{Value, json};
pub fn truthy(value: &Value) -> bool {
    match value {
        Value::Null => false,
        Value::Bool(v) => *v,
        Value::Number(n) => n.as_f64().is_some_and(|n| n != 0.),
        Value::String(v) => !v.is_empty(),
        _ => true,
    }
}
pub fn string(value: &Value) -> String {
    match value {
        Value::String(v) => v.clone(),
        Value::Null => "null".into(),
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
        Value::Object(_) => "[object Object]".into(),
        _ => value.to_string(),
    }
}
pub(crate) fn trim(text: &str) -> &str {
    text.trim_matches(|c: char| (c.is_whitespace() && c != '\u{85}') || c == '\u{feff}')
}
pub(crate) fn numeric(value: Option<&Value>) -> Option<f64> {
    match value? {
        Value::Null => Some(0.),
        Value::Bool(v) => Some(if *v { 1. } else { 0. }),
        Value::Number(v) => v.as_f64(),
        Value::Array(_) => numeric(Some(&json!(string(value?)))),
        Value::String(raw) => {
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
        _ => None,
    }
}
pub fn number(n: f64) -> Value {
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
pub fn normalized(value: Value) -> Value {
    match value {
        Value::Number(ref n) => number(n.as_f64().unwrap_or_default()),
        Value::Array(values) => Value::Array(values.into_iter().map(normalized).collect()),
        Value::Object(map) => {
            Value::Object(map.into_iter().map(|(k, v)| (k, normalized(v))).collect())
        }
        _ => value,
    }
}
