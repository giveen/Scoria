//! Native handlers for the Source data channels exposed over the LAN web bridge.
//!
//! Each channel keeps the Source handler's argument order, return JSON shape and
//! event name. Responses use the native modules' own compatible storage formats:
//! `quick.json`, `notify.json`, `awake.json`, `store/*.json` for routines, calendar,
//! skills and feeds, plus the Source Rules store and provider account/model channels.
//! Operations that need the live app window (manual routine delivery, calendar
//! dialog import, live Rules hook execution, browser/LLM streaming windows) return an
//! explicit error instead of pretending they ran.
mod extra;
use crate::{
    awake,
    calendar::Calendar,
    localization::{js_string, js_truthy},
    notifications::Notifications,
    quick_config::{Config as QuickConfig, valid_shortcut},
    routines::RoutineService,
    skills::{Choices, Skills},
    store::Store,
    web_server::{Bridge, Sink},
};
use anyhow::Result;
use serde_json::{Map, Value, json};
use std::{
    collections::HashMap,
    path::{Path, PathBuf},
    sync::{Arc, Mutex},
};

const TONES: [&str; 7] = [
    "blue",
    "lilac",
    "green",
    "pink",
    "orange",
    "turquoise",
    "yellow",
];
const MAX_CALENDAR: usize = 5000;
const MAX_ROUTINES: usize = 50;
const MAX_TAGS: usize = 40;

fn platform() -> &'static str {
    match std::env::consts::OS {
        "macos" => "darwin",
        "windows" => "win32",
        name => name,
    }
}
fn arg_str(args: &[Value], index: usize) -> &str {
    args.get(index).and_then(Value::as_str).unwrap_or("")
}
fn arg_object(args: &[Value], index: usize) -> Option<&Map<String, Value>> {
    args.get(index).and_then(Value::as_object)
}
fn now_ms() -> i64 {
    chrono::Utc::now().timestamp_millis()
}
fn numberish(value: Option<&Value>) -> Option<f64> {
    match value? {
        Value::Number(number) => number.as_f64(),
        Value::Bool(flag) => Some(u8::from(*flag).into()),
        Value::String(text) => text.trim().parse().ok(),
        _ => None,
    }
}
/// Source `text(value, most)`: stringified, CRLF normalized, trimmed, sliced.
fn clean_text(value: Option<&Value>, most: usize) -> String {
    let raw = match value {
        None | Some(Value::Null) => String::new(),
        Some(value) => js_string(value),
    };
    let normalized = raw.replace("\r\n", "\n").replace('\r', "\n");
    normalized.trim().chars().take(most).collect()
}

fn register_quick(bridge: &Bridge, profile: PathBuf) {
    let state_profile = profile.clone();
    bridge.register("quick:get", move |_args, _sink| {
        let config = QuickConfig::load(&state_profile)?;
        Ok(quick_state(&config))
    });
    let set_profile = profile;
    bridge.register("quick:set", move |args, _sink| {
        let Some(next) = arg_object(args, 0) else {
            return Ok(Value::Null);
        };
        let current = QuickConfig::load(&set_profile).unwrap_or_default();
        let mut updated = current.clone();
        updated.on = !matches!(next.get("on"), Some(Value::Bool(false)));
        updated.startup = next.get("startup").map(js_truthy).unwrap_or(false);
        if let Some(shortcut) = next
            .get("shortcut")
            .and_then(Value::as_str)
            .filter(|shortcut| valid_shortcut(shortcut))
        {
            updated.shortcut = shortcut.to_owned();
        }
        Store::new(set_profile.clone()).write("quick", &serde_json::to_value(&updated)?)?;
        Ok(quick_state(&updated))
    });
}

fn quick_state(config: &QuickConfig) -> Value {
    json!({
        "on": config.on,
        "shortcut": config.shortcut,
        "startup": config.startup,
        "failed": false,
        "canStart": false,
        "platform": platform(),
    })
}

