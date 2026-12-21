//! Native handlers for the Source rules, LLM-account, and CLI-provider web channels,
//! plus calendar feed/restore helpers. Live app-window-only channels stay explicit.
use super::{arg_object, arg_str, clean_text, now_ms, numberish};
use crate::{
    accounts, antigravity,
    calendar::{self, Calendar, CalendarItem, Rule},
    chatgpt::{AuthError, ChatGptAuth},
    copilot,
    localization::js_truthy,
    mcp_config,
    providers::{self, ProviderConfig},
    rules_store::{RulesStore, Snapshot},
    store::Store,
    web_server::Bridge,
};
use anyhow::Result;
use percent_encoding::{NON_ALPHANUMERIC, utf8_percent_encode};
use reqwest::blocking::Client as HttpClient;
use serde_json::{Map, Value, json};
use sha2::{Digest, Sha256};
use std::{
    collections::BTreeSet,
    fs,
    path::{Path, PathBuf},
    sync::{Mutex, OnceLock, atomic::AtomicBool},
    time::Duration,
};

const DAY_MS: i64 = 24 * 60 * 60 * 1000;
const PRICE_URL: &str = "https://openrouter.ai/api/v1/models";
const PRICE_RETRY_MS: i64 = 60 * 1000;

const ENGINES: [(&str, &str, &str); 12] = [
    (
        "chatgpt",
        "ChatGPT",
        "https://chatgpt.com/backend-api/codex",
    ),
    ("openai", "OpenAI", "https://api.openai.com/v1"),
    ("anthropic", "Anthropic", "https://api.anthropic.com/v1"),
    ("deepseek", "DeepSeek", "https://api.deepseek.com/v1"),
    ("openrouter", "OpenRouter", "https://openrouter.ai/api/v1"),
    ("opencode-go", "OpenCode Go", "https://opencode.ai"),
    ("opencode", "OpenCode", "https://opencode.ai"),
    ("copilot", "GitHub Copilot", ""),
    ("antigravity", "Antigravity", ""),
    ("basalt", "Basalt", "http://127.0.0.1:8080/v1"),
    ("local", "Local server", "http://127.0.0.1:11434/v1"),
    ("custom", "Custom server", "http://127.0.0.1:8000/v1"),
];

fn engine_base(id: &str) -> Option<(&'static str, &'static str)> {
    ENGINES
        .iter()
        .find(|(name, _, _)| *name == id)
        .map(|(_, label, base)| (*label, *base))
}

fn bounded_number(value: Option<&Value>, max: i64) -> Option<i64> {
    value
        .and_then(Value::as_f64)
        .filter(|number| number.is_finite() && *number >= 0.)
        .map(|number| (number.round() as i64).min(max))
}

fn valid_time(text: &str) -> bool {
    let Some((hour, minute)) = text.split_once(':') else {
        return false;
    };
    if !(1..=2).contains(&hour.len()) || minute.len() != 2 {
        return false;
    }
    let Ok(hour) = hour.parse::<u32>() else {
        return false;
    };
    let Ok(minute) = minute.parse::<u32>() else {
        return false;
    };
    hour < 24 && minute < 60
}

fn string_list(value: Option<&Value>, most: usize) -> Vec<String> {
    let items: Vec<String> = value
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(Value::as_str)
        .map(str::to_owned)
        .collect();
    let skip = items.len().saturating_sub(most);
    items.into_iter().skip(skip).collect()
}

fn local_day() -> String {
    chrono::Local::now().format("%Y-%m-%d").to_string()
}

fn clean_rule(value: &Value) -> Option<Rule> {
    let mut value = value.clone();
    if let Some(days) = value.get_mut("byday").and_then(Value::as_array_mut) {
        for day in days {
            if day.is_number() {
                *day = json!({"day": day, "n": 0});
            }
        }
    }
    let mut rule: Rule = serde_json::from_value(value).ok()?;
    if !matches!(
        rule.freq.as_str(),
        "daily" | "weekly" | "monthly" | "yearly"
    ) {
        return None;
    }
    rule.interval = rule.interval.filter(|n| *n > 1).map(|n| n.min(999));
    rule.count = rule.count.filter(|n| *n > 0).map(|n| n.min(9999));
    if rule.count.is_some() {
        rule.until = None;
    }
    rule.byday.retain(|day| day.day <= 6);
    for day in &mut rule.byday {
        day.n = day.n.clamp(-53, 53);
    }
    for (values, low, high) in [
        (&mut rule.bymonthday, -31, 31),
        (&mut rule.bymonth, 1, 12),
        (&mut rule.byyearday, -366, 366),
        (&mut rule.bysetpos, -366, 366),
        (&mut rule.byhour, 0, 23),
        (&mut rule.byminute, 0, 59),
    ] {
        let mut seen = BTreeSet::new();
        values.retain(|n| *n >= low && *n <= high && (*n != 0 || low == 0) && seen.insert(*n));
    }
    rule.wkst = rule.wkst.filter(|n| *n <= 6 && *n != 1);
    Some(rule)
}

