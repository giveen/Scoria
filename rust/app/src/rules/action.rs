//! Action orchestration. Effect ownership and approval belong to the application host.
use super::{HookContext, Outcome, input_of, read_answer, read_verdict};
use crate::js_value::{self, string, truthy};
use anyhow::{Result, ensure};
use regex::{Captures, Regex};
use serde_json::{Map, Value, json};
use std::sync::{
    LazyLock,
    atomic::{AtomicBool, Ordering},
};

/// Implementations must await/reap synchronous work on cancellation. Async
/// handlers must be admitted into an application-owned task registry, retained
/// across turn completion and cancelled/reaped at application shutdown.
/// Neither rule JSON nor model output may supply execution approval.
#[allow(async_fn_in_trait)]
pub trait ActionHost {
    async fn run(&self, handler: Value, input: Value, effort: Option<Value>) -> Result<Value>;
    fn start_owned(&self, handler: Value, input: Value) -> Result<()>;
    async fn ask(&self, messages: Vec<Value>, action: &Value) -> Result<Value>;
    fn can_ask(&self) -> bool;
    fn notify(&self, rule: &Value, text: Value) -> Result<()>;
    fn log(&self, line: Value) -> Result<()>;
}

#[derive(Clone, Copy)]
pub struct ActionContext<'a> {
    pub hook: HookContext<'a>,
    pub lang: &'a str,
    pub cancel: &'a AtomicBool,
}
impl ActionContext<'_> {
    pub(super) fn check(&self) -> Result<()> {
        ensure!(
            !self.cancel.load(Ordering::Acquire),
            "Rule execution cancelled"
        );
        Ok(())
    }
}
fn text(value: &Value) -> String {
    if truthy(value) {
        string(value)
    } else {
        String::new()
    }
}
fn property(value: &Value, name: &str) -> Option<Value> {
    match value {
        Value::Object(map) => map.get(name).cloned(),
        Value::Array(values) => {
            if name == "length" {
                Some(json!(values.len()))
            } else {
                name.parse::<usize>()
                    .ok()
                    .filter(|i| i.to_string() == name)
                    .and_then(|i| values.get(i).cloned())
            }
        }
        Value::String(text) => {
            if name == "length" {
                Some(json!(text.encode_utf16().count()))
            } else {
                name.parse::<usize>()
                    .ok()
                    .filter(|i| i.to_string() == name)
                    .and_then(|i| text.encode_utf16().nth(i))
                    .map(|unit| json!(String::from_utf16_lossy(&[unit])))
            }
        }
        _ => None,
    }
}
fn spread(value: &Value) -> Map<String, Value> {
    match value {
        Value::Object(map) => map.clone(),
        Value::Array(values) => values
            .iter()
            .enumerate()
            .map(|(i, v)| (i.to_string(), v.clone()))
            .collect(),
        Value::String(text) => text
            .encode_utf16()
            .enumerate()
            .map(|(i, v)| (i.to_string(), json!(String::from_utf16_lossy(&[v]))))
            .collect(),
        _ => Map::new(),
    }
}
pub(super) fn say(value: &Value, facts: &Value) -> String {
    static TEMPLATE: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"\$?\{([A-Za-z0-9_.]+)\}").expect("Source rule template"));
    let mut own = spread(facts);
    own.extend(spread(&facts["extra"]));
    let own = Value::Object(own);
    TEMPLATE
        .replace_all(&text(value), |capture: &Captures<'_>| {
            let found = capture[1]
                .split('.')
                .try_fold(own.clone(), |at, key| property(&at, key));
            match found {
                None | Some(Value::Null) => String::new(),
                Some(value @ (Value::Object(_) | Value::Array(_))) => {
                    js_value::json_stringify(&value)
                }
                Some(value) => string(&value),
            }
        })
        .into_owned()
}
pub(super) fn journal(
    rule: &Value,
    event: &str,
    facts: &Value,
    chat: &str,
    decision: &str,
) -> Value {
    let mut line = Map::from_iter([
        ("decision".into(), json!(decision)),
        ("event".into(), json!(event)),
        ("chat".into(), json!(chat)),
    ]);
    for (key, source) in [
        ("rule", rule.get("name")),
        ("id", rule.get("id")),
        ("tool", facts.get("tool")),
        ("command", facts.get("command")),
        ("path", facts.get("path")),
        ("url", facts.get("url")),
    ] {
        if let Some(value) = source {
            line.insert(key.into(), value.clone());
        }
    }
    Value::Object(line)
}
const JUDGE: &str = "You check one moment of an AI agent's work against a rule the user set. You get the rule and the moment as JSON. Answer with one JSON object and nothing else: {\"ok\": true} when the rule lets the work go on, or {\"ok\": false, \"reason\": \"what is wrong, in one or two plain sentences for the agent\"}. Add \"impossible\": true only when the agent cannot possibly meet the rule.";
fn language(lang: &str) -> Option<&'static str> {
    match lang {
        "en" => Some("English"),
        "ru" => Some("Russian"),
        "fr" => Some("French"),
        "it" => Some("Italian"),
        "pt" => Some("Portuguese"),
        "uk" => Some("Ukrainian"),
        "zh" => Some("Chinese"),
        _ => None,
    }
}
fn prompt(action: &Value, input: &Value) -> String {
    let raw = text(&action["prompt"]);
    let input = js_value::json_stringify(input);
    if !raw.contains("$ARGUMENTS") {
        return format!(
            "{}\n\n{input}",
            action
                .get("prompt")
                .map(string)
                .unwrap_or("undefined".into())
        );
    }
    let mut out = String::new();
    let mut at = 0;
    for (index, _) in raw.match_indices("$ARGUMENTS") {
        out.push_str(&raw[at..index]);
        if index > 0 && raw.as_bytes()[index - 1] == b'\\' {
            out.push_str("$ARGUMENTS")
        } else {
            out.push_str(&input)
        }
        at = index + 10;
    }
    out.push_str(&raw[at..]);
    out.replace("\\$", "$")
}