fn register_notify(bridge: &Bridge, profile: PathBuf) {
    let get_profile = profile.clone();
    bridge.register("notify:get", move |_args, _sink| {
        let config = Notifications::new(Store::new(get_profile.clone())).config()?;
        Ok(json!({"on": config.on, "sound": config.sound}))
    });
    bridge.register("notify:set", move |args, _sink| {
        let Some(next) = arg_object(args, 0) else {
            return Ok(Value::Null);
        };
        let on = !matches!(next.get("on"), Some(Value::Bool(false)));
        let sound = !matches!(next.get("sound"), Some(Value::Bool(false)));
        let config = Notifications::new(Store::new(profile.clone())).set(Some(on), Some(sound))?;
        Ok(json!({"on": config.on, "sound": config.sound}))
    });
}

fn awake_config(profile: &Path) -> awake::Config {
    Store::new(profile.to_path_buf())
        .read("awake")
        .ok()
        .flatten()
        .and_then(|value| serde_json::from_value(value).ok())
        .unwrap_or_default()
}
fn routines_held(store: &Store) -> bool {
    store
        .read("routines")
        .ok()
        .flatten()
        .and_then(|value| value.get("items").and_then(Value::as_array).cloned())
        .is_some_and(|items| {
            items.iter().any(|item| {
                let paused = item.get("paused").map(js_truthy).unwrap_or(false);
                let next = item.get("next").and_then(Value::as_i64).unwrap_or(0);
                !paused && next > 0
            })
        })
}
fn awake_state(profile: &Path, store: &Store) -> Value {
    let config = awake_config(profile);
    json!({
        "on": config.on,
        "lid": config.lid,
        "held": routines_held(store),
        "platform": platform(),
    })
}

fn register_awake(bridge: &Bridge, profile: PathBuf, store: Store) {
    let get_profile = profile.clone();
    let get_store = store.clone();
    bridge.register("awake:get", move |_args, _sink| {
        Ok(awake_state(&get_profile, &get_store))
    });
    bridge.register("awake:set", move |args, _sink| {
        let Some(next) = arg_object(args, 0) else {
            return Ok(Value::Null);
        };
        let on = !matches!(next.get("on"), Some(Value::Bool(false)));
        let lid = next.get("lid").map(js_truthy).unwrap_or(false);
        Store::new(profile.clone()).update("awake", |previous| {
            let mut value = previous
                .filter(Value::is_object)
                .unwrap_or_else(|| json!({"on": on, "lid": lid}));
            value["on"] = json!(on);
            value["lid"] = json!(lid);
            Ok(value)
        })?;
        Ok(awake_state(&profile, &store))
    });
}

fn routine_error(error: &anyhow::Error) -> Value {
    let message = error.to_string();
    let lower = message.to_lowercase();
    let code = if lower.contains("task text") {
        "text"
    } else if lower.contains("a chat") {
        "chat"
    } else if lower.contains("past") {
        "past"
    } else if lower.contains("list is full") {
        "full"
    } else if lower.contains("does not exist") {
        "none"
    } else if lower.contains("rule")
        || lower.contains("schedule")
        || lower.contains("time")
        || lower.contains("day")
        || lower.contains("week")
        || lower.contains("hour")
        || lower.contains("minute")
        || lower.contains("between")
        || lower.contains("unknown")
    {
        "rule"
    } else {
        return json!({"error": message});
    };
    json!({"error": code})
}

fn routine_items(service: &RoutineService) -> Result<Value> {
    Ok(serde_json::to_value(service.list()?)?)
}