/// Clean and restore one entry under its own id, matching Source `calendar:restore`.
pub(super) fn restore_item(
    calendar: &mut Calendar,
    data: &Value,
) -> std::result::Result<CalendarItem, &'static str> {
    let Some(source) = data.as_object() else {
        return Err("none");
    };
    let id = source
        .get("id")
        .and_then(Value::as_str)
        .filter(|id| !id.is_empty())
        .ok_or("none")?;
    let title = clean_text(source.get("title"), 300);
    if title.is_empty() {
        return Err("title");
    }
    let now = now_ms();
    let created = numberish(source.get("created"))
        .filter(|number| number.is_finite() && *number > 0.)
        .map(|number| number as i64)
        .unwrap_or(now);
    let by = match source.get("by").and_then(Value::as_str) {
        Some("agent") => "agent",
        Some("import") => "import",
        _ => "user",
    };
    let chat = source.get("chat").and_then(Value::as_str);
    let zone = source
        .get("zone")
        .and_then(Value::as_str)
        .filter(|zone| calendar::known_zone(zone))
        .unwrap_or("local");
    let kind = if source.get("kind").and_then(Value::as_str) == Some("event") {
        "event"
    } else {
        "task"
    };
    let mut date = source
        .get("date")
        .and_then(Value::as_str)
        .filter(|day| calendar::parse_day(day).is_some())
        .map(str::to_owned);
    if kind == "event" && date.is_none() {
        date = Some(local_day());
    }
    let time = if date.is_some() {
        source
            .get("time")
            .and_then(Value::as_str)
            .filter(|time| valid_time(time))
            .map(str::to_owned)
    } else {
        None
    };
    let rule = if date.is_some() {
        source
            .get("rule")
            .filter(|value| !value.is_null())
            .and_then(clean_rule)
    } else {
        None
    };
    let tag = source
        .get("tag")
        .and_then(Value::as_str)
        .filter(|id| {
            calendar
                .tags
                .iter()
                .any(|tag| tag.get("id").and_then(Value::as_str) == Some(*id))
        })
        .map(str::to_owned);
    let mut cleaned = Map::new();
    cleaned.insert("id".into(), json!(id));
    cleaned.insert("kind".into(), json!(kind));
    cleaned.insert("title".into(), json!(title));
    for (key, limit) in [("note", 4000), ("place", 300)] {
        if source.contains_key(key) {
            let text = clean_text(source.get(key), limit);
            if !text.is_empty() {
                cleaned.insert(key.into(), json!(text));
            }
        }
    }
    cleaned.insert("date".into(), json!(date));
    cleaned.insert("time".into(), json!(time));
    cleaned.insert(
        "dur".into(),
        json!(if source.contains_key("dur") {
            bounded_number(source.get("dur"), 20_160)
        } else {
            None
        }),
    );
    cleaned.insert(
        "days".into(),
        json!(if source.contains_key("days") {
            bounded_number(source.get("days"), 366).filter(|days| *days > 1)
        } else {
            None
        }),
    );
    cleaned.insert("zone".into(), json!(zone));
    cleaned.insert(
        "rule".into(),
        serde_json::to_value(rule).map_err(|_| "none")?,
    );
    cleaned.insert(
        "exdates".into(),
        json!(string_list(source.get("exdates"), 500)),
    );
    cleaned.insert(
        "moved".into(),
        if source.get("moved").is_some_and(Value::is_object) {
            source.get("moved").cloned().unwrap_or_else(|| json!({}))
        } else {
            json!({})
        },
    );
    cleaned.insert(
        "done".into(),
        json!(source.get("done").is_some_and(js_truthy)),
    );
    cleaned.insert(
        "doneKeys".into(),
        json!(string_list(source.get("doneKeys"), 1000)),
    );
    cleaned.insert(
        "remind".into(),
        json!(if source.contains_key("remind") {
            bounded_number(source.get("remind"), 20_160)
        } else {
            None
        }),
    );
    cleaned.insert("tag".into(), json!(tag));
    let priority = numberish(source.get("priority"))
        .filter(|number| number.is_finite())
        .unwrap_or(0.)
        .round()
        .clamp(0., 3.) as u32;
    cleaned.insert("priority".into(), json!(priority));
    cleaned.insert("by".into(), json!(by));
    cleaned.insert("chat".into(), json!(chat));
    cleaned.insert("created".into(), json!(created));
    cleaned.insert("updated".into(), json!(now));
    let item: CalendarItem = serde_json::from_value(Value::Object(cleaned)).map_err(|_| "none")?;
    if let Some(index) = calendar.items.iter().position(|one| one.id == item.id) {
        calendar.items[index] = item.clone();
    } else {
        calendar.items.push(item.clone());
    }
    Ok(item)
}

