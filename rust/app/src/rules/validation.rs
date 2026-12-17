use super::{Matcher, schema};
use crate::js_value::{self, string, truthy};
use anyhow::{Result, bail};
use serde_json::{Map, Value, json};
use std::sync::LazyLock;

fn or_empty(v: &Value) -> String {
    if truthy(v) { string(v) } else { String::new() }
}
fn coalesce(v: &Value) -> String {
    if v.is_null() {
        String::new()
    } else {
        string(v)
    }
}
fn prefix(text: &str, n: usize) -> String {
    String::from_utf16_lossy(&text.encode_utf16().take(n).collect::<Vec<_>>())
}
fn spaces(text: &str) -> String {
    let mut out = String::new();
    let mut was = false;
    for c in text.chars() {
        let space = c.is_whitespace() && c != '\u{85}' || c == '\u{feff}';
        if !space {
            out.push(c)
        } else if !was {
            out.push(' ')
        }
        was = space;
    }
    out.trim_matches(' ').to_owned()
}
fn uid() -> Value {
    json!(format!("r{}", uuid::Uuid::new_v4().simple()))
}
fn object(value: &Value) -> Map<String, Value> {
    match value {
        Value::Object(map) => map.clone(),
        Value::Array(values) => values
            .iter()
            .enumerate()
            .map(|(i, v)| (i.to_string(), v.clone()))
            .collect(),
        Value::String(text) => text
            .chars()
            .enumerate()
            .map(|(i, c)| (i.to_string(), json!(c.to_string())))
            .collect(),
        _ => Map::new(),
    }
}
fn fresh(value: &Value) -> Value {
    let mut out = object(value);
    out.insert("id".into(), uid());
    Value::Object(out)
}
fn default_value(value: &Value) -> Value {
    if truthy(value) {
        value.clone()
    } else {
        json!("")
    }
}
fn named(value: &Value) -> String {
    if truthy(value) {
        string(value)
    } else {
        "(none)".into()
    }
}

pub fn import_claude(hooks: &Value, from: &Value) -> Vec<Value> {
    static SCRIPT: LazyLock<regex::Regex> = LazyLock::new(|| {
        regex::Regex::new(r"(?i-u:([\w.-]+\.(?:sh|ps1|py|js|mjs|cjs|ts|rb|bat|cmd))\b)").unwrap()
    });
    let mut out = vec![];
    for (event, groups) in object(hooks) {
        let Some(groups) = groups.as_array() else {
            continue;
        };
        for group in groups {
            let Some(handlers) = group["hooks"].as_array() else {
                continue;
            };
            for handler in handlers {
                if !truthy(handler) || !matches!(handler, Value::Object(_) | Value::Array(_)) {
                    continue;
                }
                let command = or_empty(&handler["command"]);
                let what = match handler["type"].as_str() {
                    Some("command") => SCRIPT
                        .captures(&command)
                        .map(|c| c[1].to_owned())
                        .unwrap_or_else(|| prefix(&spaces(&command), 32)),
                    Some("http") => {
                        let url = or_empty(&handler["url"]);
                        let url = url
                            .strip_prefix("https://")
                            .or_else(|| url.strip_prefix("http://"))
                            .unwrap_or(&url);
                        url.split('/').next().unwrap_or_default().to_owned()
                    }
                    Some("mcp_tool") => [&handler["server"], &handler["tool"]]
                        .into_iter()
                        .filter(|v| truthy(v))
                        .map(string)
                        .collect::<Vec<_>>()
                        .join(" · "),
                    _ => {
                        let text = prefix(
                            &spaces(&or_empty(&handler["prompt"]).replace("$ARGUMENTS", "")),
                            32,
                        );
                        if text.is_empty() { String::new() } else { text }
                    }
                };
                let mut rest = object(handler);
                // Source object rest preserves the order of surviving fields.
                rest.retain(|key, _| !matches!(key.as_str(), "if" | "statusMessage" | "once"));
                let name = if !what.is_empty() {
                    json!(what)
                } else if !matches!(
                    handler["type"].as_str(),
                    Some("command" | "http" | "mcp_tool")
                ) && truthy(&handler["type"])
                {
                    handler["type"].clone()
                } else {
                    json!(event)
                };
                let mut rule = json!({"id":uid(),"on":true,"event":event,"name":name});
                if truthy(&group["matcher"]) {
                    rule["matcher"] = json!(string(&group["matcher"]));
                }
                if truthy(&handler["if"]) {
                    rule["ccIf"] = json!(string(&handler["if"]));
                }
                rule["if"] = json!([]);
                rule["then"] = json!([rest]);
                rule["from"] = json!({"kind":"claude-code"});
                for key in ["file", "scope"] {
                    if truthy(&from[key]) {
                        rule["from"][key] = from[key].clone();
                    }
                }
                out.push(rule);
            }
        }
    }
    out
}