fn register_routines(bridge: &Bridge, store: Store) {
    let list_store = store.clone();
    bridge.register("routines:list", move |_args, _sink| {
        let service = RoutineService::new(list_store.clone())?;
        Ok(serde_json::to_value(service.list()?)?)
    });
    let add_store = store.clone();
    bridge.register("routines:add", move |args, sink| {
        let data = args.first().cloned().unwrap_or_else(|| json!({}));
        let service = RoutineService::new(add_store.clone())?;
        if service.list()?.len() >= MAX_ROUTINES {
            return Ok(json!({"error": "full"}));
        }
        match service.add(data) {
            Ok(item) => {
                let items = routine_items(&service)?;
                sink("routines:changed", vec![items]);
                Ok(json!({"item": item}))
            }
            Err(error) => Ok(routine_error(&error)),
        }
    });
    let update_store = store.clone();
    bridge.register("routines:update", move |args, sink| {
        let id = arg_str(args, 0);
        let changes = match args.get(1) {
            Some(value) if value.is_object() => value.clone(),
            _ => json!({}),
        };
        let service = RoutineService::new(update_store.clone())?;
        match service.update(id, &changes) {
            Ok(item) => {
                let items = routine_items(&service)?;
                sink("routines:changed", vec![items]);
                Ok(json!({"item": item}))
            }
            Err(error) => Ok(routine_error(&error)),
        }
    });
    let remove_store = store.clone();
    bridge.register("routines:remove", move |args, sink| {
        let id = arg_str(args, 0);
        let service = RoutineService::new(remove_store.clone())?;
        let removed = service.remove(id)?;
        if removed {
            let items = routine_items(&service)?;
            sink("routines:changed", vec![items]);
        }
        Ok(json!({"ok": removed}))
    });
    let now_store = store.clone();
    bridge.register("routines:now", move |args, _sink| {
        let id = arg_str(args, 0);
        let exists = now_store
            .read("routines")
            .ok()
            .flatten()
            .and_then(|value| value.get("items").and_then(Value::as_array).cloned())
            .is_some_and(|items| {
                items
                    .iter()
                    .any(|item| item.get("id").and_then(Value::as_str) == Some(id))
            });
        if !exists {
            return Ok(json!({"error": "none"}));
        }
        Ok(json!({
            "error": "unavailable",
            "detail": "Manual routine runs are dispatched by the native app window, not by the web bridge.",
        }))
    });
    let forget_store = store;
    bridge.register("routines:forget", move |args, sink| {
        let chat = arg_str(args, 0);
        let service = RoutineService::new(forget_store.clone())?;
        let removed = service.forget_chat(chat)?;
        if removed > 0 {
            let items = routine_items(&service)?;
            sink("routines:changed", vec![items]);
        }
        Ok(json!(true))
    });
}

fn calendar_error(error: &anyhow::Error) -> Value {
    let message = error.to_string();
    let lower = message.to_lowercase();
    if lower.contains("full") {
        json!({"error": "full"})
    } else if lower.contains("does not exist") {
        json!({"error": "none"})
    } else if lower.contains("title") {
        json!({"error": "title"})
    } else {
        json!({"error": message})
    }
}

fn broadcast_calendar(sink: &Sink, store: &Store, calendar: &Calendar) -> Result<()> {
    sink(
        "calendar:changed",
        vec![extra::calendar_snapshot(store, calendar)?],
    );
    Ok(())
}

fn unsupported(detail: &str) -> Value {
    json!({"error": "unavailable", "detail": detail})
}