pub(super) fn feed_cache(store: &Store) -> Map<String, Value> {
    store
        .read("calendar-feeds")
        .ok()
        .flatten()
        .and_then(|value| value.as_object().cloned())
        .unwrap_or_default()
}

pub(super) fn write_feed_cache(store: &Store, cache: &Map<String, Value>) -> Result<()> {
    store.write("calendar-feeds", &Value::Object(cache.clone()))
}

pub(super) fn calendar_snapshot(store: &Store, calendar: &Calendar) -> Result<Value> {
    let cache = feed_cache(store);
    let feeds: Vec<Value> = calendar
        .feeds
        .iter()
        .map(|feed| {
            let mut value = feed.clone();
            let on = feed.get("on").and_then(Value::as_bool).unwrap_or(false);
            let entries = if on {
                feed.get("id")
                    .and_then(Value::as_str)
                    .and_then(|id| cache.get(id))
                    .filter(|value| value.is_array())
                    .cloned()
                    .unwrap_or_else(|| json!([]))
            } else {
                json!([])
            };
            if let Some(object) = value.as_object_mut() {
                object.insert("entries".into(), entries);
            }
            value
        })
        .collect();
    Ok(json!({
        "items": calendar.items,
        "tags": calendar.tags,
        "feeds": feeds,
        "zone": "local",
    }))
}

/// Source `calendar:feed`: subscribe, copy, or reject with exact error codes.
pub(super) fn calendar_feed_add(store: &Store, args: &[Value]) -> Result<Value> {
    let Some(data) = arg_object(args, 0) else {
        return Ok(json!({"error": "address"}));
    };
    let raw = data.get("url").and_then(Value::as_str).unwrap_or("");
    let Some(address) = calendar::normalize_feed_address(raw) else {
        return Ok(json!({"error": "address"}));
    };
    let fetched = calendar::fetch_feed(&address);
    let mut calendar = Calendar::load(store)?;
    let answer = calendar.add_feed_with(&Value::Object(data.clone()), fetched);
    if answer.get("error").is_some() {
        return Ok(answer);
    }
    calendar.save(store)?;
    Ok(answer)
}

/// Source `calendar:feed-refresh`: fetch one feed and keep prior cache on failure.
pub(super) fn calendar_feed_refresh(store: &Store, id: &str) -> Result<Value> {
    let mut calendar = Calendar::load(store)?;
    let Some(address) = calendar
        .feeds
        .iter()
        .find(|feed| feed.get("id").and_then(Value::as_str) == Some(id))
        .and_then(|feed| feed.get("url"))
        .and_then(Value::as_str)
        .map(str::to_owned)
    else {
        return Ok(json!({"error": "none"}));
    };
    let fetched = calendar::fetch_feed(&address);
    let answer = calendar.refresh_feed_with(id, fetched);
    if answer.get("error").is_some() {
        return Ok(answer);
    }
    calendar.save(store)?;
    Ok(answer)
}

fn rules_home(profile: &Path) -> PathBuf {
    let profile = if profile.is_absolute() {
        profile.to_path_buf()
    } else {
        std::env::current_dir().unwrap_or_default().join(profile)
    };
    let default_profile = dirs::data_local_dir().map(|dir| dir.join("scoria-gpui"));
    if default_profile.as_ref() == Some(&profile) {
        dirs::home_dir().unwrap_or_else(|| profile.join("home"))
    } else {
        profile.join("home")
    }
}

fn rules_store(profile: &Path) -> Result<RulesStore> {
    let profile = if profile.is_absolute() {
        profile.to_path_buf()
    } else {
        std::env::current_dir().unwrap_or_default().join(profile)
    };
    let home = rules_home(&profile);
    RulesStore::new(home, profile)
}

fn snapshot_json(snapshot: &Snapshot) -> Value {
    let mut object = Map::new();
    if let Some(file) = &snapshot.file {
        object.insert("file".into(), json!(file.to_string_lossy()));
    }
    object.insert("rules".into(), json!(snapshot.rules));
    if let Some(hooks) = &snapshot.hooks {
        object.insert("hooks".into(), hooks.clone());
    }
    if snapshot.digest.is_some()
        && let Some(trusted) = snapshot.trusted
    {
        object.insert("trusted".into(), json!(trusted));
    }
    if let Some(error) = &snapshot.error {
        object.insert("error".into(), json!(error));
    }
    Value::Object(object)
}

fn absolute_folder(value: Option<&Value>) -> Option<PathBuf> {
    let folder = PathBuf::from(value.and_then(Value::as_str)?);
    folder.is_absolute().then_some(folder)
}

