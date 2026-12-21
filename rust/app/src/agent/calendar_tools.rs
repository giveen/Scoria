//! Native calendar agent tool and coming-week note, ported from
//! `src/calendar/calendar-agent.js` and `src/calendar/calendar-store.js`.
//! Calendar changes stay in the user's own store; agent writes share the app's
//! Store lock with the UI. User-owned entries still require approval for edit,
//! move and remove in every mode except Full.
use super::*;
use crate::calendar::{
    Calendar, CalendarItem, Occurrence, Wall, occurrences, parse_day, to_moment, to_wall,
};
use chrono::{Datelike, Duration as ChronoDuration, Local, NaiveDate};
use serde_json::{Map, Value, json};

const AHEAD: i64 = 7;
const DAY: i64 = 86_400_000;
const MINUTE: i64 = 60_000;
const MOST_LINES: usize = 80;
const MOST_UNDATED: usize = 25;
const MOST_FOUND: usize = 60;
const MOST_TITLE: usize = 200;
const MOST_NOTE: usize = 2000;
const CODES: [&str; 7] = ["sun", "mon", "tue", "wed", "thu", "fri", "sat"];
const TONES: [&str; 7] = [
    "blue",
    "lilac",
    "green",
    "pink",
    "orange",
    "turquoise",
    "yellow",
];
const HEAD: &str = "This note comes from the app, not from the user: the user's calendar, as it stands now, in their own time.";

fn local() -> Value {
    json!("local")
}

pub(crate) fn store_for(scope: &AgentContext) -> crate::store::Store {
    crate::store::Store::new(scope.private_root.join("store"))
}

/// Source hides the calendar tool from helper conversations (their prompt and
/// schema set exclude the calendar). Native helper contexts are quiet with no
/// routines; a routine worker is quiet but keeps its routines context.
pub fn enabled(scope: &AgentContext) -> bool {
    !(scope.quiet && scope.routines.is_none())
}

fn value_text(value: Option<&Value>) -> String {
    match value {
        None | Some(Value::Null) => String::new(),
        Some(Value::String(text)) => text.clone(),
        Some(Value::Bool(flag)) => flag.to_string(),
        Some(Value::Number(number)) => number.to_string(),
        _ => String::new(),
    }
}

fn number(value: &Value) -> Option<f64> {
    match value {
        Value::Number(number) => number.as_f64(),
        Value::String(text) => {
            let trimmed = text.trim();
            if trimmed.is_empty() {
                Some(0.0)
            } else {
                trimmed.parse::<f64>().ok()
            }
        }
        Value::Bool(flag) => Some(if *flag { 1.0 } else { 0.0 }),
        Value::Null => Some(0.0),
        _ => None,
    }
}

fn number_truthy(value: Option<&Value>) -> Option<f64> {
    value
        .and_then(number)
        .filter(|number| number.is_finite() && *number != 0.0)
}

fn slice_chars(text: &str, limit: usize) -> String {
    text.chars().take(limit).collect()
}

fn local_date(ms: i64) -> NaiveDate {
    to_wall(ms, &local())
        .ok()
        .and_then(|wall| NaiveDate::from_ymd_opt(wall.y, wall.m, wall.d))
        .unwrap_or_else(|| Local::now().date_naive())
}

fn wall_date(wall: &Wall) -> NaiveDate {
    NaiveDate::from_ymd_opt(wall.y, wall.m, wall.d).unwrap_or_else(|| Local::now().date_naive())
}

fn day_key(day: NaiveDate) -> String {
    day.format("%Y-%m-%d").to_string()
}

fn start_of(day: NaiveDate) -> i64 {
    to_moment(
        &Wall {
            y: day.year(),
            m: day.month(),
            d: day.day(),
            h: 0,
            mi: 0,
        },
        &local(),
    )
    .unwrap_or(0)
}

fn english(day: NaiveDate) -> String {
    day.format("%A, %-d %B %Y").to_string()
}

fn weekday_name(day: NaiveDate) -> String {
    day.format("%A").to_string()
}

fn zone_name() -> String {
    std::env::var("TZ")
        .ok()
        .map(|value| value.trim().trim_start_matches(':').to_owned())
        .filter(|value| !value.is_empty())
        .unwrap_or_else(|| "local".into())
}

fn clock(ms: i64) -> String {
    let wall = to_wall(ms, &local()).unwrap_or_default();
    format!("{}:{:02}", wall.h, wall.mi)
}

fn now_line(now: i64) -> String {
    format!(
        "Now: {}, {} ({}).",
        english(local_date(now)),
        clock(now),
        zone_name()
    )
}

fn parse_time(text: &str) -> Option<String> {
    let (hour, minute) = text.split_once(':')?;
    if !(1..=2).contains(&hour.len()) || minute.len() != 2 {
        return None;
    }
    let hour = hour.parse::<u32>().ok()?;
    let minute = minute.parse::<u32>().ok()?;
    (hour < 24 && minute < 60).then(|| format!("{hour:02}:{minute:02}"))
}

fn priority_word(priority: u32) -> &'static str {
    match priority {
        1 => "low",
        2 => "medium",
        3 => "high",
        _ => "",
    }
}

