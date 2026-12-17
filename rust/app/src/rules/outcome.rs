use crate::js_value::{self, string, truthy};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

const TEXT_MOST: usize = 10_000;

#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
#[serde(default, rename_all = "camelCase")]
pub struct Outcome {
    pub decision: Option<String>,
    pub reason: String,
    pub block: bool,
    pub block_reason: String,
    pub context: Vec<String>,
    pub shown: Vec<String>,
    pub stop: bool,
    pub stop_reason: String,
    pub input: Value,
    pub output: Value,
    pub instructions: String,
    pub failed: Vec<Value>,
}
fn coalesce(value: &Value) -> String {
    if value.is_null() {
        String::new()
    } else {
        string(value)
    }
}
pub(super) fn cut(value: &Value) -> String {
    let text = coalesce(value);
    if text.encode_utf16().count() <= TEXT_MOST {
        return text;
    }
    let units: Vec<_> = text.encode_utf16().take(TEXT_MOST).collect();
    format!(
        "{}\n[… cut at {TEXT_MOST} characters]",
        String::from_utf16_lossy(&units)
    )
}
fn first<'a>(values: &[&'a Value]) -> &'a Value {
    values
        .iter()
        .copied()
        .find(|v| truthy(v))
        .unwrap_or(&Value::Null)
}
fn blocking(event: &str, out: &mut Outcome, reason: &Value) {
    let why = js_value::trim(&cut(reason)).to_owned();
    match event {
        "PreToolUse" => {
            out.decision = Some("deny".into());
            out.reason = why;
        }
        "PostToolUse" | "PostToolUseFailure" => {
            if !why.is_empty() {
                out.context.push(why);
            }
        }
        "PostToolBatch" => {
            out.stop = true;
            out.stop_reason = why;
        }
        "UserPromptSubmit" | "Stop" | "SubagentStop" | "TaskCreated" | "TaskCompleted"
        | "PreCompact" => {
            out.block = true;
            out.block_reason = why;
        }
        _ => {}
    }
}
fn failure(event: &str, handler: &Value, why: Value) -> Outcome {
    let mut out = Outcome::default();
    if handler["onFailure"] == "block" {
        blocking(event, &mut out, &why);
        if event == "PermissionRequest" {
            out.decision = Some("deny".into());
        }
    } else {
        out.failed.push(why);
    }
    out
}
pub fn read_answer(event: &str, result: &Value, handler: &Value) -> Outcome {
    if !truthy(result)
        || truthy(&result["error"])
            && result.get("code") == Some(&Value::Null)
            && !truthy(&result["timedOut"])
    {
        return failure(
            event,
            handler,
            first(&[&result["error"], &json!("it did not run")]).clone(),
        );
    }
    if truthy(&result["timedOut"]) {
        return failure(event, handler, json!("it ran out of time"));
    }
    let text = coalesce(first(&[&result["stdout"], &json!("")]));
    let text = js_value::trim(&text);
    let parsed = if text.starts_with('{') && text.ends_with('}') {
        match serde_json::from_str::<Value>(text) {
            Ok(v) if v.is_object() => Some(Ok(v)),
            Ok(_) => None,
            Err(_) => Some(Err(())),
        }
    } else {
        None
    };
    let mut out = Outcome::default();
    if result["code"].as_f64() == Some(2.) {
        blocking(
            event,
            &mut out,
            first(&[&result["stderr"], &result["stdout"], &json!("blocked")]),
        );
        if let Some(Ok(parsed)) = &parsed {
            if parsed["continue"] == false && matches!(event, "Stop" | "SubagentStop") {
                out.block = false;
                out.stop = true;
                out.stop_reason = cut(first(&[&parsed["stopReason"], &json!("")]));
            }
            if truthy(&parsed["systemMessage"]) {
                out.shown.push(cut(&parsed["systemMessage"]));
            }
        }
        return out;
    }
    if result["code"].as_f64() != Some(0.) {
        let code = result.get("code").map_or("undefined".into(), string);
        let stderr = if truthy(&result["stderr"]) {
            format!(
                ": {}",
                String::from_utf16_lossy(
                    &js_value::trim(&string(&result["stderr"]))
                        .encode_utf16()
                        .take(400)
                        .collect::<Vec<_>>()
                )
            )
        } else {
            String::new()
        };
        return failure(
            event,
            handler,
            json!(format!("it ended with code {code}{stderr}")),
        );
    }
    let parsed = match parsed {
        Some(Ok(v)) => v,
        Some(Err(())) => {
            return failure(
                event,
                handler,
                json!("its answer looked like JSON but could not be read"),
            );
        }
        None => {
            if !text.is_empty()
                && matches!(
                    event,
                    "UserPromptSubmit" | "SessionStart" | "PostModelSwitch"
                )
            {
                out.context.push(cut(&json!(text)));
            }
            if !text.is_empty() && event == "PreCompact" {
                out.instructions = cut(&json!(text));
            }
            return out;
        }
    };
    let own = &parsed["hookSpecificOutput"];
    if parsed["continue"] == false {
        out.stop = true;
        out.stop_reason = cut(first(&[&parsed["stopReason"], &json!("")]));
    }
    if truthy(&parsed["systemMessage"]) {
        out.shown.push(cut(&parsed["systemMessage"]));
    }
    if truthy(&own["additionalContext"]) {
        out.context.push(cut(&own["additionalContext"]));
    }
    match event {
        "PreToolUse" => {
            let legacy = match parsed["decision"].as_str() {
                Some("approve") => json!("allow"),
                Some("block") => json!("deny"),
                _ => Value::Null,
            };
            let decision = first(&[&own["permissionDecision"], &legacy]);
            if matches!(decision.as_str(), Some("allow" | "deny" | "ask")) {
                out.decision = decision.as_str().map(str::to_owned);
                out.reason = cut(first(&[
                    &own["permissionDecisionReason"],
                    &parsed["reason"],
                    &json!(""),
                ]));
            }
            if truthy(&own["updatedInput"])
                && (own["updatedInput"].is_object() || own["updatedInput"].is_array())
                && decision != "deny"
            {
                out.input = own["updatedInput"].clone();
            }
        }
        "PermissionRequest" => {
            let d = &own["decision"];
            if d["behavior"] == "allow" {
                out.decision = Some("allow".into());
                if truthy(&d["updatedInput"])
                    && (d["updatedInput"].is_object() || d["updatedInput"].is_array())
                {
                    out.input = d["updatedInput"].clone();
                }
            }
            if d["behavior"] == "deny" {
                out.decision = Some("deny".into());
                out.reason = cut(first(&[&d["message"], &json!("")]));
                if truthy(&d["interrupt"]) {
                    out.stop = true;
                }
            }
        }
        "PostToolUse" => {
            if parsed["decision"] == "block" {
                out.context
                    .push(cut(first(&[&parsed["reason"], &json!("")])));
            }
            if let Some(output) = own.get("updatedToolOutput") {
                out.output = output.clone();
            }
        }
        _ => {
            if parsed["decision"] == "block" {
                blocking(event, &mut out, first(&[&parsed["reason"], &json!("")]))
            }
        }
    }
    if event == "UserPromptSubmit"
        && !truthy(&own["additionalContext"])
        && truthy(&parsed["additionalContext"])
    {
        out.context.push(cut(&parsed["additionalContext"]));
    }
    out
}