pub(super) fn register_rules(bridge: &Bridge, profile: PathBuf) {
    let read_profile = profile.clone();
    bridge.register("rules:read", move |_args, _sink| {
        let store = rules_store(&read_profile)?;
        Ok(snapshot_json(&store.read_user()))
    });
    let write_profile = profile.clone();
    bridge.register("rules:write", move |args, sink| {
        let Some(rules) = args.first().and_then(Value::as_array) else {
            return Ok(Value::Null);
        };
        let store = rules_store(&write_profile)?;
        let snapshot = store.write_user(rules)?;
        sink("rules:changed", vec![]);
        Ok(snapshot_json(&snapshot))
    });
    let project_profile = profile.clone();
    bridge.register("rules:project", move |args, _sink| {
        let Some(folder) = absolute_folder(args.first()) else {
            return Ok(json!({"rules": []}));
        };
        let store = rules_store(&project_profile)?;
        Ok(snapshot_json(&store.project(&folder)))
    });
    let write_project_profile = profile.clone();
    bridge.register("rules:write-project", move |args, sink| {
        let Some(rules) = args.get(1).and_then(Value::as_array) else {
            return Ok(Value::Null);
        };
        let Some(folder) = absolute_folder(args.first()) else {
            return Ok(json!({"rules": []}));
        };
        let store = rules_store(&write_project_profile)?;
        let snapshot = store.write_project(&folder, rules)?;
        sink("rules:changed", vec![]);
        Ok(snapshot_json(&snapshot))
    });
    let trust_profile = profile.clone();
    bridge.register("rules:trust", move |args, _sink| {
        let Some(folder) = absolute_folder(args.first()) else {
            return Ok(Value::Null);
        };
        let store = rules_store(&trust_profile)?;
        let project = store.project(&folder);
        if let Some(digest) = project.digest.clone()
            && store.trust_project(&folder, &digest).is_err()
        {
            // The file changed or is unreadable; return the current snapshot without trust.
            return Ok(snapshot_json(&store.project(&folder)));
        }
        Ok(snapshot_json(&store.project(&folder)))
    });
    let claude_profile = profile.clone();
    bridge.register("rules:claude", move |args, _sink| {
        let store = rules_store(&claude_profile)?;
        let folder = absolute_folder(args.first());
        Ok(serde_json::to_value(
            store.claude_imports(folder.as_deref()),
        )?)
    });
    bridge.register("rules:run", move |_args, _sink| {
        // Source runs command/http hooks in its main process. Native hooks are
        // owned by RulesRuntime in the app window; do not fake execution here.
        Ok(json!({
            "code": null,
            "stdout": "",
            "stderr": "",
            "error": "Rule handlers are only run by the native app window.",
            "ms": 0,
        }))
    });
    bridge.register("rules:cancel", move |_args, _sink| Ok(Value::Null));
    let log_profile = profile.clone();
    bridge.register("rules:log", move |args, _sink| {
        let Some(line) = args
            .first()
            .filter(|line| line.is_object() || line.is_array())
        else {
            return Ok(Value::Null);
        };
        let store = rules_store(&log_profile)?;
        let _ = store.append_log(line);
        Ok(Value::Null)
    });
    let journal_profile = profile.clone();
    bridge.register("rules:journal", move |args, _sink| {
        let store = rules_store(&journal_profile)?;
        let since = numberish(args.first())
            .filter(|number| number.is_finite())
            .unwrap_or(0.);
        Ok(Value::Array(store.journal(since)))
    });
    let file_profile = profile;
    bridge.register("rules:file", move |_args, _sink| {
        let store = rules_store(&file_profile)?;
        Ok(json!(store.file().to_string_lossy()))
    });
}

fn provider_config(store: &Store, id: &str, key: &str, address: &str) -> Option<ProviderConfig> {
    let (name, default_base) = engine_base(id)?;
    let saved = store
        .read(&format!("providers/{id}"))
        .ok()
        .flatten()
        .filter(Value::is_object);
    let saved_key = saved
        .as_ref()
        .and_then(|value| value.get("api_key"))
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|key| !key.is_empty())
        .map(str::to_owned);
    let mut config = saved
        .as_ref()
        .and_then(|value| serde_json::from_value::<ProviderConfig>(value.clone()).ok())
        .unwrap_or_else(|| ProviderConfig {
            id: id.into(),
            name: name.into(),
            base_url: default_base.into(),
            api_key: String::new(),
            model: String::new(),
            kind: if id == "anthropic" {
                "anthropic".into()
            } else {
                "openai".into()
            },
        });
    if config.id.is_empty() {
        config.id = id.into();
    }
    if config.name.is_empty() {
        config.name = name.into();
    }
    if config.base_url.is_empty() && !matches!(id, "copilot" | "antigravity") {
        config.base_url = default_base.into();
    }
    if config.kind.is_empty() {
        config.kind = if id == "anthropic" {
            "anthropic".into()
        } else {
            "openai".into()
        };
    }
    if !address.trim().is_empty() {
        config.base_url = address.trim().to_owned();
    }
    config.api_key = if !key.trim().is_empty() {
        key.trim().to_owned()
    } else if let Some(saved_key) = saved_key {
        saved_key
    } else if !matches!(id, "local" | "basalt" | "custom") {
        providers::credential_get(id)
            .ok()
            .flatten()
            .unwrap_or_default()
    } else {
        String::new()
    };
    Some(config)
}