fn repeat_words(rule: &crate::calendar::Rule) -> String {
    let interval = rule.interval.unwrap_or(1);
    let every = if interval > 1 {
        format!("every {interval} ")
    } else {
        "every ".into()
    };
    let days = rule
        .byday
        .iter()
        .filter_map(|day| CODES.get(day.day as usize))
        .copied()
        .collect::<Vec<_>>()
        .join(", ");
    let unit = match rule.freq.as_str() {
        "daily" => "day",
        "weekly" => "week",
        "monthly" => "month",
        "yearly" => "year",
        other => other,
    };
    let base = if interval > 1 {
        format!("{every}{unit}s")
    } else {
        format!("{every}{unit}")
    };
    let end = if let Some(count) = rule.count {
        format!(", {count} times")
    } else if let Some(until) = rule.until {
        let day = to_wall(until, &local())
            .map(|wall| english(wall_date(&wall)))
            .unwrap_or_default();
        format!(", until {day}")
    } else {
        String::new()
    };
    let on = if days.is_empty() {
        String::new()
    } else {
        format!(" on {days}")
    };
    format!("repeats {base}{on}{end}")
}

fn remind_words(minutes: Option<i64>) -> String {
    let Some(minutes) = minutes else {
        return String::new();
    };
    if minutes == 0 {
        "reminder at the time".into()
    } else if minutes % 1440 == 0 {
        format!("reminder {} d before", minutes / 1440)
    } else if minutes % 60 == 0 {
        format!("reminder {} h before", minutes / 60)
    } else {
        format!("reminder {minutes} min before")
    }
}

fn span_words(occ: &Occurrence) -> String {
    if occ.all_day {
        let days = ((occ.end - occ.start) as f64 / DAY as f64).round() as i64;
        if days > 1 {
            format!("all day, {days} days")
        } else {
            "all day".into()
        }
    } else if occ.kind == "task" {
        format!("by {}", clock(occ.start))
    } else {
        format!("{}–{}", clock(occ.start), clock(occ.end))
    }
}

