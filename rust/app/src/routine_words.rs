//! Source RoutineRule.say/when phrases using the sidebar's source Intl locale data.
use crate::{localization::Localizer, routines::RoutineRule, sidebar_model};
use chrono::{Datelike, Timelike};
use serde_json::json;

/// Source `Routines.say(rule)`: a phrase of its own, from a capital letter.
pub fn pill_say(rule: &RoutineRule, locale: &str, now: i64) -> String {
    let words = say(rule, locale, now).unwrap_or_default();
    let mut chars = words.chars();
    match chars.next() {
        Some(first) => first.to_uppercase().collect::<String>() + chars.as_str(),
        None => words,
    }
}

/// Source `RoutineRule.when(time, t, lang, now, today)`.
pub fn when(time: i64, locale: &str, now: i64, today: bool) -> anyhow::Result<String> {
    let localizer = Localizer::new(locale)?;
    let locale = localizer.locale().code();
    if time == 0 {
        return Ok(String::new());
    }
    let Some(stamp) = chrono::DateTime::from_timestamp_millis(time) else {
        return Ok(String::new());
    };
    let stamp = stamp.with_timezone(&chrono::Local);
    let now = chrono::DateTime::from_timestamp_millis(now)
        .map(|now| now.with_timezone(&chrono::Local))
        .unwrap_or_else(chrono::Local::now);
    let clock = sidebar_model::clock(locale, stamp.hour(), stamp.minute());
    let days = stamp
        .date_naive()
        .signed_duration_since(now.date_naive())
        .num_days();
    Ok(match days {
        0 if today => localizer.format("routine.when.today", &json!({"time":clock})),
        0 => clock,
        1 => localizer.format("routine.when.tomorrow", &json!({"time":clock})),
        -1 => localizer.format("routine.when.yesterday", &json!({"time":clock})),
        2..=6 => format!(
            "{} {clock}",
            sidebar_model::weekday(locale, stamp.weekday().num_days_from_sunday())
        ),
        _ => format!(
            "{} {clock}",
            sidebar_model::month_day(locale, stamp.month(), stamp.day())
        ),
    })
}

pub fn say(rule: &RoutineRule, locale: &str, now: i64) -> anyhow::Result<String> {
    let localizer = Localizer::new(locale)?;
    let locale = localizer.locale().code();
    let clock = |time: &str| {
        let mut parts = time.split(':');
        sidebar_model::clock(
            locale,
            parts.next().and_then(|part| part.parse().ok()).unwrap_or(0),
            parts.next().and_then(|part| part.parse().ok()).unwrap_or(0),
        )
    };
    let days = |days: &[u32]| {
        let mut days = days.to_vec();
        days.sort_unstable();
        days.dedup();
        match days.as_slice() {
            [0, 1, 2, 3, 4, 5, 6] => String::new(),
            [1, 2, 3, 4, 5] => localizer.t("routine.days.weekdays"),
            [0, 6] => localizer.t("routine.days.weekend"),
            _ => days
                .iter()
                .filter(|day| **day != 0)
                .chain(days.iter().filter(|day| **day == 0))
                .map(|day| sidebar_model::weekday(locale, *day))
                .collect::<Vec<_>>()
                .join(", "),
        }
    };
    let words = match rule {
        RoutineRule::Once { at } => {
            let when = chrono::DateTime::from_timestamp_millis(*at)
                .zip(chrono::DateTime::from_timestamp_millis(now))
                .map(|(date, now)| {
                    let date = date.with_timezone(&chrono::Local);
                    let now = now.with_timezone(&chrono::Local);
                    let time = sidebar_model::clock(locale, date.hour(), date.minute());
                    let days = date
                        .date_naive()
                        .signed_duration_since(now.date_naive())
                        .num_days();
                    match days {
                        0 => time,
                        1 => localizer.format("routine.when.tomorrow", &json!({"time":time})),
                        -1 => localizer.format("routine.when.yesterday", &json!({"time":time})),
                        2..7 => format!(
                            "{} {time}",
                            sidebar_model::weekday(locale, date.weekday().num_days_from_sunday())
                        ),
                        _ => format!(
                            "{} {time}",
                            sidebar_model::month_day(locale, date.month(), date.day())
                        ),
                    }
                })
                .unwrap_or_default();
            localizer.format("routine.say.once", &json!({"when":when}))
        }
        RoutineRule::Every {
            minutes,
            days: run_days,
            from,
            to,
        } => {
            let every = if minutes.is_multiple_of(60) {
                if *minutes == 60 {
                    localizer.t("routine.say.hour")
                } else {
                    localizer.format("routine.say.hours", &json!({"n":minutes/60}))
                }
            } else {
                localizer.format("routine.say.minutes", &json!({"n":minutes}))
            };
            let window = from
                .as_ref()
                .zip(to.as_ref())
                .map(|(from, to)| {
                    localizer.format(
                        "routine.say.window",
                        &json!({"from":clock(from),"to":clock(to)}),
                    )
                })
                .unwrap_or_default();
            [every, window, days(run_days)]
                .into_iter()
                .filter(|part| !part.is_empty())
                .collect::<Vec<_>>()
                .join(", ")
        }
        RoutineRule::Daily { time } => {
            localizer.format("routine.say.daily", &json!({"time":clock(time)}))
        }
        RoutineRule::Weekly {
            days: run_days,
            time,
        } => {
            let on = days(run_days);
            if on.is_empty() {
                localizer.format("routine.say.daily", &json!({"time":clock(time)}))
            } else {
                localizer.format("routine.say.weekly", &json!({"days":on,"time":clock(time)}))
            }
        }
        RoutineRule::Monthly { day, time } => localizer.format(
            "routine.say.monthly",
            &json!({"day":day,"time":clock(time)}),
        ),
    };
    let mut chars = words.chars();
    Ok(chars
        .next()
        .map(|first| first.to_uppercase().chain(chars).collect())
        .unwrap_or_default())
}
