//! Calendar persistence, wall-clock recurrence and iCalendar interoperability.
//! Ported from src/calendar/calendar-{core,ics,store}.js and desktop/calendar.js.
use crate::store::Store;
use anyhow::{Context, Result, bail};
use chrono::{
    DateTime, Datelike, Duration, Local, LocalResult, NaiveDate, NaiveDateTime, Offset, TimeZone,
    Timelike, Utc,
};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};
use std::collections::{BTreeMap, BTreeSet};

const MINUTE: i64 = 60_000;
const DAY: i64 = 86_400_000;
const CODES: [&str; 7] = ["SU", "MO", "TU", "WE", "TH", "FR", "SA"];
fn local_zone() -> Value {
    Value::String("local".into())
}

#[derive(Clone, Debug, Default, Deserialize, Serialize, PartialEq, Eq, PartialOrd, Ord)]
pub struct Wall {
    pub y: i32,
    pub m: u32,
    pub d: u32,
    #[serde(default)]
    pub h: u32,
    #[serde(default)]
    pub mi: u32,
}
impl Wall {
    fn naive(&self) -> Result<NaiveDateTime> {
        NaiveDate::from_ymd_opt(self.y, self.m, self.d)
            .and_then(|d| d.and_hms_opt(self.h, self.mi, 0))
            .context("Invalid calendar day or time")
    }
    fn from_naive(t: NaiveDateTime) -> Self {
        Self {
            y: t.year(),
            m: t.month(),
            d: t.day(),
            h: t.hour(),
            mi: t.minute(),
        }
    }
    pub fn day(&self) -> String {
        format!("{:04}-{:02}-{:02}", self.y, self.m, self.d)
    }
    pub fn time(&self) -> String {
        format!("{:02}:{:02}", self.h, self.mi)
    }
}

#[derive(Clone, Debug, Default, Deserialize, Serialize)]
pub struct ByDay {
    #[serde(default)]
    pub n: i32,
    pub day: u32,
}
#[derive(Clone, Debug, Default, Deserialize, Serialize)]
pub struct Rule {
    pub freq: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub interval: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub count: Option<usize>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub until: Option<i64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub wkst: Option<u32>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub byday: Vec<ByDay>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub bymonthday: Vec<i32>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub bymonth: Vec<i32>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub byyearday: Vec<i32>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub bysetpos: Vec<i32>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub byhour: Vec<i32>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub byminute: Vec<i32>,
}

#[derive(Clone, Debug, Default, Deserialize, Serialize)]
#[serde(default, rename_all = "camelCase")]
pub struct CalendarItem {
    pub id: String,
    pub kind: String,
    pub title: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub note: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub place: Option<String>,
    pub date: Option<String>,
    pub time: Option<String>,
    pub dur: Option<i64>,
    pub days: Option<i64>,
    #[serde(default = "local_zone")]
    pub zone: Value,
    pub rule: Option<Rule>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub exdates: Vec<String>,
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub moved: BTreeMap<String, Value>,
    pub done: bool,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub done_keys: Vec<String>,
    pub remind: Option<i64>,
    pub tag: Option<String>,
    pub priority: u32,
    pub by: String,
    pub chat: Option<String>,
    pub created: i64,
    pub updated: i64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub source: Option<String>,
    #[serde(flatten)]
    pub extra: Map<String, Value>,
}

#[derive(Clone, Debug, Default, Deserialize, Serialize)]
#[serde(default)]
pub struct Calendar {
    pub items: Vec<CalendarItem>,
    pub tags: Vec<Value>,
    pub feeds: Vec<Value>,
    pub sent: BTreeMap<String, i64>,
    pub snoozed: Vec<Value>,
    #[serde(flatten)]
    extra: Map<String, Value>,
    #[serde(skip)]
    feed_cache: BTreeMap<String, Vec<CalendarItem>>,
}

#[derive(Clone, Debug, Serialize)]
pub struct Occurrence {
    pub id: String,
    pub key: String,
    pub day: String,
    pub title: String,
    pub kind: String,
    pub start: i64,
    pub end: i64,
    pub all_day: bool,
    pub done: bool,
    pub tone: String,
    pub priority: u32,
    pub feed: Option<String>,
}
#[derive(Clone, Debug)]
pub struct MonthCell {
    pub date: NaiveDate,
    pub current_month: bool,
    pub today: bool,
}
#[derive(Clone, Debug, Default)]
pub struct ImportReport {
    pub name: String,
    pub zone: String,
    pub added: usize,
    pub skipped: usize,
    pub duplicates: usize,
    pub warnings: Vec<String>,
}

impl Calendar {
    pub fn load(store: &Store) -> Result<Self> {
        let mut calendar: Self = store
            .read("calendar")?
            .map(serde_json::from_value)
            .transpose()
            .context("Invalid calendar store")?
            .unwrap_or_default();
        calendar
            .items
            .retain(|item| !item.id.is_empty() && !item.title.is_empty());
        if let Some(cache) = store.read("calendar-feeds")? {
            calendar.feed_cache =
                serde_json::from_value(cache).context("Invalid calendar feed cache")?;
        }
        Ok(calendar)
    }
    pub fn save(&self, store: &Store) -> Result<()> {
        store.write("calendar", &serde_json::to_value(self)?)?;
        store.write("calendar-feeds", &serde_json::to_value(&self.feed_cache)?)
    }
    pub fn add(&mut self, data: Value) -> Result<String> {
        if self.items.len() >= 5000 {
            bail!("Calendar is full (5000 entries)");
        }
        let item = clean_item(&data, None, &self.tags)?;
        let id = item.id.clone();
        self.items.push(item);
        Ok(id)
    }
    pub fn update(&mut self, id: &str, changes: &Value) -> Result<()> {
        let index = self
            .items
            .iter()
            .position(|item| item.id == id)
            .context("Calendar entry does not exist")?;
        self.items[index] = clean_item(changes, Some(&self.items[index]), &self.tags)?;
        self.sent
            .retain(|key, _| !key.starts_with(&format!("{id}@")));
        Ok(())
    }
    pub fn delete(&mut self, id: &str) -> bool {
        let before = self.items.len();
        self.items.retain(|item| item.id != id);
        self.snoozed
            .retain(|item| item.get("id").and_then(Value::as_str) != Some(id));
        before != self.items.len()
    }
    pub fn set_done(&mut self, id: &str, key: &str, done: bool) -> Result<()> {
        let item = self
            .items
            .iter()
            .find(|item| item.id == id)
            .context("Calendar entry does not exist")?;
        if item.kind != "task" {
            bail!("Only tasks can be completed");
        }
        let changes = if item.rule.is_some() {
            let mut keys = item.done_keys.clone();
            keys.retain(|k| k != key);
            if done {
                keys.push(key.to_owned());
            }
            json!({"doneKeys":keys})
        } else {
            json!({"done":done})
        };
        self.update(id, &changes)
    }
    pub fn events(&self, from: i64, to: i64) -> Result<Vec<Occurrence>> {
        if from > to {
            bail!("Calendar range ends before it starts");
        }
        let mut out = Vec::new();
        for item in &self.items {
            let tone = self
                .tags
                .iter()
                .find(|tag| tag.get("id").and_then(Value::as_str) == item.tag.as_deref())
                .and_then(|t| t.get("tone"))
                .and_then(Value::as_str)
                .unwrap_or("");
            out.extend(occurrences(item, from, to, 400)?.into_iter().map(|mut o| {
                o.tone = tone.to_owned();
                o
            }));
        }
        for feed in &self.feeds {
            if feed.get("on").and_then(Value::as_bool) != Some(true) {
                continue;
            }
            let Some(id) = feed.get("id").and_then(Value::as_str) else {
                continue;
            };
            for entry in self.feed_cache.get(id).into_iter().flatten() {
                for mut time in occurrences(entry, from, to, 200)? {
                    time.id = format!(
                        "{id}:{}",
                        entry
                            .extra
                            .get("uid")
                            .and_then(Value::as_str)
                            .unwrap_or(&entry.title)
                    );
                    time.feed = Some(id.to_owned());
                    time.tone = feed
                        .get("tone")
                        .and_then(Value::as_str)
                        .unwrap_or("")
                        .to_owned();
                    out.push(time);
                }
            }
        }
        out.sort_by(|a, b| {
            b.all_day
                .cmp(&a.all_day)
                .then(a.start.cmp(&b.start))
                .then(a.title.cmp(&b.title))
        });
        Ok(out)
    }
    pub fn import_ics(&mut self, text: &str) -> Result<ImportReport> {
        let parsed = parse_ics(text)?;
        let mut report = ImportReport {
            name: parsed.name,
            zone: parsed.zone,
            skipped: parsed.skipped,
            warnings: parsed.warnings,
            ..Default::default()
        };
        for mut entry in parsed.entries {
            let source = entry
                .extra
                .get("uid")
                .and_then(Value::as_str)
                .filter(|s| !s.is_empty())
                .map(str::to_owned);
            if source
                .as_ref()
                .is_some_and(|uid| self.items.iter().any(|i| i.source.as_ref() == Some(uid)))
            {
                report.duplicates += 1;
                continue;
            }
            if entry.title.is_empty() {
                report.skipped += 1;
                continue;
            }
            if self.items.len() >= 5000 {
                report
                    .warnings
                    .push("Calendar is full; remaining imported entries were not added".into());
                break;
            }
            if entry.zone.is_object()
                && let Some(wall) = entry_wall(&entry)?
            {
                let wall = to_wall(to_moment(&wall, &entry.zone)?, &local_zone())?;
                entry.date = Some(wall.day());
                entry.time = Some(wall.time());
                entry.zone = local_zone();
            }
            let mut data = serde_json::to_value(&entry)?;
            data["by"] = json!("import");
            data["remind"] = entry
                .extra
                .get("alarms")
                .and_then(Value::as_array)
                .and_then(|a| a.first())
                .cloned()
                .unwrap_or(Value::Null);
            let mut adopted = clean_item(&data, None, &self.tags)?;
            adopted.source = source;
            self.items.push(adopted);
            report.added += 1;
        }
        Ok(report)
    }
    pub fn export_ics(&self) -> Result<String> {
        let mut lines = vec![
            "BEGIN:VCALENDAR".to_owned(),
            "VERSION:2.0".into(),
            "PRODID:-//Scoria//Calendar//EN".into(),
            "CALSCALE:GREGORIAN".into(),
        ];
        for item in &self.items {
            let uid = item
                .source
                .clone()
                .unwrap_or_else(|| format!("{}@scoria", item.id));
            export_item(item, &uid, None, &mut lines)?;
            for (key, change) in &item.moved {
                let mut moved = item.clone();
                moved.rule = None;
                moved.exdates.clear();
                moved.moved.clear();
                if let Some(date) = change.get("date").and_then(Value::as_str) {
                    moved.date = Some(date.to_owned());
                }
                if change.get("time").is_some() {
                    moved.time = change
                        .get("time")
                        .and_then(Value::as_str)
                        .map(str::to_owned);
                }
                if let Some(dur) = change.get("dur").and_then(Value::as_i64) {
                    if moved.time.is_none() {
                        moved.days = Some(dur);
                    } else {
                        moved.dur = Some(dur);
                    }
                }
                if let Some(title) = change.get("title").and_then(Value::as_str) {
                    moved.title = title.to_owned();
                }
                let cancelled = change.get("cancelled").and_then(Value::as_bool) == Some(true);
                export_item(
                    &moved,
                    &uid,
                    Some((key, cancelled, item.time.is_none())),
                    &mut lines,
                )?;
            }
        }
        lines.push("END:VCALENDAR".into());
        Ok(lines
            .into_iter()
            .map(|line| fold_line(&line))
            .collect::<Vec<_>>()
            .join("\r\n")
            + "\r\n")
    }
}