pub fn read_pasted(text: &Value) -> Option<Value> {
    let data: Value = serde_json::from_str(js_value::trim(&or_empty(text))).ok()?;
    if !truthy(&data) || !matches!(data, Value::Object(_) | Value::Array(_)) {
        return None;
    }
    if let Some(rules) = data["rules"].as_array() {
        return Some(json!({"kind":"rules","rules":rules.iter().map(fresh).collect::<Vec<_>>()}));
    }
    if let Some(rules) = data.as_array() {
        return rules
            .iter()
            .all(|r| truthy(&r["event"]))
            .then(|| json!({"kind":"rules","rules":rules.iter().map(fresh).collect::<Vec<_>>()}));
    }
    let hooks = if matches!(&data["hooks"], Value::Object(_) | Value::Array(_)) {
        &data["hooks"]
    } else {
        &data
    };
    if object(hooks).keys().any(|key| {
        schema::event(key).is_some()
            || schema::schema()["foreign"]
                .as_array()
                .unwrap()
                .iter()
                .any(|v| v == key)
    }) {
        return Some(
            json!({"kind":"claude-code","rules":import_claude(hooks,&json!({"scope":"pasted"}))}),
        );
    }
    truthy(&data["event"]).then(|| json!({"kind":"rules","rules":[fresh(&data)]}))
}