fn register_calendar(bridge: &Bridge, store: Store) {
    let get_store = store.clone();
    bridge.register("calendar:get", move |_args, _sink| {
        let calendar = Calendar::load(&get_store)?;
        extra::calendar_snapshot(&get_store, &calendar)
    });
    let add_store = store.clone();
    bridge.register("calendar:add", move |args, sink| {
        let data = args.first().cloned().unwrap_or_else(|| json!({}));
        let mut calendar = Calendar::load(&add_store)?;
        if calendar.items.len() >= MAX_CALENDAR {
            return Ok(json!({"error": "full"}));
        }
        match calendar.add(data) {
            Ok(id) => {
                let item = calendar
                    .items
                    .iter()
                    .find(|item| item.id == id)
                    .map(serde_json::to_value)
                    .transpose()?;
                calendar.save(&add_store)?;
                broadcast_calendar(sink, &add_store, &calendar)?;
                Ok(json!({"item": item}))
            }
            Err(error) => Ok(calendar_error(&error)),
        }
    });
    let update_store = store.clone();
    bridge.register("calendar:update", move |args, sink| {
        let id = arg_str(args, 0);
        let changes = match args.get(1) {
            Some(value) if value.is_object() => value.clone(),
            _ => json!({}),
        };
        let mut calendar = Calendar::load(&update_store)?;
        match calendar.update(id, &changes) {
            Ok(()) => {
                let item = calendar
                    .items
                    .iter()
                    .find(|item| item.id == id)
                    .map(serde_json::to_value)
                    .transpose()?;
                calendar.save(&update_store)?;
                broadcast_calendar(sink, &update_store, &calendar)?;
                Ok(json!({"item": item}))
            }
            Err(error) => Ok(calendar_error(&error)),
        }
    });
    let remove_store = store.clone();
    bridge.register("calendar:remove", move |args, sink| {
        let id = arg_str(args, 0);
        let mut calendar = Calendar::load(&remove_store)?;
        let removed = calendar.delete(id);
        if removed {
            calendar.save(&remove_store)?;
            broadcast_calendar(sink, &remove_store, &calendar)?;
        }
        Ok(json!({"ok": removed}))
    });
    let restore_store = store.clone();
    bridge.register("calendar:restore", move |args, sink| {
        let Some(data) = args.first() else {
            return Ok(json!({"error": "none"}));
        };
        let mut calendar = Calendar::load(&restore_store)?;
        match extra::restore_item(&mut calendar, data) {
            Ok(item) => {
                calendar.save(&restore_store)?;
                broadcast_calendar(sink, &restore_store, &calendar)?;
                Ok(json!({"item": serde_json::to_value(item)?}))
            }
            Err(code) => Ok(json!({"error": code})),
        }
    });
    let tags_store = store.clone();
    bridge.register("calendar:tags", move |args, sink| {
        let Some(values) = args.first().and_then(Value::as_array) else {
            return Ok(json!({"error": "tags"}));
        };
        let mut tags = Vec::new();
        for value in values.iter().take(MAX_TAGS) {
            let name = clean_text(value.get("name"), 40);
            if name.is_empty() {
                continue;
            }
            let id = value
                .get("id")
                .and_then(Value::as_str)
                .filter(|id| !id.is_empty())
                .map(str::to_owned)
                .unwrap_or_else(|| format!("t{}", uuid::Uuid::new_v4().simple()));
            let tone = value
                .get("tone")
                .and_then(Value::as_str)
                .filter(|tone| TONES.contains(tone))
                .unwrap_or("blue");
            tags.push(json!({"id": id, "name": name, "tone": tone}));
        }
        let mut calendar = Calendar::load(&tags_store)?;
        calendar.tags = tags;
        let ids: Vec<String> = calendar
            .tags
            .iter()
            .filter_map(|tag| tag.get("id").and_then(Value::as_str).map(str::to_owned))
            .collect();
        for item in &mut calendar.items {
            if let Some(tag) = &item.tag
                && !ids.iter().any(|id| id == tag)
            {
                item.tag = None;
            }
        }
        calendar.save(&tags_store)?;
        broadcast_calendar(sink, &tags_store, &calendar)?;
        Ok(json!({"tags": calendar.tags}))
    });
    let snooze_store = store.clone();
    bridge.register("calendar:snooze", move |args, sink| {
        let Some(id) = args.first().and_then(Value::as_str) else {
            return Ok(json!({"error": "none"}));
        };
        let Some(key) = args.get(1).and_then(Value::as_str) else {
            return Ok(json!({"error": "none"}));
        };
        let minutes = numberish(args.get(2)).unwrap_or(0.0);
        let mut calendar = Calendar::load(&snooze_store)?;
        match calendar.snooze(id, key, minutes, now_ms()) {
            Ok(true) => {
                calendar.save(&snooze_store)?;
                broadcast_calendar(sink, &snooze_store, &calendar)?;
                Ok(json!({"ok": true}))
            }
            Ok(false) => Ok(json!({"error": "none"})),
            Err(error) => Ok(calendar_error(&error)),
        }
    });
    let feed_store = store.clone();
    bridge.register("calendar:feed", move |args, sink| {
        let result = extra::calendar_feed_add(&feed_store, args)?;
        if result.get("error").is_none() {
            let calendar = Calendar::load(&feed_store)?;
            broadcast_calendar(sink, &feed_store, &calendar)?;
        }
        Ok(result)
    });
    let feed_update_store = store.clone();
    bridge.register("calendar:feed-update", move |args, sink| {
        let id = arg_str(args, 0);
        let changes = match args.get(1) {
            Some(value) if value.is_object() => value.clone(),
            _ => json!({}),
        };
        let mut calendar = Calendar::load(&feed_update_store)?;
        let Some(feed) = calendar
            .feeds
            .iter_mut()
            .find(|feed| feed.get("id").and_then(Value::as_str) == Some(id))
        else {
            return Ok(json!({"error": "none"}));
        };
        if changes.get("name").is_some() {
            let name = clean_text(changes.get("name"), 80);
            if !name.is_empty() {
                feed["name"] = json!(name);
            }
        }
        if let Some(tone) = changes
            .get("tone")
            .and_then(Value::as_str)
            .filter(|tone| TONES.contains(tone))
        {
            feed["tone"] = json!(tone);
        }
        if let Some(on) = changes.get("on") {
            feed["on"] = json!(js_truthy(on));
        }
        let result = feed.clone();
        calendar.save(&feed_update_store)?;
        broadcast_calendar(sink, &feed_update_store, &calendar)?;
        Ok(json!({"feed": result}))
    });
    let feed_remove_store = store.clone();
    bridge.register("calendar:feed-remove", move |args, sink| {
        let id = arg_str(args, 0);
        let mut calendar = Calendar::load(&feed_remove_store)?;
        calendar
            .feeds
            .retain(|feed| feed.get("id").and_then(Value::as_str) != Some(id));
        calendar.save(&feed_remove_store)?;
        let mut cache = extra::feed_cache(&feed_remove_store);
        cache.remove(id);
        extra::write_feed_cache(&feed_remove_store, &cache)?;
        broadcast_calendar(sink, &feed_remove_store, &calendar)?;
        Ok(json!({"ok": true}))
    });
    let feed_refresh_store = store.clone();
    bridge.register("calendar:feed-refresh", move |args, sink| {
        let result = extra::calendar_feed_refresh(&feed_refresh_store, arg_str(args, 0))?;
        if result.get("error").is_none() {
            let calendar = Calendar::load(&feed_refresh_store)?;
            broadcast_calendar(sink, &feed_refresh_store, &calendar)?;
        }
        Ok(result)
    });
    bridge.register("calendar:import", move |_args, _sink| {
        Ok(unsupported(
            "Importing a calendar file needs the native file picker and is not available through the web bridge yet.",
        ))
    });
}