fn number_of(value: Option<&Value>) -> Option<f64> {
    match value? {
        Value::Number(number) => number.as_f64(),
        Value::Bool(flag) => Some(if *flag { 1. } else { 0. }),
        Value::String(text) => text.trim().parse().ok(),
        _ => None,
    }
}

fn price_number(value: Option<&Value>) -> Option<f64> {
    number_of(value).filter(|number| number.is_finite() && *number >= 0.)
}

fn price_tier(value: &Value) -> Map<String, Value> {
    let mut tier = Map::new();
    for (key, source) in [
        ("in", "prompt"),
        ("hit", "input_cache_read"),
        ("write", "input_cache_write"),
        ("out", "completion"),
    ] {
        if let Some(number) = price_number(value.get(source)) {
            tier.insert(key.into(), json!(number));
        }
    }
    tier
}

fn price_of(pricing: &Value) -> Option<Value> {
    let base = price_tier(pricing);
    base.get("in")?;
    let mut over: Vec<Value> = pricing
        .get("overrides")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter(|item| number_of(item.get("min_prompt_tokens")).is_some_and(|value| value > 0.))
        .map(|item| {
            let mut tier = price_tier(item);
            tier.insert(
                "at".into(),
                json!(
                    number_of(item.get("min_prompt_tokens"))
                        .unwrap_or(0.)
                        .round() as i64
                ),
            );
            Value::Object(tier)
        })
        .collect();
    over.sort_by(|a, b| {
        a.get("at")
            .and_then(Value::as_f64)
            .unwrap_or(0.)
            .total_cmp(&b.get("at").and_then(Value::as_f64).unwrap_or(0.))
    });
    let mut price = base;
    price.insert("over".into(), Value::Array(over));
    Some(Value::Object(price))
}

fn price_steps(pricing: &Value) -> Vec<Value> {
    let base = number_of(pricing.get("prompt")).unwrap_or(0.);
    let mut steps = Vec::<f64>::new();
    for item in pricing
        .get("overrides")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
    {
        let at = number_of(item.get("min_prompt_tokens"));
        let price = number_of(item.get("prompt"));
        if at.is_some_and(|at| at > 0. && at.is_finite())
            && (price.is_none_or(|price| price < 0.) || price.is_some_and(|price| price > base))
        {
            let rounded = at.unwrap_or(0.).round();
            if !steps.contains(&rounded) {
                steps.push(rounded);
            }
        }
    }
    steps.sort_by(f64::total_cmp);
    steps
        .into_iter()
        .map(|step| json!(step.round() as i64))
        .collect()
}

fn normalized_price_id(id: &str) -> String {
    let lower = id.to_ascii_lowercase();
    let no_tilde = lower.strip_prefix('~').unwrap_or(&lower);
    let base = no_tilde.split(':').next().unwrap_or("");
    let mut normalized = base.replace('.', "-");
    let bytes = normalized.as_bytes();
    if bytes.len() >= 7
        && bytes[bytes.len() - 7] == b'-'
        && bytes[bytes.len() - 6..].iter().all(u8::is_ascii_digit)
    {
        normalized.truncate(normalized.len() - 7);
    }
    normalized
}

fn parse_price_list(list: &Value) -> Map<String, Value> {
    let mut models = Map::new();
    for model in list.as_array().into_iter().flatten() {
        let id = model.get("id").and_then(Value::as_str).unwrap_or("");
        if id.is_empty() || id.starts_with('~') || id.contains(':') {
            continue;
        }
        let Some(pricing) = model.get("pricing") else {
            continue;
        };
        let Some(price) = price_of(pricing) else {
            continue;
        };
        models.insert(
            normalized_price_id(id),
            json!({"steps": price_steps(pricing), "price": price}),
        );
    }
    models
}