fn collapse_whitespace(text: &str) -> String {
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

fn line_for(cal: &Calendar, occ: &Occurrence, day: bool) -> String {
    let item = if occ.feed.is_none() {
        cal.items.iter().find(|item| item.id == occ.id)
    } else {
        None
    };
    let feed = occ.feed.as_deref().and_then(|id| {
        cal.feeds
            .iter()
            .find(|feed| feed["id"].as_str() == Some(id))
    });
    let mut parts = vec![if occ.kind == "task" { "task" } else { "event" }.to_owned()];
    if let Some(item) = item {
        if let Some(rule) = &item.rule {
            let repeat = repeat_words(rule);
            if !repeat.is_empty() {
                parts.push(repeat);
            }
        }
        let remind = remind_words(item.remind);
        if !remind.is_empty() {
            parts.push(remind);
        }
        if let Some(tag) = item
            .tag
            .as_deref()
            .and_then(|id| cal.tags.iter().find(|tag| tag["id"].as_str() == Some(id)))
            && let Some(name) = tag["name"].as_str()
        {
            parts.push(format!("tag {name}"));
        }
        if item.priority > 0 {
            parts.push(format!("{} priority", priority_word(item.priority)));
        }
        if let Some(place) = item.place.as_deref().filter(|place| !place.is_empty()) {
            parts.push(format!("at {place}"));
        }
        if occ.done {
            parts.push("done".into());
        }
        if item.by == "agent" {
            parts.push("added by an agent".into());
        }
    } else if let Some(feed) = feed {
        let name = feed["name"].as_str().unwrap_or("");
        parts.push(format!("from the user's calendar “{name}”, read only"));
    }
    let when = if day {
        let date = parse_day(&occ.day)
            .map(english)
            .unwrap_or_else(|| occ.day.clone());
        format!(
            "{date}, {}",
            if occ.all_day {
                "no time".into()
            } else {
                span_words(occ)
            }
        )
    } else {
        span_words(occ)
    };
    let id = if occ.feed.is_some() {
        String::new()
    } else {
        let occurrence = if item.is_some_and(|item| item.rule.is_some()) {
            format!(" · occurrence {}", occ.day)
        } else {
            String::new()
        };
        format!("[{}{occurrence}] ", occ.id)
    };
    let note = item
        .and_then(|item| item.note.as_deref())
        .filter(|note| !note.is_empty())
        .map(|note| format!(" — note: {}", slice_chars(&collapse_whitespace(note), 160)))
        .unwrap_or_default();
    format!("- {id}{when} {} ({}){note}", occ.title, parts.join(", "))
}

fn fallback_overdue(item: &CalendarItem) -> Occurrence {
    Occurrence {
        id: item.id.clone(),
        key: item.date.clone().unwrap_or_default(),
        day: item.date.clone().unwrap_or_default(),
        title: item.title.clone(),
        kind: item.kind.clone(),
        start: 0,
        end: 0,
        all_day: item.time.is_none(),
        done: item.done,
        tone: String::new(),
        priority: item.priority,
        feed: None,
    }
}

fn first_occurrence(item: &CalendarItem) -> Occurrence {
    occurrences(item, 0, 8_640_000_000_000_000, 1)
        .unwrap_or_default()
        .into_iter()
        .next()
        .unwrap_or_else(|| fallback_overdue(item))
}

fn undated_line(item: &CalendarItem) -> String {
    let priority = if item.priority > 0 {
        format!(" ({} priority)", priority_word(item.priority))
    } else {
        String::new()
    };
    format!("- [{}] {}{priority}", item.id, item.title)
}

fn calendar_lines(cal: &Calendar, now: i64) -> String {
    let today = local_date(now);
    let today_key = day_key(today);
    let mut out = Vec::new();
    let late: Vec<&CalendarItem> = cal
        .items
        .iter()
        .filter(|item| {
            item.kind == "task"
                && item
                    .date
                    .as_deref()
                    .is_some_and(|date| date < today_key.as_str())
                && item.rule.is_none()
                && !item.done
        })
        .collect();
    if !late.is_empty() {
        out.push("Overdue tasks, not done:".into());
        for item in late.iter().take(20) {
            let occurrence = first_occurrence(item);
            out.push(line_for(cal, &occurrence, true));
        }
    }
    let mut count = 0usize;
    for ahead in 0..=AHEAD {
        let day = today + ChronoDuration::days(ahead);
        let from = start_of(day);
        let to = start_of(day + ChronoDuration::days(1)) - 1;
        let key = day_key(day);
        let times: Vec<Occurrence> = cal
            .events(from, to)
            .unwrap_or_default()
            .into_iter()
            .filter(|time| !(time.all_day && time.day.as_str() < key.as_str() && time.end <= from))
            .collect();
        let name = format!(
            "{}{}",
            english(day),
            if ahead == 0 {
                " (today)"
            } else if ahead == 1 {
                " (tomorrow)"
            } else {
                ""
            }
        );
        if times.is_empty() {
            out.push(format!("{name}: nothing"));
            continue;
        }
        out.push(format!("{name}:"));
        for time in times {
            if count < MOST_LINES {
                out.push(line_for(cal, &time, false));
            }
            count += 1;
        }
    }
    if count > MOST_LINES {
        out.push(format!(
            "- …and {} more: use find for the whole list.",
            count - MOST_LINES
        ));
    }
    let undated: Vec<&CalendarItem> = cal
        .items
        .iter()
        .filter(|item| item.kind == "task" && item.date.is_none() && !item.done)
        .collect();
    if !undated.is_empty() {
        out.push("Tasks with no day:".into());
        for item in undated.iter().take(MOST_UNDATED) {
            out.push(undated_line(item));
        }
    }
    if late.is_empty() && count == 0 && undated.is_empty() {
        String::new()
    } else {
        out.join("\n")
    }
}

/// Source `CalendarAgent.note`: the coming week, overdue tasks and tasks with no
/// day. Nothing is added when the calendar has nothing to report.
pub fn note(scope: &AgentContext) -> Option<String> {
    if !enabled(scope) {
        return None;
    }
    let now = chrono::Utc::now().timestamp_millis();
    let store = store_for(scope);
    let cal = Calendar::load(&store).ok()?;
    let lines = calendar_lines(&cal, now);
    if lines.is_empty() {
        None
    } else {
        Some(format!("{HEAD}\n{lines}"))
    }
}

enum RuleChange {
    Undefined,
    Clear,
    Set(Value),
}

fn rule_of(repeat: Option<&Value>) -> RuleChange {
    let Some(repeat) = repeat else {
        return RuleChange::Undefined;
    };
    if repeat.is_null() {
        return RuleChange::Clear;
    }
    if let Value::String(text) = repeat
        && (text.is_empty() || text == "none")
    {
        return RuleChange::Clear;
    }
    let Value::Object(map) = repeat else {
        return RuleChange::Undefined;
    };
    let freq = map
        .get("freq")
        .or_else(|| map.get("every"))
        .map(|value| value_text(Some(value)).to_lowercase())
        .unwrap_or_default();
    if !matches!(freq.as_str(), "daily" | "weekly" | "monthly" | "yearly") {
        return RuleChange::Clear;
    }
    let mut rule = Map::new();
    rule.insert("freq".into(), json!(freq));
    if let Some(interval) = map
        .get("interval")
        .and_then(number)
        .filter(|value| value.is_finite() && *value > 1.0)
        .map(|value| value.floor() as i64)
    {
        rule.insert("interval".into(), json!(interval));
    }
    let days: Vec<Value> = map
        .get("days")
        .and_then(Value::as_array)
        .map(|days| {
            days.iter()
                .filter_map(|code| {
                    let prefix: String = value_text(Some(code))
                        .chars()
                        .take(3)
                        .collect::<String>()
                        .to_lowercase();
                    CODES
                        .iter()
                        .position(|known| *known == prefix)
                        .map(|index| json!({"n": 0, "day": index}))
                })
                .collect()
        })
        .unwrap_or_default();
    if !days.is_empty() {
        rule.insert("byday".into(), Value::Array(days));
    }
    if let Some(count) = map
        .get("count")
        .and_then(number)
        .filter(|value| value.is_finite() && *value > 0.0)
        .map(|value| value.floor() as i64)
    {
        rule.insert("count".into(), json!(count));
    } else if let Some(until) = map
        .get("until")
        .map(|value| value_text(Some(value)))
        .filter(|text| !text.is_empty())
        .and_then(|text| parse_day(text.trim()))
    {
        let moment = to_moment(
            &Wall {
                y: until.year(),
                m: until.month(),
                d: until.day(),
                h: 23,
                mi: 59,
            },
            &local(),
        )
        .unwrap_or(0);
        rule.insert("until".into(), json!(moment));
    }
    RuleChange::Set(Value::Object(rule))
}

enum RemindChange {
    Undefined,
    Clear,
    Set(i64),
}

fn remind_of(value: Option<&Value>) -> RemindChange {
    let Some(value) = value else {
        return RemindChange::Undefined;
    };
    if value.is_null() {
        return RemindChange::Clear;
    }
    if let Value::String(text) = value
        && text.is_empty()
    {
        return RemindChange::Clear;
    }
    let Some(number) = number(value) else {
        return RemindChange::Undefined;
    };
    if number < 0.0 {
        return RemindChange::Clear;
    }
    if !number.is_finite() {
        return RemindChange::Undefined;
    }
    RemindChange::Set(number.round().min(86_400.0) as i64)
}

pub(crate) fn target_id(args: &Value) -> String {
    let raw = value_text(args.get("id"));
    let trimmed = raw.trim();
    let trimmed = trimmed.strip_prefix('[').unwrap_or(trimmed);
    let trimmed = trimmed.strip_suffix(']').unwrap_or(trimmed);
    trimmed.split_whitespace().next().unwrap_or("").to_owned()
}

fn check_date(args: &Value, now: i64) -> Result<Option<NaiveDate>, String> {
    let raw = args.get("date");
    if raw.is_none() || raw.is_some_and(Value::is_null) {
        return Ok(None);
    }
    let text = value_text(raw);
    if text.is_empty() {
        return Ok(None);
    }
    let trimmed = text.trim();
    let Some(day) = parse_day(trimmed) else {
        return Err(format!("Error: date must be YYYY-MM-DD. {}", now_line(now)));
    };
    let real_index = day.weekday().num_days_from_sunday() as i64;
    let said: String = value_text(args.get("weekday"))
        .trim()
        .chars()
        .take(3)
        .collect::<String>()
        .to_lowercase();
    if said.is_empty() {
        return Err(format!(
            "Error: give weekday with the date. {trimmed} is a {}. Check that this is the day the user meant, then call again with weekday \"{}\". {}",
            weekday_name(day),
            CODES[real_index as usize],
            now_line(now)
        ));
    }
    if said != CODES[real_index as usize] {
        let said_index = CODES
            .iter()
            .position(|code| *code == said)
            .map(|index| index as i64)
            .unwrap_or(-1);
        let wrong = day + ChronoDuration::days(said_index - real_index);
        return Err(format!(
            "Error: {trimmed} is a {}, not a {}. Count the date again from today, day by day, and call again. {}",
            weekday_name(day),
            weekday_name(wrong),
            now_line(now)
        ));
    }
    Ok(Some(day))
}

enum TimeChange {
    Missing,
    Clear,
    Set(String),
}

fn check_time(args: &Value) -> Result<TimeChange, String> {
    let Some(value) = args.get("time") else {
        return Ok(TimeChange::Missing);
    };
    if value.is_null() {
        return Ok(TimeChange::Clear);
    }
    let text = value_text(Some(value));
    if text.is_empty() {
        return Ok(TimeChange::Clear);
    }
    match parse_time(text.trim()) {
        Some(time) => Ok(TimeChange::Set(time)),
        None => Err("Error: time must be HH:MM in 24 hours, or empty for no time of day.".into()),
    }
}

fn tag_named(
    cal: &mut Calendar,
    store: &crate::store::Store,
    name: &str,
) -> Result<Option<String>> {
    let cleaned: String = name
        .trim()
        .trim_start_matches('#')
        .chars()
        .take(40)
        .collect();
    if cleaned.is_empty() {
        return Ok(None);
    }
    if let Some(tag) = cal.tags.iter().find(|tag| {
        tag["name"]
            .as_str()
            .is_some_and(|value| value.eq_ignore_ascii_case(&cleaned))
    }) {
        return Ok(tag["id"].as_str().map(str::to_owned));
    }
    let tone = TONES
        .iter()
        .find(|tone| {
            !cal.tags
                .iter()
                .any(|tag| tag["tone"].as_str() == Some(**tone))
        })
        .copied()
        .unwrap_or(TONES[cal.tags.len() % TONES.len()]);
    let mut chars = cleaned.chars();
    let first = chars
        .next()
        .map(|character| character.to_uppercase().to_string())
        .unwrap_or_default();
    let display = format!("{first}{}", chars.as_str());
    let id = format!("t{}", uuid::Uuid::new_v4().simple());
    cal.tags
        .push(json!({"id": id, "name": display, "tone": tone}));
    cal.save(store)?;
    Ok(Some(id))
}

fn told(cal: &Calendar, item: &CalendarItem, key: Option<&str>) -> String {
    let mut found = None;
    if let Some(key) = key {
        let day_text: String = key.chars().take(10).collect();
        if let Some(day) = parse_day(&day_text) {
            found = cal
                .events(start_of(day), start_of(day + ChronoDuration::days(2)))
                .unwrap_or_default()
                .into_iter()
                .find(|occurrence| occurrence.id == item.id && occurrence.key == key);
        }
    }
    if found.is_none()
        && let Some(day) = item.date.as_deref().and_then(parse_day)
    {
        found = cal
            .events(start_of(day), start_of(day + ChronoDuration::days(400)))
            .unwrap_or_default()
            .into_iter()
            .find(|occurrence| occurrence.id == item.id);
    }
    match found {
        Some(occurrence) => line_for(cal, &occurrence, true)
            .strip_prefix("- ")
            .unwrap_or_default()
            .to_owned(),
        None => format!("[{}] {} (task with no day)", item.id, item.title),
    }
}

fn find_calendar(cal: &Calendar, args: &Value, now: i64) -> String {
    let today = local_date(now);
    let from = args
        .get("from")
        .map(|value| value_text(Some(value)))
        .filter(|text| !text.is_empty())
        .and_then(|text| parse_day(text.trim()))
        .unwrap_or(today);
    let to = args
        .get("to")
        .map(|value| value_text(Some(value)))
        .filter(|text| !text.is_empty())
        .and_then(|text| parse_day(text.trim()))
        .unwrap_or(from + ChronoDuration::days(30));
    if (to - from).num_days() > 400 {
        return "Error: look at most 400 days at a time.".into();
    }
    let raw_words = value_text(args.get("text"));
    let words = raw_words.trim().to_lowercase();
    let times: Vec<Occurrence> = if from <= to {
        cal.events(start_of(from), start_of(to + ChronoDuration::days(1)) - 1)
            .unwrap_or_default()
            .into_iter()
            .filter(|time| {
                if words.is_empty() {
                    return true;
                }
                let item = cal.items.iter().find(|item| item.id == time.id);
                let searchable = match item {
                    Some(item) => format!(
                        "{} {} {}",
                        item.title,
                        item.note.as_deref().unwrap_or(""),
                        item.place.as_deref().unwrap_or("")
                    ),
                    None => time.title.clone(),
                };
                searchable.to_lowercase().contains(&words)
            })
            .collect()
    } else {
        Vec::new()
    };
    let undated: Vec<&CalendarItem> = if words.is_empty() {
        Vec::new()
    } else {
        cal.items
            .iter()
            .filter(|item| {
                item.kind == "task"
                    && item.date.is_none()
                    && item.title.to_lowercase().contains(&words)
            })
            .collect()
    };
    if times.is_empty() && undated.is_empty() {
        return format!(
            "Nothing found from {} to {}{}. {}",
            english(from),
            english(to),
            if words.is_empty() {
                String::new()
            } else {
                format!(" with “{raw_words}”")
            },
            now_line(now)
        );
    }
    let mut out: Vec<String> = times
        .iter()
        .take(MOST_FOUND)
        .map(|time| line_for(cal, time, true))
        .collect();
    if times.len() > MOST_FOUND {
        out.push(format!(
            "- …and {} more: look at fewer days.",
            times.len() - MOST_FOUND
        ));
    }
    for item in undated {
        out.push(format!("- [{}] {} (task with no day)", item.id, item.title));
    }
    format!(
        "From {} to {}:\n{}\n{}",
        english(from),
        english(to),
        out.join("\n"),
        now_line(now)
    )
}

/// Source `Store.times` to a one-line answer for an item.
fn execute_add(
    store: &crate::store::Store,
    cal: &mut Calendar,
    args: &Value,
    date: Option<NaiveDate>,
    time: &TimeChange,
    now: i64,
) -> String {
    let title = slice_chars(value_text(args.get("title")).trim(), MOST_TITLE);
    if title.is_empty() {
        return "Error: title is empty: say what the entry is.".into();
    }
    let time_present = matches!(time, TimeChange::Set(_));
    let time_value = match time {
        TimeChange::Set(value) => Some(value.clone()),
        _ => None,
    };
    let kind = match args.get("kind").and_then(Value::as_str) {
        Some("task") => "task",
        Some("event") => "event",
        _ if time_present && number_truthy(args.get("duration")).is_some() => "event",
        _ => "task",
    };
    let date_text = date.map(day_key);
    let duration = if kind == "event" && time_present {
        Some((number_truthy(args.get("duration")).unwrap_or(60.0).round() as i64).max(5))
    } else {
        None
    };
    let days = if !time_present
        && args
            .get("days")
            .and_then(number)
            .filter(|value| value.is_finite() && *value > 1.0)
            .is_some()
    {
        args.get("days")
            .and_then(number)
            .map(|value| value.floor() as i64)
    } else {
        None
    };
    let rule = if date_text.is_some() {
        match rule_of(args.get("repeat")) {
            RuleChange::Set(value) => Some(value),
            _ => None,
        }
    } else {
        None
    };
    let remind = match remind_of(args.get("remind")) {
        RemindChange::Set(value) => Some(value),
        _ => None,
    };
    let note = if crate::localization::js_truthy(&args["note"]) {
        slice_chars(&value_text(args.get("note")), MOST_NOTE)
    } else {
        String::new()
    };
    let place = if crate::localization::js_truthy(&args["place"]) {
        slice_chars(&value_text(args.get("place")), 200)
    } else {
        String::new()
    };
    let priority = number_truthy(args.get("priority"))
        .map(|value| value.round() as i64)
        .unwrap_or(0)
        .clamp(0, 3);
    let mut data = Map::new();
    data.insert("title".into(), json!(title));
    data.insert("kind".into(), json!(kind));
    data.insert("date".into(), json!(date_text));
    data.insert(
        "time".into(),
        json!(if date_text.is_some() {
            time_value.clone()
        } else {
            None
        }),
    );
    data.insert("dur".into(), json!(duration));
    data.insert("days".into(), json!(days));
    data.insert("rule".into(), json!(rule));
    data.insert("remind".into(), json!(remind));
    data.insert("note".into(), json!(note));
    data.insert("place".into(), json!(place));
    data.insert("priority".into(), json!(priority));
    data.insert("by".into(), json!("agent"));
    if crate::localization::js_truthy(&args["tag"]) {
        let tag = match tag_named(cal, store, &value_text(args.get("tag"))) {
            Ok(tag) => tag,
            Err(error) => return format!("Error: the entry could not be added ({error})."),
        };
        data.insert("tag".into(), json!(tag));
    }
    let id = match cal.add(Value::Object(data)) {
        Ok(id) => id,
        Err(error) => return format!("Error: the entry could not be added ({error})."),
    };
    if let Err(error) = cal.save(store) {
        return format!("Error: the entry could not be added ({error}).");
    }
    let Some(item) = cal.items.iter().find(|item| item.id == id).cloned() else {
        return "Error: the entry could not be added (unknown).".into();
    };
    let start = date_text
        .as_deref()
        .and_then(parse_day)
        .zip(time_value.as_deref().and_then(parse_time))
        .and_then(|(day, time)| {
            let (hour, minute) = time.split_once(':')?;
            to_moment(
                &Wall {
                    y: day.year(),
                    m: day.month(),
                    d: day.day(),
                    h: hour.parse().ok()?,
                    mi: minute.parse().ok()?,
                },
                &local(),
            )
            .ok()
        });
    let clash = if let Some(start) = start
        && item.kind == "event"
    {
        cal.events(start, start + item.dur.unwrap_or(60).max(0) * MINUTE - 1)
            .unwrap_or_default()
            .into_iter()
            .filter(|other| other.id != item.id && !other.all_day && other.kind == "event")
            .map(|other| format!("“{}” {}", other.title, span_words(&other)))
            .collect::<Vec<_>>()
    } else {
        Vec::new()
    };
    let past = if start.is_some_and(|start| start < now) {
        " Note: that time has already passed today; if the user meant another day, move it."
    } else {
        ""
    };
    format!(
        "Added {}. The user sees it in the chat and in their calendar, so there is no need to list it.{}{past} {}",
        told(cal, &item, None),
        if clash.is_empty() {
            String::new()
        } else {
            format!(" It meets {}: tell the user.", clash.join(", "))
        },
        now_line(now)
    )
}

/// Source calendar-agent occurrence key for repeating entries (done/remove/move).
pub(crate) fn occurrence_key(
    cal: &Calendar,
    item: &CalendarItem,
    args: &Value,
    action: &str,
    now: i64,
) -> Option<String> {
    if item.rule.is_none() || action == "edit" {
        return None;
    }
    let occurrence = args
        .get("occurrence")
        .map(|value| value_text(Some(value)))
        .filter(|text| !text.is_empty())
        .and_then(|text| parse_day(text.trim()));
    let on = occurrence.or_else(|| (action == "done").then(|| local_date(now)));
    let day = on?;
    cal.events(start_of(day), start_of(day + ChronoDuration::days(1)) - 1)
        .ok()?
        .into_iter()
        .find(|entry| entry.id == item.id)
        .map(|entry| entry.key)
}

/// Execute the native calendar tool. Semantic failures are returned as the
/// Source-style `Error: ...` text so the model can correct its call.
pub fn execute(store: &crate::store::Store, args: &Value, now: i64) -> Result<String> {
    let mut cal = match Calendar::load(store) {
        Ok(cal) => cal,
        Err(error) => {
            return Ok(format!("Error: the calendar is not available ({error})."));
        }
    };
    let action = value_text(args.get("action")).to_lowercase();
    if action == "find" {
        return Ok(find_calendar(&cal, args, now));
    }
    let date = match check_date(args, now) {
        Ok(date) => date,
        Err(error) => return Ok(error),
    };
    let time = match check_time(args) {
        Ok(time) => time,
        Err(error) => return Ok(error),
    };
    if action == "add" {
        return Ok(execute_add(store, &mut cal, args, date, &time, now));
    }
    if !matches!(action.as_str(), "edit" | "move" | "done" | "remove") {
        return Ok("Error: action must be add, edit, move, done, remove or find.".into());
    }
    let id = target_id(args);
    if id.contains(':') {
        return Ok("Error: that entry comes from another calendar of the user's (Google, iCloud, Outlook), shown here read only. It can only be changed there.".into());
    }
    let Some(item) = cal.items.iter().find(|item| item.id == id).cloned() else {
        return Ok(format!(
            "Error: there is no entry {} in the user's calendar. Its entries come in the app's note, each with its id; use find for other days.",
            if id.is_empty() {
                "with that id"
            } else {
                id.as_str()
            }
        ));
    };
    let mut key: Option<String> = None;
    if item.rule.is_some() && action != "edit" {
        let occurrence = args
            .get("occurrence")
            .map(|value| value_text(Some(value)))
            .filter(|text| !text.is_empty())
            .and_then(|text| parse_day(text.trim()));
        let on = occurrence.or_else(|| (action == "done").then(|| local_date(now)));
        if let Some(day) = on {
            key = cal
                .events(start_of(day), start_of(day + ChronoDuration::days(1)) - 1)
                .unwrap_or_default()
                .into_iter()
                .find(|occurrence| occurrence.id == item.id)
                .map(|occurrence| occurrence.key);
            if key.is_none() {
                return Ok(format!(
                    "Error: this entry repeats and has no time on {}. Give occurrence: the date of a time it falls on, or leave it out for every time.",
                    day_key(day)
                ));
            }
        }
    }
    match action.as_str() {
        "done" => {
            if item.kind != "task" {
                return Ok("Error: only a task can be ticked off; an event simply passes.".into());
            }
            let value = !crate::localization::js_truthy(&args["undone"]);
            let done_key = key.as_deref().unwrap_or("");
            if let Err(error) = cal
                .set_done(&id, done_key, value)
                .and_then(|()| cal.save(store))
            {
                return Ok(format!("Error: the entry could not be changed ({error})."));
            }
            let day = key
                .as_deref()
                .and_then(|key| parse_day(&key.chars().take(10).collect::<String>()))
                .map(|day| format!(" on {}", english(day)))
                .unwrap_or_default();
            return Ok(format!(
                "{}: {}{day}.",
                if value { "Ticked off" } else { "Ticked back" },
                item.title
            ));
        }
        "remove" => {
            if let Some(key) = key.as_deref() {
                let mut exdates = item.exdates.clone();
                if !exdates.iter().any(|date| date == key) {
                    exdates.push(key.to_owned());
                }
                if let Err(error) = cal
                    .update(&id, &json!({"exdates": exdates}))
                    .and_then(|()| cal.save(store))
                {
                    return Ok(format!("Error: the entry could not be changed ({error})."));
                }
                let day = parse_day(&key.chars().take(10).collect::<String>())
                    .map(|day| format!(" on {} (the other times stay)", english(day)))
                    .unwrap_or_default();
                return Ok(format!("Removed: {}{day}.", item.title));
            }
            cal.delete(&id);
            if let Err(error) = cal.save(store) {
                return Ok(format!("Error: the entry could not be changed ({error})."));
            }
            return Ok(format!("Removed: {}.", item.title));
        }
        "move" => {
            let mut change = Map::new();
            if let Some(day) = date {
                change.insert("date".into(), json!(day_key(day)));
            }
            match &time {
                TimeChange::Set(value) => {
                    change.insert("time".into(), json!(value));
                }
                TimeChange::Clear => {
                    change.insert("time".into(), Value::Null);
                }
                TimeChange::Missing => {}
            }
            if let Some(duration) = number_truthy(args.get("duration")) {
                change.insert("dur".into(), json!((duration.round() as i64).max(5)));
            }
            if change.is_empty() {
                return Ok(
                    "Error: say where to move it: date (with weekday), time, or duration.".into(),
                );
            }
            if item.date.is_none() && !change.contains_key("date") {
                change.insert("date".into(), json!(day_key(local_date(now))));
            }
            let change_value = Value::Object(change);
            let result = if item.rule.is_some() && key.is_some() {
                let key_ref = key.as_deref().unwrap_or_default();
                let mut moved = item.moved.clone();
                let mut entry = moved
                    .get(key_ref)
                    .cloned()
                    .and_then(|value| value.as_object().cloned())
                    .unwrap_or_default();
                if let Some(day) = change_value.get("date") {
                    entry.insert("date".into(), day.clone());
                }
                if let Some(value) = change_value.get("time") {
                    entry.insert("time".into(), value.clone());
                }
                if let Some(duration) = change_value.get("dur") {
                    let dur = if change_value.get("time") == Some(&Value::Null) {
                        json!(1)
                    } else {
                        duration.clone()
                    };
                    entry.insert("dur".into(), dur);
                }
                moved.insert(key_ref.to_owned(), Value::Object(entry));
                cal.update(&id, &json!({"moved": moved}))
            } else {
                cal.update(&id, &change_value)
            };
            if let Err(error) = result.and_then(|()| cal.save(store)) {
                return Ok(format!("Error: the entry could not be changed ({error})."));
            }
            let Some(fresh) = cal.items.iter().find(|item| item.id == id).cloned() else {
                return Ok("Error: the entry could not be changed (unknown).".into());
            };
            return Ok(format!(
                "Moved: {}. {}",
                told(
                    &cal,
                    &fresh,
                    if key.is_some()
                        && !fresh.moved.contains_key(key.as_deref().unwrap_or_default())
                    {
                        key.as_deref()
                    } else {
                        None
                    }
                ),
                now_line(now)
            ));
        }
        _ => {}
    }
    // edit
    let mut changes = Map::new();
    if let Some(title) = args.get("title").filter(|value| !value.is_null()) {
        let trimmed = value_text(Some(title)).trim().to_owned();
        if !trimmed.is_empty() {
            changes.insert("title".into(), json!(slice_chars(&trimmed, MOST_TITLE)));
        }
    }
    if let Some(kind) = args.get("kind").and_then(Value::as_str)
        && matches!(kind, "task" | "event")
    {
        changes.insert("kind".into(), json!(kind));
    }
    if let Some(duration) = number_truthy(args.get("duration")) {
        changes.insert("dur".into(), json!((duration.round() as i64).max(5)));
    }
    if let Some(days) = args
        .get("days")
        .and_then(number)
        .filter(|value| value.is_finite() && *value > 0.0)
    {
        changes.insert("days".into(), json!(days.floor() as i64));
    }
    match rule_of(args.get("repeat")) {
        RuleChange::Undefined => {}
        RuleChange::Clear => {
            changes.insert("rule".into(), Value::Null);
        }
        RuleChange::Set(rule) => {
            changes.insert("rule".into(), rule);
        }
    }
    match remind_of(args.get("remind")) {
        RemindChange::Undefined => {}
        RemindChange::Clear => {
            changes.insert("remind".into(), Value::Null);
        }
        RemindChange::Set(remind) => {
            changes.insert("remind".into(), json!(remind));
        }
    }
    if let Some(note) = args.get("note").filter(|value| !value.is_null()) {
        changes.insert(
            "note".into(),
            json!(slice_chars(&value_text(Some(note)), MOST_NOTE)),
        );
    }
    if let Some(place) = args.get("place").filter(|value| !value.is_null()) {
        changes.insert(
            "place".into(),
            json!(slice_chars(&value_text(Some(place)), 200)),
        );
    }
    if let Some(priority) = args.get("priority").filter(|value| !value.is_null()) {
        let value = number_truthy(Some(priority))
            .map(|number| number.round() as i64)
            .unwrap_or(0)
            .clamp(0, 3);
        changes.insert("priority".into(), json!(value));
    }
    if let Some(tag) = args.get("tag") {
        let value = if crate::localization::js_truthy(tag) {
            match tag_named(&mut cal, store, &value_text(Some(tag))) {
                Ok(id) => json!(id),
                Err(error) => {
                    return Ok(format!("Error: the entry could not be changed ({error})."));
                }
            }
        } else {
            Value::Null
        };
        changes.insert("tag".into(), value);
    }
    if let Some(day) = date {
        changes.insert("date".into(), json!(day_key(day)));
    }
    match time {
        TimeChange::Missing => {}
        TimeChange::Set(value) => {
            changes.insert("time".into(), json!(value));
        }
        TimeChange::Clear => {
            changes.insert("time".into(), Value::Null);
        }
    }
    if changes.is_empty() {
        return Ok("Error: nothing to change was given.".into());
    }
    if let Err(error) = cal
        .update(&id, &Value::Object(changes))
        .and_then(|()| cal.save(store))
    {
        return Ok(format!("Error: the entry could not be changed ({error})."));
    }
    let Some(fresh) = cal.items.iter().find(|item| item.id == id).cloned() else {
        return Ok("Error: the entry could not be changed (unknown).".into());
    };
    Ok(format!(
        "Changed: {}. {}",
        told(&cal, &fresh, None),
        now_line(now)
    ))
}

/// Source asks the user before the agent changes, moves or removes one of the
/// user's own entries (in every mode but Full). Ticking a task off and adding
/// entries never ask; an agent-added entry can be changed without a new card.
pub fn needs_approval(
    store: &crate::store::Store,
    args: &Value,
    mode: crate::permissions::Mode,
) -> bool {
    if mode == crate::permissions::Mode::Full {
        return false;
    }
    let action = value_text(args.get("action")).to_lowercase();
    if !matches!(action.as_str(), "edit" | "move" | "remove") {
        return false;
    }
    let id = target_id(args);
    if id.is_empty() || id.contains(':') {
        return false;
    }
    let Ok(cal) = Calendar::load(store) else {
        return false;
    };
    cal.items
        .iter()
        .find(|item| item.id == id)
        .is_some_and(|item| item.by != "agent")
}

/// Source calendar tool schema (recorded verbatim from agent-tool-schemas.js).
pub fn schema() -> Value {
    json!({"type":"function","function":{"name":"calendar","description":"The user's calendar in the app; its coming week comes in a note from the app, each entry with its id. The app reminds the user of an entry with remind set by itself, without you: a reminder of something the user does themselves is an entry here, not a routine. add; move: another day or time; edit; done: tick a task off; remove; find: the entries between two days. Every date goes with its weekday, which the app checks.","parameters":{"type":"object","properties":{
        "action":{"type":"string","enum":["add","edit","move","done","remove","find"]},
        "id":{"type":"string"},
        "title":{"type":"string","description":"Short, in the user's language"},
        "kind":{"type":"string","enum":["event","task"],"description":"event: at a time, for a while (a meeting). task: to do by a day or time (call, pay)"},
        "date":{"type":"string","description":"YYYY-MM-DD, local; none for a task with no day"},
        "weekday":{"type":"string","enum":["mon","tue","wed","thu","fri","sat","sun"]},
        "time":{"type":"string","description":"HH:MM local; empty for all day"},
        "duration":{"type":"integer","description":"Minutes"},
        "repeat":{"type":"object","description":"null stops it","properties":{"freq":{"type":"string","enum":["daily","weekly","monthly","yearly"]},"interval":{"type":"integer"},"days":{"type":"array","items":{"type":"string"}},"until":{"type":"string"}}},
        "remind":{"type":"integer","description":"Minutes before; 0 at the time; -1 none"},
        "note":{"type":"string"},
        "tag":{"type":"string"},
        "occurrence":{"type":"string","description":"A repeating entry: the date of the one time meant; left out, every time"},
        "from":{"type":"string","description":"For find, YYYY-MM-DD"},
        "to":{"type":"string"}
    },"required":["action"]}}})
}