pub fn month_cells(year: i32, month: u32, week_start: u32) -> Result<Vec<MonthCell>> {
    if week_start > 6 {
        bail!("First weekday must be between 0 (Sunday) and 6");
    }
    let first = NaiveDate::from_ymd_opt(year, month, 1).context("Invalid calendar month")?;
    let gap = (first.weekday().num_days_from_sunday() + 7 - week_start) % 7;
    let begin = first
        .checked_sub_signed(Duration::days(i64::from(gap)))
        .context("Month is outside the calendar range")?;
    let today = Local::now().date_naive();
    (0..42)
        .map(|n| {
            let date = begin
                .checked_add_signed(Duration::days(n))
                .context("Month is outside the calendar range")?;
            Ok(MonthCell {
                date,
                current_month: date.month() == month,
                today: date == today,
            })
        })
        .collect()
}

fn clean_text(value: &Value, limit: usize) -> String {
    value
        .as_str()
        .unwrap_or("")
        .replace("\r\n", "\n")
        .replace('\r', "\n")
        .trim()
        .chars()
        .take(limit)
        .collect()
}
fn bounded(value: &Value, max: i64) -> Option<i64> {
    value
        .as_f64()
        .filter(|n| n.is_finite() && *n >= 0.)
        .map(|n| (n.round() as i64).min(max))
}
fn clean_item(data: &Value, before: Option<&CalendarItem>, tags: &[Value]) -> Result<CalendarItem> {
    let now = Utc::now().timestamp_millis();
    let mut item = before.cloned().unwrap_or_else(|| CalendarItem {
        id: format!("e{}", uuid::Uuid::new_v4().simple()),
        created: now,
        by: if matches!(
            data.get("by").and_then(Value::as_str),
            Some("agent" | "import")
        ) {
            data["by"].as_str().unwrap_or("user").into()
        } else {
            "user".into()
        },
        chat: data.get("chat").and_then(Value::as_str).map(str::to_owned),
        zone: local_zone(),
        ..Default::default()
    });
    let has = |key: &str| data.get(key).is_some() || before.is_none();
    if has("kind") {
        item.kind = if data["kind"] == "event" {
            "event"
        } else {
            "task"
        }
        .into();
    }
    if has("title") {
        item.title = clean_text(&data["title"], 300);
    }
    if item.title.is_empty() {
        bail!("A calendar entry needs a title");
    }
    for (key, target, limit) in [
        ("note", &mut item.note, 4000),
        ("place", &mut item.place, 300),
    ] {
        if data.get(key).is_some() {
            let text = clean_text(&data[key], limit);
            *target = (!text.is_empty()).then_some(text);
        }
    }
    if has("date") {
        item.date = data["date"]
            .as_str()
            .filter(|s| parse_day(s).is_some())
            .map(str::to_owned);
    }
    if has("time") {
        item.time = if item.date.is_some() {
            data["time"]
                .as_str()
                .filter(|s| parse_time(s).is_some())
                .map(str::to_owned)
        } else {
            None
        };
    }
    if has("dur") {
        item.dur = bounded(&data["dur"], 20160);
    }
    if has("days") {
        item.days = bounded(&data["days"], 366).filter(|n| *n > 1);
    }
    if has("rule") {
        item.rule = if item.date.is_some() {
            clean_rule(&data["rule"])
        } else {
            None
        };
    }
    for (key, target, limit) in [
        ("exdates", &mut item.exdates, 500),
        ("doneKeys", &mut item.done_keys, 1000),
    ] {
        if let Some(values) = data.get(key) {
            let all = values.as_array().map(Vec::as_slice).unwrap_or(&[]);
            *target = all
                .iter()
                .filter_map(Value::as_str)
                .rev()
                .take(limit)
                .map(str::to_owned)
                .collect();
            target.reverse();
        }
    }
    if let Some(moved) = data.get("moved") {
        item.moved = serde_json::from_value(moved.clone()).unwrap_or_default();
    }
    if has("done") {
        item.done = data["done"].as_bool().unwrap_or(false);
    }
    if has("remind") {
        item.remind = bounded(&data["remind"], 20160);
    }
    if has("tag") {
        item.tag = data["tag"]
            .as_str()
            .filter(|id| tags.iter().any(|tag| tag["id"].as_str() == Some(*id)))
            .map(str::to_owned);
    }
    if has("priority") {
        item.priority = data["priority"]
            .as_f64()
            .unwrap_or(0.)
            .round()
            .clamp(0., 3.) as u32;
    }
    if let Some(zone) = data
        .get("zone")
        .and_then(Value::as_str)
        .filter(|s| known_zone(s))
    {
        item.zone = json!(zone);
    }
    if item.kind == "event" && item.date.is_none() {
        item.date = Some(Local::now().format("%Y-%m-%d").to_string());
    }
    if item.date.is_none() {
        item.time = None;
        item.rule = None;
    }
    item.updated = now;
    Ok(item)
}

pub fn parse_day(text: &str) -> Option<NaiveDate> {
    if text.len() != 10 || text.as_bytes()[4] != b'-' || text.as_bytes()[7] != b'-' {
        return None;
    }
    NaiveDate::parse_from_str(text, "%Y-%m-%d")
        .ok()
        .filter(|d| d.format("%Y-%m-%d").to_string() == text)
}
fn parse_time(text: &str) -> Option<(u32, u32)> {
    let (h, m) = text.split_once(':')?;
    if !(1..=2).contains(&h.len()) || m.len() != 2 {
        return None;
    }
    let h = h.parse().ok()?;
    let m = m.parse().ok()?;
    (h < 24 && m < 60).then_some((h, m))
}
fn entry_wall(item: &CalendarItem) -> Result<Option<Wall>> {
    let Some(day) = item.date.as_deref().and_then(parse_day) else {
        return Ok(None);
    };
    let (h, mi) = item.time.as_deref().and_then(parse_time).unwrap_or((0, 0));
    Ok(Some(Wall {
        y: day.year(),
        m: day.month(),
        d: day.day(),
        h,
        mi,
    }))
}
pub fn known_zone(zone: &str) -> bool {
    zone == "local" || zone == "UTC" || zone.parse::<chrono_tz::Tz>().is_ok()
}
fn timestamp(ms: i64) -> Result<DateTime<Utc>> {
    DateTime::from_timestamp_millis(ms.clamp(
        DateTime::<Utc>::MIN_UTC.timestamp_millis() + 2 * DAY,
        DateTime::<Utc>::MAX_UTC.timestamp_millis() - 2 * DAY,
    ))
    .context("Calendar moment is outside its range")
}
fn zone_offset(ms: i64, zone: &Value) -> Result<i32> {
    let date = timestamp(ms)?;
    match zone.as_str().unwrap_or("") {
        "local" | "" if !zone.is_object() => {
            Ok(date.with_timezone(&Local).offset().fix().local_minus_utc() / 60)
        }
        "UTC" => Ok(0),
        name if !name.is_empty() => Ok(date
            .with_timezone(
                &name
                    .parse::<chrono_tz::Tz>()
                    .context("Unknown calendar time zone")?,
            )
            .offset()
            .fix()
            .local_minus_utc()
            / 60),
        _ => described_offset(zone, ms),
    }
}
pub fn to_moment(wall: &Wall, zone: &Value) -> Result<i64> {
    let naive = wall.naive()?;
    let utc = naive.and_utc().timestamp_millis();
    if zone.is_object() {
        return Ok(utc - i64::from(observance_at(zone, wall)?) * MINUTE);
    }
    match zone.as_str().unwrap_or("local") {
        "UTC" => Ok(utc),
        "local" => match Local.from_local_datetime(&naive) {
            LocalResult::Single(t) => Ok(t.timestamp_millis()),
            LocalResult::Ambiguous(a, b) => Ok(a.timestamp_millis().min(b.timestamp_millis())),
            LocalResult::None => Ok(utc - i64::from(zone_offset(utc - DAY, zone)?) * MINUTE),
        },
        name => {
            let zone_parsed = name
                .parse::<chrono_tz::Tz>()
                .context("Unknown calendar time zone")?;
            match zone_parsed.from_local_datetime(&naive) {
                LocalResult::Single(t) => Ok(t.timestamp_millis()),
                LocalResult::Ambiguous(a, b) => Ok(a.timestamp_millis().min(b.timestamp_millis())),
                LocalResult::None => Ok(utc - i64::from(zone_offset(utc - DAY, zone)?) * MINUTE),
            }
        }
    }
}
pub fn to_wall(ms: i64, zone: &Value) -> Result<Wall> {
    let shifted = timestamp(ms)?
        .checked_add_signed(Duration::minutes(i64::from(zone_offset(ms, zone)?)))
        .context("Calendar zone offset overflow")?;
    Ok(Wall::from_naive(shifted.naive_utc()))
}