fn read_price_cache(profile: &Path) -> Option<Value> {
    let text = fs::read_to_string(profile.join("model-prices.json")).ok()?;
    let value: Value = serde_json::from_str(&text).ok()?;
    let version = value.get("version").and_then(Value::as_u64) == Some(2);
    let at = value
        .get("at")
        .and_then(Value::as_f64)
        .is_some_and(f64::is_finite);
    let models = value.get("models").is_some_and(Value::is_object);
    (version && at && models).then_some(value)
}

static PRICE_FAILED: OnceLock<Mutex<i64>> = OnceLock::new();

fn price_failed_recently(now: i64) -> bool {
    PRICE_FAILED
        .get_or_init(|| Mutex::new(0))
        .lock()
        .map(|last| now - *last < PRICE_RETRY_MS)
        .unwrap_or(false)
}

fn mark_price_failed(now: i64) {
    if let Ok(mut last) = PRICE_FAILED.get_or_init(|| Mutex::new(0)).lock() {
        *last = now;
    }
}

fn fetch_price_steps(profile: &Path) -> Value {
    let now = now_ms();
    let kept = read_price_cache(profile);
    if let Some(value) = &kept
        && value
            .get("at")
            .and_then(Value::as_f64)
            .is_some_and(|at| (now as f64) - at < DAY_MS as f64)
    {
        return value.clone();
    }
    if price_failed_recently(now) {
        return kept.unwrap_or_else(|| json!({"at": 0, "models": {}}));
    }
    let fetched = (|| -> Result<Value> {
        let client = HttpClient::builder()
            .connect_timeout(Duration::from_secs(10))
            .timeout(Duration::from_secs(20))
            .build()?;
        let response = client
            .get(PRICE_URL)
            .header("Accept", "application/json")
            .send()?;
        let status = response.status();
        if !status.is_success() {
            anyhow::bail!("OpenRouter answered {}", status.as_u16());
        }
        let body: Value = response.json()?;
        let list = body
            .get("data")
            .filter(|data| data.is_array())
            .ok_or_else(|| anyhow::anyhow!("OpenRouter sent no list of models"))?;
        Ok(json!({
            "version": 2,
            "at": now,
            "models": Value::Object(parse_price_list(list)),
        }))
    })();
    match fetched {
        Ok(value) => {
            let path = profile.join("model-prices.json");
            if let Some(parent) = path.parent() {
                let _ = fs::create_dir_all(parent);
            }
            let _ = fs::write(&path, value.to_string());
            value
        }
        Err(_) => {
            mark_price_failed(now);
            kept.unwrap_or_else(|| json!({"at": 0, "models": {}}))
        }
    }
}

/// Measure one OpenRouter model's endpoints for the optional fast tier.
fn openrouter_speed(base_url: &str, key: &str, model: &str) -> Value {
    let slug = model
        .split('/')
        .map(|part| utf8_percent_encode(part, NON_ALPHANUMERIC).to_string())
        .collect::<Vec<_>>()
        .join("/");
    let url = format!(
        "{}/models/{}/endpoints",
        base_url.trim_end_matches('/'),
        slug
    );
    let client = match HttpClient::builder()
        .connect_timeout(Duration::from_secs(10))
        .timeout(Duration::from_secs(10))
        .build()
    {
        Ok(client) => client,
        Err(error) => {
            return json!({"error": {"status": 0, "message": error.to_string()}});
        }
    };
    let response = match client
        .get(&url)
        .header("Authorization", format!("Bearer {key}"))
        .header("Accept", "application/json")
        .send()
    {
        Ok(response) => response,
        Err(error) => {
            return json!({"error": {"status": 0, "message": error.to_string()}});
        }
    };
    let status = response.status();
    if !status.is_success() {
        let body: Value = response.json().unwrap_or(Value::Null);
        let message = body
            .pointer("/error/message")
            .and_then(Value::as_str)
            .unwrap_or("OpenRouter speed check failed");
        return json!({"error": {"status": status.as_u16(), "message": message}});
    }
    let body: Value = match response.json() {
        Ok(body) => body,
        Err(error) => {
            return json!({"error": {"status": 0, "message": error.to_string()}});
        }
    };
    let fast = body
        .pointer("/data/endpoints")
        .and_then(Value::as_array)
        .is_some_and(|endpoints| {
            endpoints.iter().any(|endpoint| {
                let tier = endpoint.get("service_tier").and_then(Value::as_str);
                let active = endpoint
                    .get("status")
                    .is_none_or(|status| status.is_null() || status.as_i64() == Some(0));
                matches!(tier, Some("priority" | "fast")) && active
            })
        });
    json!({"fast": fast})
}