/// Execute one action of an already-selected, validated and trusted rule.
/// Callers must still apply private/workspace guards to rewritten tool inputs.
pub async fn execute_action(
    host: &impl ActionHost,
    rule: &Value,
    action: &Value,
    event: &str,
    facts: &Value,
    context: ActionContext<'_>,
) -> Result<Outcome> {
    context.check()?;
    let mut out = Outcome::default();
    let name = rule.get("name").map(string).unwrap_or("undefined".into());
    let reason = say(&action["reason"], facts);
    match action["type"].as_str().unwrap_or_default() {
        "allow" => out.decision = Some("allow".into()),
        "deny" => {
            let reason = if reason.is_empty() {
                format!("The rule “{name}” does not allow this")
            } else {
                reason
            };
            if matches!(event, "PreToolUse" | "PermissionRequest") {
                out.decision = Some("deny".into());
                out.reason = reason
            } else {
                out.block = true;
                out.block_reason = reason
            }
        }
        "ask" => {
            out.decision = Some("ask".into());
            out.reason = reason
        }
        "context" => out.context.push(say(&action["text"], facts)),
        "keepGoing" => {
            out.block = true;
            out.block_reason = if reason.is_empty() {
                format!("Not done yet, by the rule “{name}”.")
            } else {
                reason
            }
        }
        "stop" => {
            out.stop = true;
            out.stop_reason = if reason.is_empty() {
                format!("Stopped by the rule “{name}”")
            } else {
                reason
            }
        }
        "notify" => {
            let said = say(&action["text"], facts);
            host.notify(
                rule,
                if said.is_empty() {
                    rule["name"].clone()
                } else {
                    json!(said)
                },
            )?;
        }
        "log" => host.log(journal(rule, event, facts, context.hook.chat, "log"))?,
        "check" => {
            let mut handler = json!({"type":"command","timeout":action.get("timeout").filter(|v|truthy(v)).cloned().unwrap_or(json!(600))});
            for key in ["command", "shell"] {
                if let Some(value) = action.get(key) {
                    handler[key] = value.clone()
                }
            }
            let result = host
                .run(handler, input_of(event, facts, context.hook), None)
                .await
                .unwrap_or_else(|e| json!({"code":null,"error":e.to_string()}));
            context.check()?;
            if truthy(&result) && result["code"] != 0 {
                let said = [&result["stdout"], &result["stderr"]]
                    .into_iter()
                    .filter(|v| truthy(v))
                    .map(string)
                    .collect::<Vec<_>>()
                    .join("\n");
                let said = js_value::trim(&said).split('\n').collect::<Vec<_>>();
                let said = said[said.len().saturating_sub(40)..].join("\n");
                let status = if truthy(&result["timedOut"]) {
                    " (out of time)".into()
                } else if result.get("code") != Some(&Value::Null) {
                    format!(
                        " (exit code {})",
                        result.get("code").map(string).unwrap_or("undefined".into())
                    )
                } else {
                    format!(": {}", text(&result["error"]))
                };
                let command = action
                    .get("command")
                    .map(string)
                    .unwrap_or("undefined".into());
                let mut why = format!("The check `{command}` of the rule “{name}” failed{status}.");
                if !said.is_empty() {
                    why.push('\n');
                    why.push_str(&super::outcome::cut(&json!(said)))
                }
                if event == "PreToolUse" {
                    out.decision = Some("deny".into());
                    out.reason = why
                } else if matches!(event, "Stop" | "SubagentStop" | "TaskCompleted") {
                    out.block = true;
                    out.block_reason = format!("{why}\nFix it, and finish only when it passes.")
                } else if event == "PostToolBatch" && truthy(&action["halt"]) {
                    out.stop = true;
                    out.stop_reason = why
                } else {
                    out.context.push(why)
                }
            }
        }
        "command" | "http" => {
            let mut handler = spread(action);
            handler.insert(
                "timeout".into(),
                action
                    .get("timeout")
                    .filter(|v| truthy(v))
                    .cloned()
                    .unwrap_or(json!(
                        if matches!(event, "UserPromptSubmit" | "PostModelSwitch") {
                            30
                        } else {
                            600
                        }
                    )),
            );
            let handler = Value::Object(handler);
            let input = input_of(event, facts, context.hook);
            if truthy(&action["async"]) {
                host.start_owned(handler, input)?
            } else {
                let result = host
                    .run(
                        handler.clone(),
                        input,
                        context.hook.effort.filter(|v| truthy(v)).cloned(),
                    )
                    .await
                    .unwrap_or_else(|e| json!({"code":null,"error":e.to_string()}));
                context.check()?;
                out = read_answer(event, &result, &handler);
            }
        }
        "prompt" => {
            if !host.can_ask() {
                out.failed.push(json!("no model to ask"))
            } else {
                let system = format!(
                    "{JUDGE}{}",
                    language(context.lang)
                        .map(|lang| format!(" Write the reason in {lang}."))
                        .unwrap_or_default()
                );
                let messages = vec![
                    json!({"role":"system","content":system}),
                    json!({"role":"user","content":prompt(action,&input_of(event,facts,context.hook))}),
                ];
                let text = host.ask(messages, action).await.unwrap_or(json!(""));
                context.check()?;
                out = read_verdict(event, &text, action);
            }
        }
        _ => {}
    }
    context.check()?;
    Ok(out)
}