fn default_skills(profile: &Path) -> Skills {
    let home = std::env::var_os("SCORIA_SKILLS_HOME")
        .map(PathBuf::from)
        .unwrap_or_else(|| dirs::home_dir().unwrap_or_default());
    let chats = std::env::var_os("SCORIA_CHATS_HOME")
        .map(PathBuf::from)
        .unwrap_or_else(|| dirs::home_dir().unwrap_or_default().join("Scoria/Chats"));
    Skills::new(home, chats, vec![profile.to_path_buf()])
}

/// Register Source's `skills:*` data channels for one shared Skills instance so
/// `prepare` staging tokens stay valid across browser calls.
pub fn register_skills(bridge: &Bridge, skills: Skills) {
    let names: Arc<Mutex<HashMap<String, String>>> = Arc::new(Mutex::new(HashMap::new()));
    let list_service = skills.clone();
    bridge.register("skills:list", move |args, _sink| {
        let cwd = args.first().and_then(Value::as_str).map(PathBuf::from);
        let items = list_service.list(cwd.as_deref()).unwrap_or_default();
        let mut values = Vec::new();
        for skill in items {
            let mut value = serde_json::to_value(&skill)?;
            if let Some(object) = value.as_object_mut() {
                object.remove("file");
            }
            values.push(value);
        }
        Ok(Value::Array(values))
    });
    let read_service = skills.clone();
    bridge.register("skills:read", move |args, _sink| {
        let name = arg_str(args, 0);
        let cwd = args.get(1).and_then(Value::as_str).map(PathBuf::from);
        match read_service.read(name, cwd.as_deref()) {
            Ok(Some(document)) => Ok(serde_json::to_value(&document)?),
            Ok(None) | Err(_) => Ok(Value::Null),
        }
    });
    let prepare_service = skills.clone();
    let prepare_names = names.clone();
    bridge.register("skills:prepare", move |args, _sink| {
        let url = arg_str(args, 0);
        let want = arg_str(args, 1);
        match prepare_service.prepare(url, want) {
            Ok(prepared) => {
                if let Some(name) = prepared.skill.get("name").and_then(Value::as_str)
                    && let Ok(mut map) = prepare_names.lock()
                {
                    map.insert(prepared.token.clone(), name.to_owned());
                }
                Ok(serde_json::to_value(&prepared)?)
            }
            Err(error) => {
                if let Some(choices) = error.downcast_ref::<Choices>() {
                    Ok(json!({"error": error.to_string(), "choices": choices.choices}))
                } else {
                    Ok(json!({"error": error.to_string()}))
                }
            }
        }
    });
    let commit_service = skills.clone();
    let commit_names = names.clone();
    bridge.register("skills:commit", move |args, sink| {
        let token = arg_str(args, 0).to_owned();
        let name = commit_names
            .lock()
            .ok()
            .and_then(|mut map| map.remove(&token));
        let updated = name.as_deref().is_some_and(|name| {
            commit_service
                .list(None)
                .map(|items| items.iter().any(|skill| skill.name == name))
                .unwrap_or(false)
        });
        match commit_service.commit(&token) {
            Ok(skill) => {
                let files = commit_service
                    .read(&skill.name, None)
                    .ok()
                    .flatten()
                    .map(|document| document.files)
                    .unwrap_or_default();
                let mut value = serde_json::to_value(&skill)?;
                value["files"] = json!(files);
                sink("skills:changed", vec![]);
                Ok(json!({"skill": value, "updated": updated}))
            }
            Err(error) => {
                let message = error.to_string();
                if message.contains("no longer waiting") {
                    Ok(json!({
                        "error": "This skill is no longer waiting to be added: add it again."
                    }))
                } else {
                    Ok(json!({"error": format!("The skill could not be put in place: {message}")}))
                }
            }
        }
    });
    let discard_service = skills;
    bridge.register("skills:discard", move |args, _sink| {
        let token = arg_str(args, 0);
        if let Ok(mut map) = names.lock() {
            map.remove(token);
        }
        Ok(Value::Bool(discard_service.discard(token).unwrap_or(false)))
    });
}

/// Register all native data channels. `store:*` and `keys:write` are registered by
/// `web_server`; live window-only channels stay with the app UI.
pub fn register(bridge: &Bridge, profile: PathBuf, store: Store) {
    register_quick(bridge, profile.clone());
    register_notify(bridge, profile.clone());
    register_awake(bridge, profile.clone(), store.clone());
    register_routines(bridge, store.clone());
    extra::register_rules(bridge, profile.clone());
    extra::register_llm(bridge, profile.clone(), store.clone());
    extra::register_auth(bridge, profile.clone());
    extra::register_cli_providers(bridge, store.clone());
    register_calendar(bridge, store);
    register_skills(bridge, default_skills(&profile));
}