pub(super) fn register_llm(bridge: &Bridge, profile: PathBuf, store: Store) {
    let models_store = store.clone();
    bridge.register("llm:models", move |args, _sink| {
        let provider = arg_str(args, 0);
        if engine_base(provider).is_none() {
            return Ok(json!({"models": []}));
        }
        let key = args.get(1).and_then(Value::as_str).unwrap_or("");
        let extra = arg_object(args, 2);
        let address = extra
            .and_then(|extra| extra.get("address"))
            .and_then(Value::as_str)
            .unwrap_or("");
        let names: Vec<String> = extra
            .and_then(|extra| extra.get("names"))
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
            .filter_map(Value::as_str)
            .filter(|name| !name.is_empty())
            .take(50)
            .map(str::to_owned)
            .collect();
        let Some(config) = provider_config(&models_store, provider, key, address) else {
            return Ok(json!({"models": []}));
        };
        let cancel = AtomicBool::new(false);
        match providers::models_with_cancel(&config, &names, &cancel) {
            Ok(models) => Ok(json!({"models": models})),
            Err(error) => {
                let info = providers::failure_info(&error);
                Ok(json!({
                    "error": {
                        "status": info.status,
                        "code": info.code,
                        "message": if info.message.is_empty() { error.to_string() } else { info.message },
                    }
                }))
            }
        }
    });
    let account_store = store.clone();
    bridge.register("llm:account", move |args, _sink| {
        let provider = arg_str(args, 0);
        if !matches!(
            provider,
            "openai" | "anthropic" | "deepseek" | "openrouter" | "opencode-go" | "copilot"
        ) {
            return Ok(Value::Null);
        }
        let key = args.get(1).and_then(Value::as_str).unwrap_or("");
        let extra = arg_object(args, 2);
        let address = extra
            .and_then(|extra| extra.get("address"))
            .and_then(Value::as_str)
            .unwrap_or("");
        let Some(config) = provider_config(&account_store, provider, key, address) else {
            return Ok(Value::Null);
        };
        let cancel = AtomicBool::new(false);
        match accounts::account(&config, &cancel) {
            Ok(account) => Ok(json!({"account": account})),
            Err(error) => {
                let status = error
                    .downcast_ref::<accounts::AccountError>()
                    .map(|error| error.status)
                    .unwrap_or_else(|| providers::failure_info(&error).status);
                Ok(json!({"error": error.to_string(), "status": status}))
            }
        }
    });
    let speed_store = store;
    bridge.register("llm:speed", move |args, _sink| {
        let provider = arg_str(args, 0);
        let key = args.get(1).and_then(Value::as_str).unwrap_or("");
        let model = arg_str(args, 2);
        if provider != "openrouter" || model.is_empty() || model.len() > 512 {
            return Ok(json!({"fast": false}));
        }
        let config = provider_config(&speed_store, provider, key, "");
        let base = config
            .as_ref()
            .map(|config| config.base_url.clone())
            .filter(|base| !base.is_empty())
            .unwrap_or_else(|| "https://openrouter.ai/api/v1".into());
        let key = config.map(|config| config.api_key).unwrap_or_default();
        Ok(openrouter_speed(&base, &key, model))
    });
    bridge.register("llm:steps", move |_args, _sink| {
        Ok(fetch_price_steps(&profile))
    });
    bridge.register("llm:image", move |_args, _sink| {
        Ok(json!({"error": "Image generation is only available in the app window."}))
    });
}

fn auth_namespace(profile: &Path) -> String {
    let absolute = if profile.is_absolute() {
        profile.to_path_buf()
    } else {
        std::env::current_dir().unwrap_or_default().join(profile)
    };
    let mut normalized = PathBuf::new();
    for part in absolute.components() {
        match part {
            std::path::Component::CurDir => {}
            std::path::Component::ParentDir => {
                normalized.pop();
            }
            other => normalized.push(other.as_os_str()),
        }
    }
    format!(
        "gpui-{:x}",
        Sha256::digest(normalized.to_string_lossy().as_bytes())
    )
}

fn auth_service(profile: &Path) -> std::result::Result<ChatGptAuth, String> {
    let absolute = if profile.is_absolute() {
        profile.to_path_buf()
    } else {
        std::env::current_dir().unwrap_or_default().join(profile)
    };
    ChatGptAuth::native(&auth_namespace(&absolute)).map_err(|error| error.to_string())
}

fn status_or_error(service: &ChatGptAuth, error: impl ToString) -> Value {
    let mut status = service
        .status()
        .unwrap_or_else(|_| json!({"connected": false}));
    if let Some(object) = status.as_object_mut() {
        object.insert("error".into(), json!(error.to_string()));
    }
    status
}