#[derive(Clone, Debug, Deserialize, Serialize)]
struct Observance {
    start: Wall,
    #[serde(default)]
    rule: Option<Rule>,
    #[serde(default)]
    rdates: Vec<Wall>,
    from: i32,
    to: i32,
}
fn observances(zone: &Value) -> Result<Vec<Observance>> {
    serde_json::from_value(zone.get("observances").cloned().unwrap_or(json!([])))
        .context("Invalid calendar VTIMEZONE observances")
}
fn observance_at(zone: &Value, wall: &Wall) -> Result<i32> {
    let observations = observances(zone)?;
    let mut best: Option<(Wall, i32)> = None;
    for o in &observations {
        let mut starts = if let Some(rule) = &o.rule {
            expand(
                rule,
                &o.start,
                Some(&Wall {
                    y: wall.y - 1,
                    m: 1,
                    d: 1,
                    h: 0,
                    mi: 0,
                }),
                &Wall {
                    y: wall.y + 1,
                    m: 1,
                    d: 1,
                    h: 0,
                    mi: 0,
                },
                4000,
                &json!("UTC"),
            )?
        } else {
            vec![o.start.clone()]
        };
        starts.extend(o.rdates.clone());
        for start in starts {
            if start <= *wall && best.as_ref().is_none_or(|(b, _)| start > *b) {
                best = Some((start, o.to));
            }
        }
    }
    Ok(best.map(|(_, offset)| offset).unwrap_or_else(|| {
        observations
            .iter()
            .min_by_key(|o| o.start.clone())
            .map_or(0, |o| o.from)
    }))
}
fn described_offset(zone: &Value, ms: i64) -> Result<i32> {
    let observations = observances(zone)?;
    for o in &observations {
        let shifted = timestamp(ms)?.naive_utc() + Duration::minutes(i64::from(o.to));
        if observance_at(zone, &Wall::from_naive(shifted))? == o.to {
            return Ok(o.to);
        }
    }
    Ok(observations.first().map_or(0, |o| o.to))
}

fn clean_rule(value: &Value) -> Option<Rule> {
    let mut value = value.clone();
    if let Some(days) = value.get_mut("byday").and_then(Value::as_array_mut) {
        for d in days {
            if d.is_number() {
                *d = json!({"day":d,"n":0});
            }
        }
    }
    let mut r: Rule = serde_json::from_value(value).ok()?;
    if !matches!(r.freq.as_str(), "daily" | "weekly" | "monthly" | "yearly") {
        return None;
    }
    r.interval = r.interval.filter(|n| *n > 1).map(|n| n.min(999));
    r.count = r.count.filter(|n| *n > 0).map(|n| n.min(9999));
    if r.count.is_some() {
        r.until = None;
    }
    r.byday.retain(|d| d.day <= 6);
    for d in &mut r.byday {
        d.n = d.n.clamp(-53, 53);
    }
    for (values, low, high) in [
        (&mut r.bymonthday, -31, 31),
        (&mut r.bymonth, 1, 12),
        (&mut r.byyearday, -366, 366),
        (&mut r.bysetpos, -366, 366),
        (&mut r.byhour, 0, 23),
        (&mut r.byminute, 0, 59),
    ] {
        let mut seen = BTreeSet::new();
        values.retain(|n| *n >= low && *n <= high && (*n != 0 || low == 0) && seen.insert(*n));
    }
    r.wkst = r.wkst.filter(|n| *n <= 6 && *n != 1);
    Some(r)
}
pub fn parse_rule(text: &str, zone: &Value) -> Option<Rule> {
    let mut map = Map::new();
    for part in text.split(';') {
        let (name, value) = part.split_once('=')?;
        let value = value.trim();
        let name = name.trim().to_uppercase();
        match name.as_str() {
            "FREQ" => {
                map.insert("freq".into(), json!(value.to_lowercase()));
            }
            "INTERVAL" | "COUNT" => {
                map.insert(
                    name.to_lowercase(),
                    json!(value.parse::<i64>().unwrap_or(1).max(1)),
                );
            }
            "UNTIL" => {
                if let Some(stamp) = stamp(value, &BTreeMap::new()) {
                    let mut wall = stamp.wall;
                    if stamp.date {
                        wall.h = 23;
                        wall.mi = 59;
                    }
                    let utc = json!("UTC");
                    let when = to_moment(&wall, if stamp.utc { &utc } else { zone }).ok()?
                        + if stamp.date { 59_000 } else { 0 };
                    map.insert("until".into(), json!(when));
                }
            }
            "WKST" => {
                map.insert(
                    "wkst".into(),
                    json!(
                        CODES
                            .iter()
                            .position(|s| *s == value.to_uppercase())
                            .unwrap_or(0)
                    ),
                );
            }
            "BYDAY" => {
                let days: Vec<Value> = value
                    .split(',')
                    .filter_map(|v| {
                        let v = v.trim().to_uppercase();
                        if v.len() < 2 {
                            return None;
                        }
                        let (n, day) = v.split_at(v.len() - 2);
                        let day = CODES.iter().position(|s| *s == day)?;
                        Some(json!({"n":if n.is_empty(){0}else{n.parse::<i32>().ok()?},"day":day}))
                    })
                    .collect();
                map.insert("byday".into(), json!(days));
            }
            "BYMONTHDAY" | "BYMONTH" | "BYYEARDAY" | "BYSETPOS" | "BYHOUR" | "BYMINUTE" => {
                map.insert(
                    name.to_lowercase(),
                    json!(
                        value
                            .split(',')
                            .filter_map(|n| n.parse::<i32>().ok())
                            .collect::<Vec<_>>()
                    ),
                );
            }
            "BYWEEKNO" => return None,
            "BYSECOND" if !value.split(',').all(|n| n.parse::<i32>() == Ok(0)) => return None,
            _ => {}
        }
    }
    clean_rule(&Value::Object(map))
}
pub fn format_rule(rule: &Rule) -> String {
    let mut out = vec![format!("FREQ={}", rule.freq.to_uppercase())];
    if let Some(n) = rule.interval.filter(|n| *n > 1) {
        out.push(format!("INTERVAL={n}"));
    }
    if let Some(n) = rule.count {
        out.push(format!("COUNT={n}"));
    }
    if let Some(ms) = rule.until
        && let Some(t) = DateTime::<Utc>::from_timestamp_millis(ms)
    {
        out.push(format!("UNTIL={}", t.format("%Y%m%dT%H%M%SZ")));
    }
    if !rule.byday.is_empty() {
        out.push(format!(
            "BYDAY={}",
            rule.byday
                .iter()
                .filter(|d| d.day <= 6)
                .map(|d| format!(
                    "{}{}",
                    if d.n == 0 {
                        String::new()
                    } else {
                        d.n.to_string()
                    },
                    CODES[d.day as usize]
                ))
                .collect::<Vec<_>>()
                .join(",")
        ));
    }
    for (key, values) in [
        ("BYMONTHDAY", &rule.bymonthday),
        ("BYMONTH", &rule.bymonth),
        ("BYYEARDAY", &rule.byyearday),
        ("BYSETPOS", &rule.bysetpos),
        ("BYHOUR", &rule.byhour),
        ("BYMINUTE", &rule.byminute),
    ] {
        if !values.is_empty() {
            out.push(format!(
                "{key}={}",
                values
                    .iter()
                    .map(i32::to_string)
                    .collect::<Vec<_>>()
                    .join(",")
            ));
        }
    }
    if let Some(n) = rule.wkst.filter(|n| *n <= 6 && *n != 1) {
        out.push(format!("WKST={}", CODES[n as usize]));
    }
    out.join(";")
}