pub fn read_verdict(event: &str, text: &Value, handler: &Value) -> Outcome {
    let text = coalesce(first(&[text, &json!("")]));
    let parsed = text
        .find('{')
        .zip(text.rfind('}'))
        .filter(|(a, b)| a <= b)
        .and_then(|(a, b)| serde_json::from_str::<Value>(&text[a..=b]).ok());
    let mut out = Outcome::default();
    let Some(v) = parsed.filter(|v| v["ok"].is_boolean()) else {
        out.failed
            .push(json!("the model gave no answer that can be read"));
        return out;
    };
    if v["ok"] == true {
        return out;
    }
    let why = cut(first(&[&v["reason"], &json!("the rule says no")]));
    match event {
        "Stop" | "SubagentStop" => {
            if !truthy(&v["impossible"]) {
                out.block = true;
                out.block_reason = why;
            }
        }
        "PreToolUse" => {
            out.decision = Some("deny".into());
            out.reason = why.clone();
            if !truthy(&handler["continueOnBlock"]) {
                out.stop = true;
                out.stop_reason = why;
            }
        }
        "PostToolUse" => {
            if truthy(&handler["continueOnBlock"]) {
                out.context.push(why);
            } else {
                out.stop = true;
                out.stop_reason = why;
            }
        }
        "PostToolUseFailure" | "TaskCreated" | "TaskCompleted" => {
            out.block = true;
            out.block_reason = why;
        }
        "PostToolBatch" | "UserPromptSubmit" => {
            out.stop = true;
            out.stop_reason = why.clone();
            if event == "UserPromptSubmit" {
                out.block = true;
                out.block_reason = why;
            }
        }
        _ => {}
    }
    out
}
pub fn merge(results: &[Outcome]) -> Outcome {
    let mut out = Outcome::default();
    let rank = |decision: Option<&str>| match decision {
        Some("deny") => 3,
        Some("ask") => 2,
        Some("allow") => 1,
        _ => 0,
    };
    for r in results {
        if rank(r.decision.as_deref()) > rank(out.decision.as_deref()) {
            out.decision = r.decision.clone();
            out.reason = r.reason.clone();
        }
        if r.block && !out.block {
            out.block = true;
            out.block_reason = r.block_reason.clone();
        }
        if r.stop && !out.stop {
            out.stop = true;
            out.stop_reason = r.stop_reason.clone();
        }
        if truthy(&r.input) && !truthy(&out.input) {
            out.input = r.input.clone();
        }
        if !r.output.is_null() && out.output.is_null() {
            out.output = r.output.clone();
        }
        if !r.instructions.is_empty() {
            if !out.instructions.is_empty() {
                out.instructions.push_str("\n\n");
            }
            out.instructions.push_str(&r.instructions);
        }
        out.context
            .extend(r.context.iter().filter(|v| !v.is_empty()).cloned());
        out.shown
            .extend(r.shown.iter().filter(|v| !v.is_empty()).cloned());
        out.failed.extend(r.failed.iter().cloned());
    }
    if out.decision.as_deref() == Some("deny") {
        out.input = Value::Null;
    }
    out
}