pub(super) fn register_auth(bridge: &Bridge, profile: PathBuf) {
    let status_profile = profile.clone();
    bridge.register("auth:status", move |_args, _sink| {
        Ok(match auth_service(&status_profile) {
            Ok(service) => match service.status() {
                Ok(status) => status,
                Err(error) => json!({"connected": false, "error": error.to_string()}),
            },
            Err(error) => json!({"connected": false, "error": error}),
        })
    });
    let login_profile = profile.clone();
    bridge.register("auth:login", move |_args, _sink| {
        Ok(match auth_service(&login_profile) {
            Ok(service) => status_or_error(
                &service,
                "ChatGPT sign-in is only available in the app window.",
            ),
            Err(error) => json!({"connected": false, "error": error}),
        })
    });
    let cancel_profile = profile.clone();
    bridge.register("auth:cancel", move |_args, _sink| {
        Ok(match auth_service(&cancel_profile) {
            Ok(service) => match service.cancel().and_then(|()| service.status()) {
                Ok(status) => status,
                Err(error) => status_or_error(&service, error),
            },
            Err(error) => json!({"connected": false, "error": error}),
        })
    });
    let logout_profile = profile.clone();
    bridge.register("auth:logout", move |_args, _sink| {
        Ok(match auth_service(&logout_profile) {
            Ok(service) => match service.logout() {
                Ok(status) => status,
                Err(error) => status_or_error(&service, error),
            },
            Err(error) => json!({"connected": false, "error": error}),
        })
    });
    bridge.register("auth:limits", move |_args, _sink| {
        let Ok(service) = auth_service(&profile) else {
            return Ok(
                json!({"error": "The ChatGPT account service is unavailable.", "status": 0}),
            );
        };
        let cancel = AtomicBool::new(false);
        match service.limits(&cancel) {
            Ok(limits) => Ok(json!({"limits": limits})),
            Err(error) => {
                let status = error
                    .downcast_ref::<AuthError>()
                    .map(|error| error.status)
                    .unwrap_or(0);
                Ok(json!({"error": error.to_string(), "status": status}))
            }
        }
    });
}

pub(super) fn register_cli_providers(bridge: &Bridge, store: Store) {
    let copilot_status_store = store.clone();
    bridge.register("copilot:status", move |args, _sink| {
        let extra = arg_object(args, 0);
        let key = extra
            .and_then(|extra| extra.get("key"))
            .and_then(Value::as_str)
            .unwrap_or("");
        let address = extra
            .and_then(|extra| extra.get("address"))
            .and_then(Value::as_str)
            .unwrap_or("");
        let Some(mut config) = provider_config(&copilot_status_store, "copilot", key, address)
        else {
            return Ok(json!({"connected": false}));
        };
        if config.base_url == "https://api.githubcopilot.com" {
            config.base_url.clear();
        }
        let cancel = AtomicBool::new(false);
        match copilot::status(&config, &cancel) {
            Ok(status) => Ok(status),
            Err(error) => Ok(json!({"connected": false, "error": error.to_string()})),
        }
    });
    bridge.register("copilot:disconnect", move |_args, _sink| {
        copilot::disconnect();
        Ok(json!({"connected": false}))
    });
    let agy_status_store = store.clone();
    bridge.register("antigravity:status", move |args, _sink| {
        let extra = arg_object(args, 0);
        let address = extra
            .and_then(|extra| extra.get("address"))
            .and_then(Value::as_str)
            .unwrap_or("");
        let Some(config) = provider_config(&agy_status_store, "antigravity", "", address) else {
            return Ok(json!({"connected": false}));
        };
        let cancel = AtomicBool::new(false);
        match antigravity::status(&config, &cancel) {
            Ok(status) => Ok(status),
            Err(error) => Ok(json!({"connected": false, "error": error.to_string()})),
        }
    });
    let agy_login_store = store.clone();
    bridge.register("antigravity:login", move |args, _sink| {
        let payload = arg_object(args, 0);
        let address = payload
            .and_then(|payload| payload.get("address"))
            .and_then(Value::as_str)
            .unwrap_or("");
        let method = payload
            .and_then(|payload| payload.get("methodId"))
            .and_then(Value::as_str)
            .unwrap_or("gemini-api-key");
        let key = payload
            .and_then(|payload| payload.get("apiKey"))
            .and_then(Value::as_str)
            .unwrap_or("");
        let Some(config) = provider_config(&agy_login_store, "antigravity", "", address) else {
            return Ok(json!({"connected": false}));
        };
        let cancel = AtomicBool::new(false);
        match antigravity::login(&config, method, key, &cancel) {
            Ok(status) => Ok(status),
            Err(error) => Ok(json!({
                "connected": false,
                "code": "antigravity_error",
                "message": error.to_string(),
            })),
        }
    });
    bridge.register("antigravity:disconnect", move |_args, _sink| {
        antigravity::disconnect();
        Ok(json!({"connected": false}))
    });
    bridge.register("mcp:parse-json", move |args, _sink| {
        let text = arg_str(args, 0);
        let configs = mcp_config::parse_import_json(text).unwrap_or_default();
        Ok(Value::Array(configs))
    });
}
