//! Shared state changes for the native block editor, characterized from RulesSettings.
use super::{Matcher, problems};
use crate::js_value::truthy;
use anyhow::{Context, Result, ensure};
use serde_json::{Value, json};
use std::sync::LazyLock;
static SPEC: LazyLock<Value> = LazyLock::new(|| {
    serde_json::from_str(include_str!("../../../assets/rules-editor.json"))
        .expect("recorded Rules editor spec")
});
pub fn editor_spec() -> &'static Value {
    &SPEC
}
pub fn display(value: &Value) -> String {
    crate::js_value::string(value)
}
pub fn trim(text: &str) -> &str {
    crate::js_value::trim(text)
}
pub fn serialize(value: &Value) -> String {
    crate::js_value::json_stringify(value)
}
pub fn scoped(value: &Value, scope: &str) -> Value {
    let mut map = super::facts::spread(value);
    map.insert("scope".into(), json!(scope));
    Value::Object(map)
}
pub fn brought(rule: &mut Value, kind: &str) -> Result<()> {
    ensure!(rule.is_object(), "Rule must be an object");
    let mut from = super::facts::spread(&rule["from"]);
    if !from.get("kind").is_some_and(truthy) {
        from.insert("kind".into(), json!(kind));
    }
    rule["from"] = Value::Object(from);
    Ok(())
}
pub fn glyph(name: &str) -> Option<&'static str> {
    SPEC["glyphs"][name].as_str()
}
pub fn fields(rule: &Value) -> Vec<&'static str> {
    let event = rule["event"].as_str().unwrap_or_default();
    let key = if tool_event(event) { "tool" } else { event };
    SPEC["fields"][key]
        .as_array()
        .map(|v| v.iter().filter_map(Value::as_str).collect())
        .unwrap_or_default()
}
fn tool_event(event: &str) -> bool {
    SPEC["toolEvents"]
        .as_array()
        .expect("Source tool events")
        .iter()
        .any(|v| v == event)
}
pub fn kind(rule: &Value, matcher: &mut Matcher<'_>) -> Result<&'static str> {
    if !problems(rule, matcher)?.is_empty() {
        return Ok("wrong");
    }
    if rule["on"] == false {
        return Ok("off");
    }
    let top = SPEC["kindOrder"]
        .as_array()
        .expect("Source kind order")
        .iter()
        .find(|kind| {
            rule["then"]
                .as_array()
                .is_some_and(|actions| actions.iter().any(|action| action["type"] == **kind))
        });
    Ok(top
        .and_then(|top| SPEC["kinds"][top.as_str().unwrap()].as_str())
        .unwrap_or("log"))
}
pub fn new_rule() -> Value {
    json!({"id":format!("r{}",uuid::Uuid::new_v4().simple()),"on":true,"name":"","event":"PreToolUse","matcher":"Bash|PowerShell","if":[],"then":[{"type":"ask"}]})
}
fn array<'a>(rule: &'a mut Value, key: &str) -> Result<&'a mut Vec<Value>> {
    ensure!(rule.is_object(), "Rule must be an object");
    if !truthy(&rule[key]) {
        rule[key] = json!([])
    }
    rule[key]
        .as_array_mut()
        .context("Rule block list must be an array")
}
pub fn choose_when(rule: &mut Value, key: &str) -> Result<()> {
    let when = SPEC["when"]
        .as_array()
        .expect("Source moments")
        .iter()
        .find(|item| item["key"] == key)
        .context("Unknown rule moment")?;
    ensure!(rule.is_object(), "Rule must be an object");
    let was = tool_event(rule["event"].as_str().unwrap_or_default());
    rule["event"] = when["event"].clone();
    let event = when["event"].as_str().expect("Source event");
    if tool_event(event) {
        if !was {
            rule["matcher"] = json!("Bash|PowerShell")
        }
    } else if truthy(&when["matcher"]) {
        rule["matcher"] = when["matcher"].clone()
    } else {
        rule.as_object_mut().unwrap().shift_remove("matcher");
    }
    let can = &super::schema()["can"][event];
    array(rule, "then")?.retain(|action| {
        can.as_array()
            .is_some_and(|can| can.contains(&action["type"]))
            || SPEC["handlers"]
                .as_array()
                .unwrap()
                .contains(&action["type"])
    });
    let fields = fields(rule);
    array(rule, "if")?.retain(|condition| {
        condition["field"]
            .as_str()
            .is_some_and(|field| fields.contains(&field))
    });
    Ok(())
}
pub fn choose_step(rule: &mut Value, key: &str) -> Result<()> {
    ensure!(rule.is_object(), "Rule must be an object");
    let steps = SPEC["steps"].as_array().expect("Source steps");
    if let Some(step) = steps.iter().find(|step| step["key"] == key) {
        if truthy(&step["matcher"]) {
            rule["matcher"] = step["matcher"].clone()
        } else {
            rule.as_object_mut().unwrap().shift_remove("matcher");
        }
    } else {
        ensure!(key == "custom", "Unknown rule step");
        if !truthy(&rule["matcher"]) || steps.iter().any(|step| step["matcher"] == rule["matcher"])
        {
            rule["matcher"] = json!("mcp__browser__.*")
        }
    }
    Ok(())
}
pub fn choose_field(rule: &mut Value, index: usize, field: &str) -> Result<()> {
    ensure!(
        fields(rule).contains(&field),
        "Field does not apply to this rule moment"
    );
    let condition = array(rule, "if")?
        .get_mut(index)
        .context("Rule condition no longer exists")?;
    ensure!(condition.is_object(), "Rule condition must be an object");
    *condition = if field == "risky" {
        json!({"field":field,"op":"isOn","value":"true"})
    } else {
        json!({"field":field,"op":if condition["op"]=="isOn"{json!("contains")}else{condition["op"].clone()},"value":if condition["field"]=="risky"{json!("")}else{condition["value"].clone()}})
    };
    Ok(())
}
pub fn choose_operator(rule: &mut Value, index: usize, op: &str) -> Result<()> {
    let condition = array(rule, "if")?
        .get_mut(index)
        .context("Rule condition no longer exists")?;
    ensure!(
        SPEC["ops"].as_array().unwrap().iter().any(|v| v == op)
            || (op == "inFolder" && condition["field"] == "path"),
        "Unknown condition operator"
    );
    ensure!(condition.is_object(), "Rule condition must be an object");
    condition["op"] = json!(op);
    Ok(())
}
pub fn choose_shell(rule: &mut Value, index: usize, shell: &str) -> Result<()> {
    ensure!(matches!(shell, "powershell" | "bash"), "Unknown rule shell");
    let action = array(rule, "then")?
        .get_mut(index)
        .context("Rule action no longer exists")?;
    ensure!(action.is_object(), "Rule action must be an object");
    action["shell"] = json!(shell);
    Ok(())
}
pub fn add_block(rule: &mut Value, part: &str, key: &str, platform: &str) -> Result<()> {
    let block = if part == "if" {
        ensure!(
            fields(rule).contains(&key),
            "Field does not apply to this rule moment"
        );
        if key == "risky" {
            json!({"field":key,"op":"isOn","value":"true"})
        } else {
            json!({"field":key,"op":if key=="path"{"inFolder"}else{"contains"},"value":""})
        }
    } else {
        ensure!(part == "then", "Unknown rule block list");
        let event = rule["event"].as_str().unwrap_or_default();
        ensure!(
            super::schema()["can"][event]
                .as_array()
                .is_some_and(|actions| actions.iter().any(|a| a == key))
                || SPEC["handlers"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .any(|a| a == key),
            "Action does not apply to this rule moment"
        );
        let mut action = json!({"type":key});
        match key {
            "check" | "command" => {
                action["command"] = json!("");
                action["shell"] = json!(if platform == "win32" {
                    "powershell"
                } else {
                    "bash"
                })
            }
            "http" => action["url"] = json!("https://"),
            "prompt" => action["prompt"] = json!(""),
            _ => {}
        };
        action
    };
    let blocks = array(rule, part)?;
    ensure!(blocks.len() < 64, "Rule has 64 blocks in this list");
    blocks.push(block);
    Ok(())
}
pub fn remove_block(rule: &mut Value, part: &str, index: usize) -> Result<()> {
    ensure!(matches!(part, "if" | "then"), "Unknown rule block list");
    let blocks = array(rule, part)?;
    ensure!(index < blocks.len(), "Rule block no longer exists");
    blocks.remove(index);
    Ok(())
}
pub fn move_block(rule: &mut Value, part: &str, from: usize, to: usize) -> Result<()> {
    ensure!(matches!(part, "if" | "then"), "Unknown rule block list");
    let blocks = array(rule, part)?;
    ensure!(
        from < blocks.len() && to < blocks.len(),
        "Rule block no longer exists"
    );
    let block = blocks.remove(from);
    blocks.insert(to, block);
    Ok(())
}
pub fn update_text(rule: &mut Value, part: &str, index: usize, value: &str) -> Result<()> {
    ensure!(rule.is_object(), "Rule must be an object");
    match part {
        "name" | "ccIf" | "matcher" => rule[part] = json!(value),
        "value" => {
            let condition = array(rule, "if")?
                .get_mut(index)
                .context("Rule condition no longer exists")?;
            ensure!(condition.is_object(), "Rule condition must be an object");
            condition["value"] = json!(value)
        }
        "reason" | "text" | "command" | "url" | "prompt" | "mcpTool" => {
            let action = array(rule, "then")?
                .get_mut(index)
                .context("Rule action no longer exists")?;
            ensure!(action.is_object(), "Rule action must be an object");
            action[part] = json!(value)
        }
        _ => anyhow::bail!("Unknown rule text field"),
    }
    Ok(())
}