pub fn issues(rule: &Value, matcher: &mut Matcher<'_>) -> Result<Vec<Value>> {
    let mut out = vec![];
    if !truthy(rule) || !matches!(rule, Value::Object(_) | Value::Array(_)) {
        return Ok(vec![json!({"code":"notRule","text":"It is not a rule"})]);
    }
    let event = rule.get("event").map_or("undefined".into(), string);
    let event_known = schema::event(&event).is_some();
    if rule["event"].as_str().is_some_and(|name| {
        schema::schema()["foreign"]
            .as_array()
            .unwrap()
            .iter()
            .any(|v| v == name)
    }) {
        out.push(json!({"code":"foreignEvent","text":format!("The moment {event} does not happen in Scoria"),"event":rule["event"]}));
    } else if !event_known {
        out.push(json!({"code":"unknownEvent","text":format!("The moment {} is unknown",named(&rule["event"])),"event":default_value(&rule["event"])}));
    }
    let then = rule["then"]
        .as_array()
        .map(Vec::as_slice)
        .unwrap_or_default();
    if then.is_empty() {
        out.push(json!({"code":"noAction","text":"It does nothing: it has no action"}));
    }
    for action in then {
        let kind = &action["type"];
        let kind_name = named(kind);
        let handler = matches!(kind.as_str(), Some("command" | "http" | "prompt"));
        let native = matches!(
            kind.as_str(),
            Some(
                "allow"
                    | "deny"
                    | "ask"
                    | "context"
                    | "check"
                    | "keepGoing"
                    | "notify"
                    | "log"
                    | "stop"
            )
        );
        if kind == "mcp_tool" {
            out.push(json!({"code":"mcp","text":"It calls a tool of an MCP server, and Scoria has no MCP servers"}));
        } else if kind == "agent" {
            out.push(json!({"code":"agent","text":"It starts a helper with tools to judge, which Scoria does not do in a rule"}));
        } else if !handler && !native {
            out.push(json!({"code":"unknownAction","text":format!("The action {kind_name} is unknown"),"type":default_value(kind)}));
        } else if native
            && event_known
            && !schema::schema()["can"][&event]
                .as_array()
                .is_some_and(|items| items.iter().any(|v| v == kind))
        {
            out.push(json!({"code":"cannot","text":format!("At {event} a rule cannot {kind_name}"),"event":rule["event"],"type":kind}));
        }
        if kind == "command" && !truthy(&action["command"]) {
            out.push(json!({"code":"emptyCommand","text":"Its command is empty"}));
        }
        if kind == "http" {
            let url = or_empty(&action["url"]).to_ascii_lowercase();
            if !url.starts_with("http://") && !url.starts_with("https://") {
                out.push(json!({"code":"badUrl","text":"Its address is not one of the web"}));
            }
        }
        if kind == "prompt" && js_value::trim(&or_empty(&action["prompt"])).is_empty() {
            out.push(json!({"code":"emptyPrompt","text":"Its question to the model is empty"}));
        }
        if kind == "check" && js_value::trim(&or_empty(&action["command"])).is_empty() {
            out.push(json!({"code":"emptyCheck","text":"Its check has no command"}));
        }
    }
    let conditions = if !truthy(&rule["if"]) {
        vec![]
    } else {
        match &rule["if"] {
            Value::Array(v) => v.clone(),
            Value::String(s) => s.chars().map(|c| json!(c.to_string())).collect(),
            _ => bail!("Rule conditions must be iterable"),
        }
    };
    for condition in conditions {
        let op = &condition["op"];
        let op_key = condition.get("op").map_or("undefined".into(), string);
        if !schema::operator(&op_key) {
            out.push(json!({"code":"unknownOp","text":format!("The comparison {} is unknown",named(op)),"op":default_value(op)}));
        } else if op == "regex" {
            let pattern = condition.get("value").map_or(String::new(), string);
            if !matcher.valid_regex(&pattern)? {
                out.push(json!({"code":"badRegex","text":format!("The pattern {pattern} is not a JavaScript regular expression"),"value":condition["value"]}));
            }
        }
    }
    if truthy(&rule["matcher"]) {
        let pattern = string(&rule["matcher"]);
        if !pattern
            .bytes()
            .all(|c| c.is_ascii_alphanumeric() || b"_- ,|*".contains(&c))
            && !matcher.valid_regex(&pattern)?
        {
            out.push(json!({"code":"badMatcher","text":format!("Its matcher {pattern} cannot be read"),"value":pattern}));
        }
    }
    Ok(out)
}
pub fn problems(rule: &Value, matcher: &mut Matcher<'_>) -> Result<Vec<String>> {
    Ok(issues(rule, matcher)?
        .iter()
        .map(|v| v["text"].as_str().unwrap_or_default().to_owned())
        .collect())
}
pub fn parse_rule(text: &Value) -> Option<Value> {
    let text = or_empty(text);
    let (a, b) = text
        .find('{')
        .zip(text.rfind('}'))
        .filter(|(a, b)| a <= b)?;
    serde_json::from_str::<Value>(&text[a..=b])
        .ok()
        .filter(Value::is_object)
}
fn tidy_condition(c: &Value) -> Value {
    let mut op = or_empty(&c["op"]);
    let mut value = coalesce(&c["value"]);
    if matches!(op.as_str(), "regex" | "matches") {
        let bare = if let Some(rest) = value.strip_prefix("(?") {
            rest.find(')')
                .filter(|end| *end > 0 && rest[..*end].bytes().all(|b| b.is_ascii_alphabetic()))
                .map(|end| rest[end + 1..].to_owned())
                .unwrap_or_else(|| value.clone())
        } else {
            value.clone()
        };
        if op == "matches" && bare.chars().any(|c| r"\^$()|[]{}+".contains(c)) {
            op = "regex".into();
        }
        if op == "regex" {
            value = bare;
        }
    }
    json!({"field":or_empty(&c["field"]),"op":op,"value":value})
}
pub fn shaped(raw: &Value, matcher: &mut Matcher<'_>) -> Result<Value> {
    if !truthy(raw) {
        return Ok(json!({"error":"The answer was not one JSON object"}));
    }
    let name = prefix(&or_empty(&raw["name"]), 60);
    let conditions = raw["if"]
        .as_array()
        .map(|v| {
            v.iter()
                .filter(|v| truthy(v) && matches!(v, Value::Object(_) | Value::Array(_)))
                .map(tidy_condition)
                .collect::<Vec<_>>()
        })
        .unwrap_or_default();
    let actions = raw["then"]
        .as_array()
        .map(|v| {
            v.iter()
                .filter(|v| truthy(v) && matches!(v, Value::Object(_) | Value::Array(_)))
                .cloned()
                .collect::<Vec<_>>()
        })
        .unwrap_or_default();
    let mut rule =
        json!({"id":uid(),"on":true,"name":if name.is_empty(){"New rule".into()}else{name}});
    if let Some(event) = raw.get("event") {
        rule["event"] = event.clone();
    }
    if truthy(&raw["matcher"]) {
        rule["matcher"] = json!(string(&raw["matcher"]));
    }
    rule["if"] = json!(conditions);
    rule["then"] = json!(actions);
    let wrong = problems(&rule, matcher)?;
    Ok(if wrong.is_empty() {
        json!({"rule":rule})
    } else {
        json!({"rule":rule,"error":wrong.join("; ")})
    })
}