fn nth<T>(all: &[T], n: i32) -> Option<&T> {
    let at = if n > 0 { n - 1 } else { all.len() as i32 + n };
    usize::try_from(at).ok().and_then(|n| all.get(n))
}
fn month_days(year: i32, month: u32, rule: &Rule, fallback: u32) -> Vec<NaiveDate> {
    let days: Vec<_> = (1..=31)
        .filter_map(|d| NaiveDate::from_ymd_opt(year, month, d))
        .collect();
    if !rule.bymonthday.is_empty() {
        return rule
            .bymonthday
            .iter()
            .filter_map(|n| nth(&days, *n).copied())
            .filter(|d| {
                rule.byday.is_empty()
                    || rule
                        .byday
                        .iter()
                        .any(|b| b.day == d.weekday().num_days_from_sunday())
            })
            .collect();
    }
    if !rule.byday.is_empty() {
        let mut out = Vec::new();
        for by in &rule.byday {
            let all: Vec<_> = days
                .iter()
                .filter(|d| d.weekday().num_days_from_sunday() == by.day)
                .copied()
                .collect();
            if by.n == 0 {
                out.extend(all);
            } else if let Some(day) = nth(&all, by.n) {
                out.push(*day);
            }
        }
        return out;
    }
    NaiveDate::from_ymd_opt(year, month, fallback)
        .into_iter()
        .collect()
}
fn monthday_hits(day: NaiveDate, values: &[i32]) -> bool {
    let total = (1..=31)
        .filter(|d| NaiveDate::from_ymd_opt(day.year(), day.month(), *d).is_some())
        .count() as i32;
    values
        .iter()
        .any(|n| if *n > 0 { *n } else { total + n + 1 } == day.day() as i32)
}
fn period_days(period: NaiveDate, start: NaiveDate, r: &Rule) -> Vec<NaiveDate> {
    let weekday_hits = |d: &NaiveDate| {
        r.byday
            .iter()
            .any(|b| b.day == d.weekday().num_days_from_sunday())
    };
    let month_hits =
        |d: &NaiveDate| r.bymonth.is_empty() || r.bymonth.contains(&(d.month() as i32));
    match r.freq.as_str() {
        "daily" => [period]
            .into_iter()
            .filter(month_hits)
            .filter(|d| r.bymonthday.is_empty() || monthday_hits(*d, &r.bymonthday))
            .filter(|d| r.byday.is_empty() || weekday_hits(d))
            .collect(),
        "weekly" => (0..7)
            .filter_map(|n| period.checked_add_signed(Duration::days(n)))
            .filter(|d| {
                if r.byday.is_empty() {
                    d.weekday() == start.weekday()
                } else {
                    weekday_hits(d)
                }
            })
            .filter(month_hits)
            .collect(),
        "monthly" => {
            if month_hits(&period) {
                month_days(period.year(), period.month(), r, start.day())
            } else {
                vec![]
            }
        }
        "yearly" => {
            let all: Vec<_> = (0..366)
                .filter_map(|n| period.checked_add_signed(Duration::days(n)))
                .take_while(|d| d.year() == period.year())
                .collect();
            if !r.byyearday.is_empty() {
                return r
                    .byyearday
                    .iter()
                    .filter_map(|n| nth(&all, *n).copied())
                    .filter(month_hits)
                    .filter(|d| r.bymonthday.is_empty() || monthday_hits(*d, &r.bymonthday))
                    .filter(|d| r.byday.is_empty() || weekday_hits(d))
                    .collect();
            }
            if !r.bymonth.is_empty() || !r.bymonthday.is_empty() || r.byday.is_empty() {
                let months = if r.bymonth.is_empty() {
                    vec![start.month() as i32]
                } else {
                    r.bymonth.clone()
                };
                let mut rule = r.clone();
                if r.bymonth.is_empty() {
                    for d in &mut rule.byday {
                        d.n = 0;
                    }
                }
                return months
                    .into_iter()
                    .flat_map(|m| month_days(period.year(), m as u32, &rule, start.day()))
                    .collect();
            }
            let mut out = Vec::new();
            for by in &r.byday {
                let days: Vec<_> = all
                    .iter()
                    .filter(|d| d.weekday().num_days_from_sunday() == by.day)
                    .copied()
                    .collect();
                if by.n == 0 {
                    out.extend(days);
                } else if let Some(day) = nth(&days, by.n) {
                    out.push(*day);
                }
            }
            out
        }
        _ => vec![start],
    }
}
pub fn expand(
    rule: &Rule,
    start: &Wall,
    from: Option<&Wall>,
    to: &Wall,
    limit: usize,
    zone: &Value,
) -> Result<Vec<Wall>> {
    if limit == 0 {
        return Ok(vec![]);
    }
    let start_time = start.naive()?;
    let end = to.naive()?;
    let mut out = Vec::new();
    let mut made = 0usize;
    let count = rule.count.unwrap_or(usize::MAX);
    let eligible = |wall: &Wall| -> Result<bool> {
        Ok(wall.naive()? <= end
            && rule
                .until
                .is_none_or(|until| to_moment(wall, zone).is_ok_and(|ms| ms <= until)))
    };
    if !eligible(start)? {
        return Ok(out);
    }
    made += 1;
    if from.is_none_or(|f| start >= f) {
        out.push(start.clone());
    }
    if out.len() >= limit || made >= count {
        return Ok(out);
    }
    let first = start_time.date();
    let wkst = rule.wkst.unwrap_or(1).min(6);
    let step = i64::from(rule.interval.unwrap_or(1).clamp(1, 999));
    let mut period = match rule.freq.as_str() {
        "weekly" => {
            first
                - Duration::days(i64::from(
                    (first.weekday().num_days_from_sunday() + 7 - wkst) % 7,
                ))
        }
        "monthly" => first.with_day(1).context("Invalid month")?,
        "yearly" => NaiveDate::from_ymd_opt(first.year(), 1, 1).context("Invalid year")?,
        _ => first,
    };
    if rule.count.is_none()
        && matches!(rule.freq.as_str(), "daily" | "weekly")
        && let Some(from) = from
    {
        let stride = step * if rule.freq == "weekly" { 7 } else { 1 };
        let periods = (from.naive()?.date() - period)
            .num_days()
            .div_euclid(stride)
            - 1;
        if periods > 0 {
            period = period
                .checked_add_signed(Duration::days(periods * stride))
                .context("Recurrence date overflow")?;
        }
    }
    let hours = if rule.byhour.is_empty() {
        vec![start.h as i32]
    } else {
        rule.byhour.clone()
    };
    let minutes = if rule.byminute.is_empty() {
        vec![start.mi as i32]
    } else {
        rule.byminute.clone()
    };
    for iteration in 0..20000 {
        if iteration > 0 {
            period = match rule.freq.as_str() {
                "daily" => period.checked_add_signed(Duration::days(step)),
                "weekly" => period.checked_add_signed(Duration::days(step * 7)),
                "monthly" => {
                    let m = period.month0() as i64 + step;
                    NaiveDate::from_ymd_opt(
                        period.year() + m.div_euclid(12) as i32,
                        (m.rem_euclid(12) + 1) as u32,
                        1,
                    )
                }
                "yearly" => NaiveDate::from_ymd_opt(period.year() + step as i32, 1, 1),
                _ => return Ok(out),
            }
            .context("Recurrence exceeds the calendar date range")?;
        }
        if period > end.date() {
            break;
        }
        let mut set = Vec::new();
        for day in period_days(period, first, rule) {
            for h in &hours {
                for mi in &minutes {
                    if (0..24).contains(h) && (0..60).contains(mi) {
                        set.push(Wall {
                            y: day.year(),
                            m: day.month(),
                            d: day.day(),
                            h: *h as u32,
                            mi: *mi as u32,
                        });
                    }
                }
            }
        }
        set.sort();
        set.dedup();
        if !rule.bysetpos.is_empty() {
            let all = set;
            set = rule
                .bysetpos
                .iter()
                .filter_map(|n| nth(&all, *n).cloned())
                .collect();
            set.sort();
            set.dedup();
        }
        for wall in set {
            if wall <= *start {
                continue;
            }
            if !eligible(&wall)? || made >= count {
                return Ok(out);
            }
            made += 1;
            if from.is_none_or(|f| wall >= *f) {
                out.push(wall);
            }
            if out.len() >= limit {
                return Ok(out);
            }
        }
    }
    Ok(out)
}

