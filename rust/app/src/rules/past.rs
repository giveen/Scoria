//! History preview only: this module has no handler or process/network access.
use super::{Matcher, StepContext, step_facts};
use crate::js_value::{self, string, truthy};
use anyhow::{Result, bail};
use serde_json::{Value, json};
use std::{cmp::Ordering, collections::BTreeMap};

fn text(value: Option<&Value>) -> String {
    value.filter(|v| truthy(v)).map(string).unwrap_or_default()
}
fn snippet(text: &str) -> String {
    String::from_utf16_lossy(&text.encode_utf16().take(120).collect::<Vec<_>>())
}
fn collapsed(text: &str) -> String {
    let mut out = String::new();
    let mut previous = false;
    for ch in text.chars() {
        let space = js_value::trim(ch.encode_utf8(&mut [0; 4])).is_empty();
        if !space || !previous {
            out.push(if space { ' ' } else { ch });
        }
        previous = space;
    }
    out
}
fn rows(value: Option<&Value>) -> Result<&[Value]> {
    match value.filter(|v| truthy(v)) {
        None => Ok(&[]),
        Some(Value::Array(rows)) => Ok(rows),
        Some(_) => bail!("Rule history rows must be arrays"),
    }
}
fn hit(chat: &Value, entry: &Value, what: Value) -> Value {
    let mut result = serde_json::Map::new();
    if let Some(at) = entry.get("at").filter(|v| truthy(v)).or(chat.get("at")) {
        result.insert("at".into(), at.clone());
    }
    if let Some(title) = chat.get("title") {
        result.insert("chat".into(), title.clone());
    }
    result.insert("what".into(), what);
    Value::Object(result)
}
fn word(ch: char) -> bool {
    ch.is_ascii_alphanumeric() || ch == '_'
}
fn failed(text: &str) -> bool {
    text.strip_prefix("Error")
        .is_some_and(|s| !s.starts_with(word))
        || text.strip_prefix("Exit code ").is_some_and(|s| {
            !s.strip_prefix('0')
                .is_some_and(|tail| !tail.starts_with(word))
        })
}

fn key(value: Option<&Value>) -> Option<String> {
    match value {
        Some(Value::Array(_) | Value::Object(_)) => None,
        Some(value) => Some(js_value::json_stringify(value)),
        None => Some("undefined".into()),
    }
}

/// Match already-loaded histories without executing actions. The caller owns the
/// seven-day/protected-chat filter and path resolver; errors abort the preview.
pub fn past(
    matcher: &mut Matcher<'_>,
    rule: &Value,
    chats: &[Value],
    mut place: impl FnMut(&str, Option<&Value>) -> Option<Value>,
) -> Result<Vec<Value>> {
    let mut out = Vec::new();
    let mut visited = 0usize;
    let event = rule["event"].as_str().unwrap_or_default();
    let tools = matches!(
        event,
        "PreToolUse" | "PermissionRequest" | "PostToolUse" | "PostToolUseFailure"
    );
    for chat in chats {
        matcher.check()?;
        if chat["kind"] == "chat" {
            continue;
        }
        for entry in rows(chat.get("messages"))? {
            matcher.check()?;
            visited += 1;
            if visited > 100_000 {
                bail!("Rule history preview exceeds 100000 entries or calls")
            }
            if event == "UserPromptSubmit" && entry["role"] == "user" {
                let prompt = entry
                    .get("text")
                    .filter(|v| truthy(v))
                    .cloned()
                    .unwrap_or(json!(""));
                if matcher.applies(rule, event, &json!({"prompt":prompt}))? {
                    out.push(hit(chat, entry, json!(snippet(&text(entry.get("text"))))));
                }
            }
            if entry["role"] != "assistant" {
                continue;
            }
            if event == "Stop" && matcher.applies(rule, event, &json!({}))? {
                out.push(hit(
                    chat,
                    entry,
                    json!(snippet(&collapsed(&text(entry.get("content"))))),
                ));
            }
            if !tools {
                continue;
            }
            let steps = rows(entry.get("steps"))?;
            let mut results = BTreeMap::new();
            for step in steps {
                matcher.check()?;
                visited += 1;
                if visited > 100_000 {
                    bail!("Rule history preview exceeds 100000 entries or calls")
                }
                if step["role"] == "tool"
                    && let Some(id) = key(step.get("tool_call_id"))
                {
                    results.insert(id, text(step.get("content")));
                }
            }
            let cwd = chat["cwd"].as_str().unwrap_or_default();
            for step in steps {
                matcher.check()?;
                for call in rows(step.get("tool_calls"))? {
                    matcher.check()?;
                    visited += 1;
                    if visited > 100_000 {
                        bail!("Rule history preview exceeds 100000 entries or calls")
                    }
                    let function = &call["function"];
                    let name = text(function.get("name"));
                    if matches!(
                        name.as_str(),
                        "notepad"
                            | "routine"
                            | "calendar"
                            | "memory"
                            | "record"
                            | "plan"
                            | "ask_user"
                            | "skill"
                    ) {
                        continue;
                    }
                    let args = serde_json::from_str::<Value>(&text(function.get("arguments")))
                        .ok()
                        .filter(truthy)
                        .unwrap_or(json!({}));
                    let facts = step_facts(
                        &name,
                        &args,
                        StepContext {
                            cwd,
                            ..Default::default()
                        },
                        |p| place(cwd, p),
                    );
                    let result = key(call.get("id")).and_then(|id| results.get(&id));
                    let failure = failed(result.map(String::as_str).unwrap_or_default());
                    if event == "PostToolUse" && failure
                        || event == "PostToolUseFailure" && !failure
                    {
                        continue;
                    }
                    if matcher.applies(rule, event, &facts)? {
                        let what = ["command", "path", "url", "query"]
                            .iter()
                            .find_map(|key| facts.get(key).filter(|v| truthy(v)))
                            .cloned()
                            .unwrap_or(json!(name));
                        out.push(hit(chat, entry, what));
                    }
                }
            }
        }
    }
    out.sort_by(|a, b| {
        let at = |v: &Value| match v.get("at").filter(|v| truthy(v)) {
            None => 0.,
            Some(value) => js_value::numeric(Some(value)).unwrap_or(f64::NAN),
        };
        at(b).partial_cmp(&at(a)).unwrap_or(Ordering::Equal)
    });
    Ok(out)
}