pub fn occurrences(
    item: &CalendarItem,
    from: i64,
    to: i64,
    limit: usize,
) -> Result<Vec<Occurrence>> {
    let Some(start) = entry_wall(item)? else {
        return Ok(vec![]);
    };
    let all_day = item.time.as_deref().and_then(parse_time).is_none();
    let zone = if all_day {
        local_zone()
    } else {
        item.zone.clone()
    };
    let length = if all_day {
        item.days.unwrap_or(1).max(1).saturating_mul(DAY)
    } else {
        item.dur.unwrap_or(60).max(0).saturating_mul(MINUTE)
    };
    let walls = if let Some(rule) = &item.rule {
        expand(
            rule,
            &start,
            Some(&to_wall(
                from.saturating_sub(length).saturating_sub(DAY),
                &zone,
            )?),
            &to_wall(to.saturating_add(DAY), &zone)?,
            limit.saturating_mul(4),
            &zone,
        )?
    } else {
        vec![start]
    };
    let mut out = Vec::new();
    for wall in walls {
        let key = if all_day {
            wall.day()
        } else {
            format!("{}T{}", wall.day(), wall.time())
        };
        if item.exdates.contains(&key) {
            continue;
        }
        let change = item.moved.get(&key);
        if change
            .and_then(|v| v.get("cancelled"))
            .and_then(Value::as_bool)
            == Some(true)
        {
            continue;
        }
        let changed_day = change
            .and_then(|v| v.get("date"))
            .and_then(Value::as_str)
            .and_then(parse_day);
        let changed_time = change.and_then(|v| v.get("time"));
        let parsed_time = changed_time.and_then(Value::as_str).and_then(parse_time);
        let mut at = wall.clone();
        if let Some(date) = changed_day {
            at.y = date.year();
            at.m = date.month();
            at.d = date.day();
        }
        if let Some((h, mi)) = parsed_time {
            at.h = h;
            at.mi = mi;
        }
        let whole = if changed_time.is_some() {
            parsed_time.is_none()
        } else {
            all_day
        };
        if whole {
            at.h = 0;
            at.mi = 0;
        }
        let local = local_zone();
        let begins = to_moment(&at, if whole { &local } else { &zone })?;
        let span = if let Some(dur) = change.and_then(|v| v.get("dur")).and_then(Value::as_i64) {
            if whole {
                dur.max(1).saturating_mul(DAY)
            } else {
                dur.saturating_mul(MINUTE)
            }
        } else if whole && !all_day {
            DAY
        } else {
            length
        };
        let ends = if whole {
            let end = at
                .naive()?
                .date()
                .checked_add_signed(Duration::days(span.div_euclid(DAY)))
                .context("Calendar duration exceeds its date range")?;
            to_moment(
                &Wall {
                    y: end.year(),
                    m: end.month(),
                    d: end.day(),
                    h: 0,
                    mi: 0,
                },
                &local_zone(),
            )?
        } else {
            begins.saturating_add(span)
        };
        if ends < from
            || begins > to
            || (if ends == begins {
                begins < from
            } else {
                ends <= from
            })
        {
            continue;
        }
        let done = item.kind == "task"
            && if item.rule.is_some() {
                item.done_keys.contains(&key)
            } else {
                item.done
            };
        out.push(Occurrence {
            id: item.id.clone(),
            key,
            day: at.day(),
            title: change
                .and_then(|v| v.get("title"))
                .and_then(Value::as_str)
                .filter(|s| !s.is_empty())
                .unwrap_or(&item.title)
                .to_owned(),
            kind: if item.kind.is_empty() {
                "event".into()
            } else {
                item.kind.clone()
            },
            start: begins,
            end: if item.kind == "task" && item.dur.unwrap_or(0) == 0 && !whole {
                begins + 30 * MINUTE
            } else {
                ends
            },
            all_day: whole,
            done,
            tone: String::new(),
            priority: item.priority,
            feed: None,
        });
        if out.len() >= limit {
            break;
        }
    }
    out.sort_by_key(|o| o.start);
    Ok(out)
}

#[derive(Clone, Debug, Default)]
struct Property {
    name: String,
    params: BTreeMap<String, String>,
    value: String,
}
#[derive(Clone, Debug, Default)]
struct Component {
    kind: String,
    props: Vec<Property>,
    children: Vec<Component>,
}
impl Component {
    fn get(&self, name: &str) -> Option<&Property> {
        self.props.iter().find(|p| p.name == name)
    }
}
#[derive(Clone, Debug)]
struct Stamp {
    wall: Wall,
    date: bool,
    utc: bool,
}
fn stamp(value: &str, params: &BTreeMap<String, String>) -> Option<Stamp> {
    let value = value.trim();
    let (day, time) = value
        .split_once('T')
        .map_or((value, None), |(d, t)| (d, Some(t)));
    if day.len() != 8 || !day.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    let date = NaiveDate::parse_from_str(day, "%Y%m%d").ok()?;
    let utc = time.is_some_and(|t| t.ends_with('Z'));
    let time = time.map(|t| t.trim_end_matches('Z'));
    let (h, mi) = if let Some(t) = time {
        if !matches!(t.len(), 4 | 6) || !t.bytes().all(|b| b.is_ascii_digit()) {
            return None;
        }
        let h = t[..2].parse::<u32>().ok()?;
        let mi = t[2..4].parse::<u32>().ok()?;
        if h > 23 || mi > 59 {
            return None;
        }
        (h, mi)
    } else {
        (0, 0)
    };
    Some(Stamp {
        wall: Wall {
            y: date.year(),
            m: date.month(),
            d: date.day(),
            h,
            mi,
        },
        date: time.is_none() || params.get("VALUE").is_some_and(|s| s == "DATE"),
        utc,
    })
}
fn property(line: &str) -> Option<Property> {
    let mut quoted = false;
    let mut at = None;
    for (n, ch) in line.char_indices() {
        if ch == '"' {
            quoted = !quoted;
        } else if ch == ':' && !quoted {
            at = Some(n);
            break;
        }
    }
    let at = at?;
    let mut pieces = Vec::new();
    let mut start = 0;
    quoted = false;
    for (n, ch) in line[..at].char_indices() {
        if ch == '"' {
            quoted = !quoted;
        } else if ch == ';' && !quoted {
            pieces.push(&line[start..n]);
            start = n + 1;
        }
    }
    pieces.push(&line[start..at]);
    let name = pieces.first()?.trim().to_uppercase();
    let params = pieces
        .iter()
        .skip(1)
        .filter_map(|p| p.split_once('='))
        .map(|(k, v)| {
            (
                k.trim().to_uppercase(),
                v.trim().trim_matches('"').to_owned(),
            )
        })
        .collect();
    Some(Property {
        name,
        params,
        value: line[at + 1..].to_owned(),
    })
}
fn unescape(text: &str) -> String {
    let mut out = String::new();
    let mut chars = text.chars();
    while let Some(c) = chars.next() {
        if c == '\\' {
            match chars.next() {
                Some('n' | 'N') => out.push('\n'),
                Some(c @ ('\\' | ';' | ',')) => out.push(c),
                Some(c) => {
                    out.push('\\');
                    out.push(c);
                }
                None => out.push('\\'),
            }
        } else {
            out.push(c);
        }
    }
    out.trim().to_owned()
}
pub fn duration(text: &str) -> Option<i64> {
    let (sign, text) = if let Some(t) = text.strip_prefix('-') {
        (-1, t)
    } else {
        (1, text.strip_prefix('+').unwrap_or(text))
    };
    let text = text.strip_prefix('P')?;
    let mut in_time = false;
    let mut number = String::new();
    let mut total = 0i64;
    for c in text.chars() {
        if c == 'T' && number.is_empty() {
            in_time = true;
            continue;
        }
        if c.is_ascii_digit() {
            number.push(c);
            continue;
        }
        let n = number.parse::<i64>().ok()?;
        number.clear();
        let add = match (c, in_time) {
            ('W', false) => n.checked_mul(10080)?,
            ('D', false) => n.checked_mul(1440)?,
            ('H', true) => n.checked_mul(60)?,
            ('M', true) => n,
            ('S', true) => (n + 30) / 60,
            _ => return None,
        };
        total = total.checked_add(add)?;
    }
    if !number.is_empty() {
        return None;
    }
    Some(sign * total)
}
fn offset_minutes(text: &str) -> i32 {
    let sign = if text.starts_with('-') { -1 } else { 1 };
    let text = text.trim_start_matches(['+', '-']);
    if text.len() < 4 {
        return 0;
    }
    let hours = text
        .get(..2)
        .and_then(|n| n.parse::<i32>().ok())
        .unwrap_or(0);
    let minutes = text
        .get(2..4)
        .and_then(|n| n.parse::<i32>().ok())
        .unwrap_or(0);
    sign * (hours * 60 + minutes)
}
fn windows_zone(zone: &str) -> &str {
    match zone {
        "Romance Standard Time" => "Europe/Paris",
        "W. Europe Standard Time" => "Europe/Berlin",
        "Central Europe Standard Time" => "Europe/Budapest",
        "Central European Standard Time" => "Europe/Warsaw",
        "GMT Standard Time" => "Europe/London",
        "Greenwich Standard Time" => "Atlantic/Reykjavik",
        "FLE Standard Time" => "Europe/Kyiv",
        "E. Europe Standard Time" => "Europe/Chisinau",
        "GTB Standard Time" => "Europe/Bucharest",
        "Russian Standard Time" => "Europe/Moscow",
        "Turkey Standard Time" => "Europe/Istanbul",
        "Israel Standard Time" => "Asia/Jerusalem",
        "Eastern Standard Time" => "America/New_York",
        "Central Standard Time" => "America/Chicago",
        "Mountain Standard Time" => "America/Denver",
        "Pacific Standard Time" => "America/Los_Angeles",
        "Atlantic Standard Time" => "America/Halifax",
        "US Mountain Standard Time" => "America/Phoenix",
        "India Standard Time" => "Asia/Kolkata",
        "China Standard Time" => "Asia/Shanghai",
        "Tokyo Standard Time" => "Asia/Tokyo",
        "Korea Standard Time" => "Asia/Seoul",
        "Singapore Standard Time" => "Asia/Singapore",
        "Arabian Standard Time" => "Asia/Dubai",
        "AUS Eastern Standard Time" => "Australia/Sydney",
        "New Zealand Standard Time" => "Pacific/Auckland",
        "E. South America Standard Time" => "America/Sao_Paulo",
        "Coordinated Universal Time" => "UTC",
        _ => zone,
    }
}
fn zone_of(
    params: &BTreeMap<String, String>,
    fallback: &Value,
    zones: &BTreeMap<String, Value>,
) -> Value {
    let Some(id) = params.get("TZID") else {
        return fallback.clone();
    };
    let id = id.trim_start_matches('/');
    if known_zone(id) {
        json!(id)
    } else if known_zone(windows_zone(id)) {
        json!(windows_zone(id))
    } else {
        zones.get(id).cloned().unwrap_or_else(local_zone)
    }
}
pub struct ParsedCalendar {
    pub name: String,
    pub zone: String,
    pub entries: Vec<CalendarItem>,
    pub skipped: usize,
    pub warnings: Vec<String>,
}
pub fn parse_ics(text: &str) -> Result<ParsedCalendar> {
    if text.len() > 8 * 1024 * 1024 {
        bail!("Calendar file exceeds 8 MiB");
    }
    let normalized = text
        .trim_start_matches('\u{feff}')
        .replace("\r\n", "\n")
        .replace('\r', "\n");
    let mut lines: Vec<String> = Vec::new();
    for line in normalized.lines() {
        if let Some(rest) = line.strip_prefix([' ', '\t']) {
            if let Some(previous) = lines.last_mut() {
                previous.push_str(rest);
            }
        } else if !line.trim().is_empty() {
            lines.push(line.to_owned());
        }
    }
    let mut stack: Vec<Component> = Vec::new();
    let mut entries = Vec::new();
    let mut zones = BTreeMap::new();
    let mut name = String::new();
    let mut zone = String::new();
    for line in lines {
        let Some(p) = property(&line) else {
            continue;
        };
        if p.name == "BEGIN" {
            if stack.len() > 32 {
                bail!("Calendar component nesting exceeds 32");
            }
            stack.push(Component {
                kind: p.value.trim().to_uppercase(),
                ..Default::default()
            });
            continue;
        }
        if p.name == "END" {
            let Some(done) = stack.pop() else {
                continue;
            };
            if let Some(parent) = stack.last_mut() {
                parent.children.push(done.clone());
            }
            if done.kind == "VEVENT" || done.kind == "VTODO" {
                entries.push(done);
            } else if done.kind == "VTIMEZONE"
                && let Some(id) = done.get("TZID")
            {
                let mut os = Vec::new();
                for child in &done.children {
                    if !matches!(child.kind.as_str(), "STANDARD" | "DAYLIGHT") {
                        continue;
                    }
                    let Some(start) = child
                        .get("DTSTART")
                        .and_then(|p| stamp(&p.value, &p.params))
                    else {
                        continue;
                    };
                    let rule = child
                        .get("RRULE")
                        .and_then(|p| parse_rule(&p.value, &json!("UTC")));
                    let rdates = child
                        .props
                        .iter()
                        .filter(|p| p.name == "RDATE")
                        .flat_map(|p| {
                            p.value
                                .split(',')
                                .filter_map(|s| stamp(s, &p.params).map(|s| s.wall))
                        })
                        .collect::<Vec<_>>();
                    os.push(Observance {
                        start: start.wall,
                        rule,
                        rdates,
                        from: child
                            .get("TZOFFSETFROM")
                            .map_or(0, |p| offset_minutes(&p.value)),
                        to: child
                            .get("TZOFFSETTO")
                            .map_or(0, |p| offset_minutes(&p.value)),
                    });
                }
                if !os.is_empty() {
                    zones.insert(
                        id.value.trim().trim_start_matches('/').to_owned(),
                        json!({"observances":os}),
                    );
                }
            }
            continue;
        }
        if let Some(top) = stack.last_mut() {
            if top.kind == "VCALENDAR" {
                if p.name == "X-WR-CALNAME" {
                    name = unescape(&p.value);
                }
                if p.name == "X-WR-TIMEZONE" {
                    zone = p.value.trim().to_owned();
                }
            }
            top.props.push(p);
        }
    }
    let floating = if known_zone(&zone) {
        json!(zone)
    } else {
        local_zone()
    };
    let mut parsed = ParsedCalendar {
        name,
        zone,
        entries: Vec::new(),
        skipped: 0,
        warnings: Vec::new(),
    };
    let mut overrides = Vec::new();
    for c in entries {
        match read_entry(&c, &floating, &zones, &mut parsed.warnings)? {
            Some((item, recurrence, cancelled)) => {
                if let Some(recurrence) = recurrence {
                    overrides.push((item, recurrence, cancelled));
                } else if !cancelled {
                    parsed.entries.push(item);
                }
            }
            None => parsed.skipped += 1,
        }
    }
    for (change, when, cancelled) in overrides {
        let uid = change.extra.get("uid");
        let master = parsed
            .entries
            .iter_mut()
            .find(|e| e.extra.get("uid") == uid && e.rule.is_some());
        if let Some(master) = master {
            let key = key_in(&when, master)?;
            if cancelled {
                master.moved.insert(key, json!({"cancelled":true}));
            } else if let Some(wall) = entry_wall(&change)? {
                let wall = if change.time.is_none() {
                    wall
                } else {
                    to_wall(to_moment(&wall, &change.zone)?, &master.zone)?
                };
                let mut value = json!({"date":wall.day(),"time":if change.time.is_none(){None}else{Some(wall.time())},"dur":if change.time.is_none(){change.days}else{change.dur}});
                if change.title != master.title {
                    value["title"] = json!(change.title);
                }
                master.moved.insert(key, value);
            }
        } else if !cancelled {
            parsed.entries.push(change);
        }
    }
    Ok(parsed)
}
#[derive(Clone)]
struct Recurrence {
    stamp: Stamp,
    zone: Value,
}
fn key_in(when: &Recurrence, master: &CalendarItem) -> Result<String> {
    if when.stamp.date {
        return Ok(when.stamp.wall.day());
    }
    let wall = to_wall(to_moment(&when.stamp.wall, &when.zone)?, &master.zone)?;
    Ok(format!("{}T{}", wall.day(), wall.time()))
}
fn read_entry(
    c: &Component,
    floating: &Value,
    zones: &BTreeMap<String, Value>,
    warnings: &mut Vec<String>,
) -> Result<Option<(CalendarItem, Option<Recurrence>, bool)>> {
    let todo = c.kind == "VTODO";
    let start_prop = c
        .get("DTSTART")
        .or_else(|| if todo { c.get("DUE") } else { None });
    let mut item = CalendarItem {
        kind: if todo { "task" } else { "event" }.into(),
        title: c
            .get("SUMMARY")
            .map_or(String::new(), |p| unescape(&p.value)),
        note: c.get("DESCRIPTION").map(|p| unescape(&p.value)),
        place: c.get("LOCATION").map(|p| unescape(&p.value)),
        done: c
            .get("STATUS")
            .is_some_and(|p| p.value.trim().eq_ignore_ascii_case("COMPLETED"))
            || c.get("COMPLETED").is_some(),
        zone: local_zone(),
        ..Default::default()
    };
    item.extra.insert(
        "uid".into(),
        json!(c.get("UID").map_or("", |p| p.value.trim())),
    );
    let cancelled = c
        .get("STATUS")
        .is_some_and(|p| p.value.trim().eq_ignore_ascii_case("CANCELLED"));
    let Some(start_prop) = start_prop else {
        return Ok(if todo {
            Some((item, None, cancelled))
        } else {
            None
        });
    };
    let Some(start) = stamp(&start_prop.value, &start_prop.params) else {
        return Ok(None);
    };
    item.zone = if start.date {
        local_zone()
    } else if start.utc {
        json!("UTC")
    } else {
        zone_of(&start_prop.params, floating, zones)
    };
    item.date = Some(start.wall.day());
    item.time = (!start.date).then(|| start.wall.time());
    let end_prop = c
        .get(if todo { "DUE" } else { "DTEND" })
        .filter(|p| !std::ptr::eq(*p, start_prop));
    let end = end_prop.and_then(|p| stamp(&p.value, &p.params));
    if start.date {
        item.days = Some(if let Some(end) = end.filter(|s| s.date) {
            (end.wall.naive()?.date() - start.wall.naive()?.date())
                .num_days()
                .max(1)
        } else {
            c.get("DURATION")
                .and_then(|p| duration(&p.value))
                .map_or(1, |n| ((n as f64 / 1440.).round() as i64).max(1))
        });
    } else {
        item.dur = Some(
            if let (Some(end), Some(prop)) = (end.filter(|s| !s.date), end_prop) {
                let zone = if end.utc {
                    json!("UTC")
                } else {
                    zone_of(&prop.params, floating, zones)
                };
                ((to_moment(&end.wall, &zone)? - to_moment(&start.wall, &item.zone)?) / MINUTE)
                    .max(0)
            } else {
                c.get("DURATION")
                    .and_then(|p| duration(&p.value))
                    .unwrap_or(0)
                    .max(0)
            },
        );
    }
    if let Some(p) = c.get("RRULE") {
        item.rule = parse_rule(&p.value, &item.zone);
        if item.rule.is_none() {
            warnings.push(format!("Unsupported RRULE shown once: {}", p.value));
        }
    }
    for p in c.props.iter().filter(|p| p.name == "EXDATE") {
        for value in p.value.split(',') {
            if let Some(s) = stamp(value, &p.params) {
                let zone = if s.utc {
                    json!("UTC")
                } else {
                    zone_of(&p.params, &item.zone, zones)
                };
                item.exdates
                    .push(key_in(&Recurrence { stamp: s, zone }, &item)?);
            }
        }
    }
    let recurrence = c.get("RECURRENCE-ID").and_then(|p| {
        stamp(&p.value, &p.params).map(|s| Recurrence {
            zone: if s.utc {
                json!("UTC")
            } else {
                zone_of(&p.params, &item.zone, zones)
            },
            stamp: s,
        })
    });
    let alarms: Vec<_> = c
        .children
        .iter()
        .filter(|c| c.kind == "VALARM")
        .filter_map(|c| c.get("TRIGGER"))
        .filter(|p| {
            p.params.get("VALUE").is_none_or(|s| s != "DATE-TIME")
                && p.params.get("RELATED").is_none_or(|s| s != "END")
        })
        .filter_map(|p| duration(&p.value))
        .filter(|n| *n <= 0)
        .map(|n| -n)
        .collect();
    if !alarms.is_empty() {
        item.extra.insert("alarms".into(), json!(alarms));
    }
    Ok(Some((item, recurrence, cancelled)))
}
fn escaped(text: &str) -> String {
    text.replace('\\', "\\\\")
        .replace('\r', "")
        .replace('\n', "\\n")
        .replace(';', "\\;")
        .replace(',', "\\,")
}
fn date_property(name: &str, date: &str, time: Option<&str>, zone: &Value) -> Result<String> {
    let day = parse_day(date).context("Cannot export an invalid calendar day")?;
    let Some(time) = time else {
        return Ok(format!("{name};VALUE=DATE:{}", day.format("%Y%m%d")));
    };
    let (h, mi) = parse_time(time).context("Cannot export an invalid calendar time")?;
    let suffix = if zone.as_str() == Some("UTC") {
        "Z"
    } else {
        ""
    };
    let tz = match zone.as_str() {
        Some("UTC" | "local") | None => String::new(),
        Some(name) => format!(";TZID={name}"),
    };
    Ok(format!(
        "{name}{tz}:{}T{h:02}{mi:02}00{suffix}",
        day.format("%Y%m%d")
    ))
}
fn export_item(
    item: &CalendarItem,
    uid: &str,
    recurrence: Option<(&str, bool, bool)>,
    lines: &mut Vec<String>,
) -> Result<()> {
    if item.zone.is_object() {
        bail!("Calendar export needs a named time zone; import described zones before exporting");
    }
    let kind = if item.kind == "task" {
        "VTODO"
    } else {
        "VEVENT"
    };
    lines.push(format!("BEGIN:{kind}"));
    lines.push(format!("UID:{}", escaped(uid)));
    lines.push(format!("SUMMARY:{}", escaped(&item.title)));
    if let Some(note) = &item.note {
        lines.push(format!("DESCRIPTION:{}", escaped(note)));
    }
    if let Some(place) = &item.place {
        lines.push(format!("LOCATION:{}", escaped(place)));
    }
    if let Some(date) = &item.date {
        lines.push(date_property(
            "DTSTART",
            date,
            item.time.as_deref(),
            &item.zone,
        )?);
        if item.time.is_some() {
            lines.push(format!("DURATION:PT{}M", item.dur.unwrap_or(60).max(0)));
        } else {
            let end = parse_day(date)
                .context("Invalid export date")?
                .checked_add_signed(Duration::days(item.days.unwrap_or(1).max(1)))
                .context("Calendar export duration overflow")?;
            lines.push(date_property(
                if kind == "VTODO" { "DUE" } else { "DTEND" },
                &end.format("%Y-%m-%d").to_string(),
                None,
                &item.zone,
            )?);
        }
    }
    if let Some(rule) = &item.rule {
        lines.push(format!("RRULE:{}", format_rule(rule)));
    }
    for key in &item.exdates {
        let (date, time) = key
            .split_once('T')
            .map_or((key.as_str(), None), |(d, t)| (d, Some(t)));
        lines.push(date_property("EXDATE", date, time, &item.zone)?);
    }
    if let Some((key, cancelled, all_day)) = recurrence {
        let (date, time) = key
            .split_once('T')
            .map_or((key, None), |(d, t)| (d, Some(t)));
        lines.push(date_property(
            "RECURRENCE-ID",
            date,
            if all_day { None } else { time },
            &item.zone,
        )?);
        if cancelled {
            lines.push("STATUS:CANCELLED".into());
        }
    }
    if item.done && kind == "VTODO" {
        lines.push("STATUS:COMPLETED".into());
    }
    if let Some(lead) = item.remind {
        lines.extend([
            "BEGIN:VALARM".into(),
            "ACTION:DISPLAY".into(),
            format!("DESCRIPTION:{}", escaped(&item.title)),
            format!("TRIGGER:-PT{lead}M"),
            "END:VALARM".into(),
        ]);
    }
    lines.push(format!("END:{kind}"));
    Ok(())
}
fn fold_line(line: &str) -> String {
    let mut out = String::new();
    let mut bytes = 0;
    for ch in line.chars() {
        if bytes + ch.len_utf8() > 75 {
            out.push_str("\r\n ");
            bytes = 1;
        }
        out.push(ch);
        bytes += ch.len_utf8();
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    fn wall(y: i32, m: u32, d: u32, h: u32, mi: u32) -> Wall {
        Wall { y, m, d, h, mi }
    }
    fn rule_times(text: &str, start: Wall) -> Vec<String> {
        let zone = json!("Europe/Paris");
        expand(
            &parse_rule(text, &zone).unwrap(),
            &start,
            None,
            &wall(2040, 1, 1, 0, 0),
            20,
            &zone,
        )
        .unwrap()
        .iter()
        .map(|w| format!("{} {}", w.day(), w.time()))
        .collect()
    }
    #[test]
    fn rfc_recurrence_examples() {
        assert_eq!(
            rule_times(
                "FREQ=WEEKLY;INTERVAL=2;COUNT=4;BYDAY=TU,SU;WKST=MO",
                wall(1997, 8, 5, 9, 0)
            ),
            [
                "1997-08-05 09:00",
                "1997-08-10 09:00",
                "1997-08-19 09:00",
                "1997-08-24 09:00"
            ]
        );
        assert_eq!(
            rule_times(
                "FREQ=WEEKLY;INTERVAL=2;COUNT=4;BYDAY=TU,SU;WKST=SU",
                wall(1997, 8, 5, 9, 0)
            ),
            [
                "1997-08-05 09:00",
                "1997-08-17 09:00",
                "1997-08-19 09:00",
                "1997-08-31 09:00"
            ]
        );
        assert_eq!(
            rule_times(
                "FREQ=MONTHLY;BYMONTHDAY=15,30;COUNT=5",
                wall(2007, 1, 15, 9, 0)
            ),
            [
                "2007-01-15 09:00",
                "2007-01-30 09:00",
                "2007-02-15 09:00",
                "2007-03-15 09:00",
                "2007-03-30 09:00"
            ]
        );
        assert_eq!(
            rule_times(
                "FREQ=MONTHLY;BYDAY=MO,TU,WE,TH,FR;BYSETPOS=-1;COUNT=3",
                wall(1997, 9, 30, 9, 0)
            ),
            ["1997-09-30 09:00", "1997-10-31 09:00", "1997-11-28 09:00"]
        );
        assert_eq!(
            rule_times("FREQ=MONTHLY;BYDAY=1FR;COUNT=3", wall(1997, 9, 5, 9, 0)),
            ["1997-09-05 09:00", "1997-10-03 09:00", "1997-11-07 09:00"]
        );
        assert_eq!(
            rule_times(
                "FREQ=MONTHLY;BYMONTHDAY=-1;COUNT=3",
                wall(2026, 1, 31, 10, 0)
            ),
            ["2026-01-31 10:00", "2026-02-28 10:00", "2026-03-31 10:00"]
        );
        assert_eq!(
            rule_times("FREQ=YEARLY;COUNT=3", wall(2024, 2, 29, 12, 0)),
            ["2024-02-29 12:00", "2028-02-29 12:00", "2032-02-29 12:00"]
        );
        assert_eq!(
            rule_times(
                "FREQ=DAILY;UNTIL=20261127T080000Z",
                wall(2026, 11, 24, 9, 0)
            ),
            [
                "2026-11-24 09:00",
                "2026-11-25 09:00",
                "2026-11-26 09:00",
                "2026-11-27 09:00"
            ]
        );
        assert_eq!(
            rule_times("FREQ=WEEKLY;BYDAY=MO;COUNT=2", wall(2026, 11, 24, 9, 0)),
            ["2026-11-24 09:00", "2026-11-30 09:00"]
        );
    }
    #[test]
    fn rule_format_and_unsupported() {
        let zone = json!("UTC");
        assert_eq!(
            format_rule(&parse_rule("FREQ=MONTHLY;INTERVAL=2;BYDAY=-1FR;COUNT=5", &zone).unwrap()),
            "FREQ=MONTHLY;INTERVAL=2;COUNT=5;BYDAY=-1FR"
        );
        assert!(parse_rule("FREQ=YEARLY;BYWEEKNO=20", &zone).is_none());
        assert!(parse_rule("FREQ=DAILY;BYSECOND=0", &zone).is_some());
        assert!(parse_rule("FREQ=DAILY;BYSECOND=30", &zone).is_none());
    }
    #[test]
    fn named_zones_dst_gap_and_fold() {
        let paris = json!("Europe/Paris");
        assert_eq!(
            timestamp(to_moment(&wall(2026, 3, 29, 2, 30), &paris).unwrap())
                .unwrap()
                .to_rfc3339(),
            "2026-03-29T01:30:00+00:00"
        );
        assert_eq!(
            timestamp(to_moment(&wall(2026, 10, 25, 2, 30), &paris).unwrap())
                .unwrap()
                .to_rfc3339(),
            "2026-10-25T00:30:00+00:00"
        );
        assert_eq!(
            timestamp(to_moment(&wall(2026, 11, 24, 9, 0), &json!("America/New_York")).unwrap())
                .unwrap()
                .to_rfc3339(),
            "2026-11-24T14:00:00+00:00"
        );
        let rule = parse_rule("FREQ=DAILY;COUNT=4", &paris).unwrap();
        let times = expand(
            &rule,
            &wall(2026, 3, 27, 9, 0),
            None,
            &wall(2026, 4, 1, 0, 0),
            10,
            &paris,
        )
        .unwrap();
        let hours: Vec<_> = times
            .iter()
            .map(|w| timestamp(to_moment(w, &paris).unwrap()).unwrap().hour())
            .collect();
        assert_eq!(hours, [8, 8, 7, 7]);
    }
    #[test]
    fn recurrence_exclusions_moves_and_cancellation() {
        let item:CalendarItem=serde_json::from_value(json!({"id":"e","title":"Run","date":"2026-11-24","time":"08:00","zone":"UTC","dur":15,"rule":{"freq":"daily","count":4},"moved":{"2026-11-25T08:00":{"time":"10:30"},"2026-11-26T08:00":{"cancelled":true}},"exdates":["2026-11-27T08:00"]})).unwrap();
        let list = occurrences(
            &item,
            to_moment(&wall(2026, 11, 23, 0, 0), &json!("UTC")).unwrap(),
            to_moment(&wall(2026, 11, 30, 0, 0), &json!("UTC")).unwrap(),
            10,
        )
        .unwrap();
        assert_eq!(list.len(), 2);
        assert_eq!(list[1].key, "2026-11-25T08:00");
        assert_eq!(
            to_wall(list[1].start, &json!("UTC")).unwrap().time(),
            "10:30"
        );
    }
    #[test]
    fn month_grid_and_validation() {
        let cells = month_cells(2026, 11, 1).unwrap();
        assert_eq!(cells.len(), 42);
        assert_eq!(cells[0].date.to_string(), "2026-10-26");
        assert_eq!(cells.iter().filter(|c| c.current_month).count(), 30);
        assert!(month_cells(2026, 13, 1).is_err());
        assert!(parse_day("2026-02-30").is_none());
    }
    #[test]
    fn ics_import_escape_fold_exdate_move_alarm_and_roundtrip() {
        let source = "BEGIN:VCALENDAR\r\nVERSION:2.0\r\nX-WR-CALNAME:Work\r\nX-WR-TIMEZONE:Europe/Paris\r\nBEGIN:VEVENT\r\nUID:standup@google.com\r\nDTSTART;TZID=Europe/Paris:20261102T100000\r\nDTEND;TZID=Europe/Paris:20261102T103000\r\nRRULE:FREQ=WEEKLY;BYDAY=MO,WE\r\nEXDATE;TZID=Europe/Paris:20261125T100000\r\nSUMMARY:Standup\\, team\r\nDESCRIPTION:Link: https://meet.example/abc\\nSecond line\r\nBEGIN:VALARM\r\nTRIGGER:-PT10M\r\nEND:VALARM\r\nEND:VEVENT\r\nBEGIN:VEVENT\r\nUID:standup@google.com\r\nDTSTART;TZID=Europe/Paris:20261130T113000\r\nDTEND;TZID=Europe/Paris:20261130T120000\r\nRECURRENCE-ID;TZID=Europe/Paris:20261130T100000\r\nSUMMARY:Standup (moved)\r\nEND:VEVENT\r\nBEGIN:VEVENT\r\nUID:trip@google.com\r\nDTSTART;VALUE=DATE:20261128\r\nDTEND;VALUE=DATE:20261130\r\nSUMMARY:Trip to Lyon\r\nEND:VEVENT\r\nEND:VCALENDAR\r\n";
        let parsed = parse_ics(source).unwrap();
        assert_eq!(parsed.entries.len(), 2);
        assert_eq!(parsed.name, "Work");
        let event = &parsed.entries[0];
        assert_eq!(event.title, "Standup, team");
        assert_eq!(
            event.note.as_deref(),
            Some("Link: https://meet.example/abc\nSecond line")
        );
        assert_eq!(event.dur, Some(30));
        assert_eq!(event.extra["alarms"], json!([10]));
        assert_eq!(event.moved["2026-11-30T10:00"]["time"], "11:30");
        assert_eq!(parsed.entries[1].days, Some(2));
        let mut calendar = Calendar::default();
        assert_eq!(calendar.import_ics(source).unwrap().added, 2);
        assert_eq!(calendar.import_ics(source).unwrap().duplicates, 2);
        let exported = calendar.export_ics().unwrap();
        let again = parse_ics(&exported).unwrap();
        assert_eq!(again.entries.len(), 2);
        assert_eq!(again.entries[0].moved["2026-11-30T10:00"]["time"], "11:30");
        assert_eq!(again.entries[0].exdates, ["2026-11-25T10:00"]);
        let folded = fold_line(&format!("SUMMARY:{}", "漢🙂".repeat(40)));
        assert!(folded.split("\r\n").all(|l| l.len() <= 75));
        assert_eq!(
            unescape("one\\nTwo\\, three\\; four\\\\five"),
            "one\nTwo, three; four\\five"
        );
    }
    #[test]
    fn outlook_described_zone_and_tasks() {
        let text = "BEGIN:VCALENDAR\nBEGIN:VTIMEZONE\nTZID:Some Odd Zone\nBEGIN:STANDARD\nDTSTART:16010101T030000\nTZOFFSETFROM:+0200\nTZOFFSETTO:+0100\nRRULE:FREQ=YEARLY;BYDAY=-1SU;BYMONTH=10\nEND:STANDARD\nBEGIN:DAYLIGHT\nDTSTART:16010101T020000\nTZOFFSETFROM:+0100\nTZOFFSETTO:+0200\nRRULE:FREQ=YEARLY;BYDAY=-1SU;BYMONTH=3\nEND:DAYLIGHT\nEND:VTIMEZONE\nBEGIN:VEVENT\nDTSTART;TZID=\"Some Odd Zone\":20260710T090000\nDURATION:PT45M\nUID:odd\nSUMMARY:Odd zone\nEND:VEVENT\nBEGIN:VEVENT\nDTSTART;TZID=Romance Standard Time:20261124T090000\nSUMMARY:Windows zone\nEND:VEVENT\nBEGIN:VTODO\nUID:todo\nSUMMARY:Report\nDUE;VALUE=DATE:20261127\nEND:VTODO\nBEGIN:VEVENT\nDTSTART:20261127T090000Z\nSUMMARY:Cancelled\nSTATUS:CANCELLED\nEND:VEVENT\nEND:VCALENDAR";
        let p = parse_ics(text).unwrap();
        assert_eq!(p.entries.len(), 3);
        let odd = &p.entries[0];
        assert_eq!(odd.dur, Some(45));
        assert_eq!(
            timestamp(to_moment(&entry_wall(odd).unwrap().unwrap(), &odd.zone).unwrap())
                .unwrap()
                .to_rfc3339(),
            "2026-07-10T07:00:00+00:00"
        );
        assert_eq!(p.entries[1].zone, json!("Europe/Paris"));
        assert_eq!(p.entries[2].kind, "task");
        assert_eq!(p.entries[2].date.as_deref(), Some("2026-11-27"));
    }
    #[test]
    fn persistent_compatibility_and_mutations() {
        let root =
            std::env::temp_dir().join(format!("scoria-calendar-test-{}", uuid::Uuid::new_v4()));
        let store = Store::new(root.clone());
        let mut c = Calendar::default();
        let id=c.add(json!({"kind":"task","title":"Call","date":"2026-11-24","time":"09:00","zone":"UTC","rule":{"freq":"weekly"}})).unwrap();
        c.set_done(&id, "2026-11-24T09:00", true).unwrap();
        c.save(&store).unwrap();
        let loaded = Calendar::load(&store).unwrap();
        assert_eq!(loaded.items[0].done_keys, ["2026-11-24T09:00"]);
        assert_eq!(
            store.read("calendar").unwrap().unwrap()["items"][0]["doneKeys"],
            json!(["2026-11-24T09:00"])
        );
        assert!(c.add(json!({"title":" "})).is_err());
        c.update(&id, &json!({"title":"Changed"})).unwrap();
        assert_eq!(c.items[0].title, "Changed");
        assert!(c.delete(&id));
        assert!(!c.delete(&id));
        std::fs::remove_dir_all(root).unwrap();
    }
    #[test]
    fn duration_and_empty_invalid_input() {
        assert_eq!(duration("-PT10M"), Some(-10));
        assert_eq!(duration("P2DT1H30M"), Some(2970));
        assert_eq!(duration("PT30S"), Some(1));
        assert_eq!(duration("bad"), None);
        assert!(parse_ics("hello\nworld").unwrap().entries.is_empty());
    }
}
