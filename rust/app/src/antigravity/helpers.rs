//! Original official-CLI ACP model, prompt and metadata shaping.
use chrono::{DateTime, Local, NaiveDate, NaiveDateTime, TimeZone, Utc};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::{collections::BTreeMap, path::Path};

const NO_VISION: &str = "[A picture was here, but the selected model can't see pictures]";
pub const LEVELS: [&str; 6] = ["none", "low", "medium", "high", "xhigh", "max"];
fn whitespace(c: char) -> bool {
    matches!(c,'\u{0009}'..='\u{000d}'|'\u{0020}'|'\u{00a0}'|'\u{1680}'|'\u{2000}'..='\u{200a}'|'\u{2028}'|'\u{2029}'|'\u{202f}'|'\u{205f}'|'\u{3000}'|'\u{feff}')
}
pub(super) fn trim(text: &str) -> &str {
    text.trim_matches(whitespace)
}
pub fn thinking(effort: &str) -> Option<&'static str> {
    match effort {
        "none" | "minimal" | "low" => Some("Low"),
        "medium" => Some("Medium"),
        "high" => Some("High"),
        "xhigh" => Some("Extra"),
        "max" => Some("Max"),
        _ => None,
    }
}
pub fn mode(mode: &str) -> Option<&'static str> {
    match mode {
        "ask" => Some("default"),
        "auto" => Some("auto"),
        "full" => Some("accept-edits"),
        _ => None,
    }
}
fn truthy(value: &Value) -> bool {
    match value {
        Value::Null => false,
        Value::Bool(value) => *value,
        Value::Number(value) => value.as_f64().is_some_and(|n| n != 0.),
        Value::String(value) => !value.is_empty(),
        _ => true,
    }
}
fn string(value: &Value) -> String {
    match value {
        Value::String(value) => value.clone(),
        Value::Null => "null".into(),
        Value::Bool(value) => value.to_string(),
        Value::Number(value) => value.to_string(),
        Value::Array(values) => values
            .iter()
            .map(|value| {
                if value.is_null() {
                    String::new()
                } else {
                    string(value)
                }
            })
            .collect::<Vec<_>>()
            .join(","),
        Value::Object(_) => "[object Object]".into(),
    }
}
pub(super) fn or_empty(value: &Value) -> String {
    if truthy(value) {
        string(value)
    } else {
        String::new()
    }
}
pub(super) fn cut(text: &str, most: usize) -> String {
    String::from_utf16_lossy(&text.encode_utf16().take(most).collect::<Vec<_>>())
}
fn normalized_number(number: f64) -> Value {
    if number.fract() == 0. && number >= i64::MIN as f64 && number < i64::MAX as f64 {
        json!(number as i64)
    } else {
        json!(number)
    }
}

pub fn describe(id: &str, name: &Value, context: f64) -> Value {
    json!({"id":format!("antigravity:{id}"),"provider":"antigravity","api":id,"name":if truthy(name){name.clone()}else{json!(id)},"group":"Google","context":normalized_number(if context.is_finite()&&context>0.{context}else{256000.}),"output":0,"vision":true,"tools":true,"efforts":LEVELS,"defaultEffort":"high","thinking":"levels"})
}
pub fn offered_models(reply: &Value, context: f64) -> Vec<Value> {
    let models = reply["models"]
        .get("availableModels")
        .filter(|m| truthy(m))
        .or_else(|| reply.get("availableModels"));
    let described = models
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(|model| {
            let id = model
                .get("modelId")
                .filter(|id| truthy(id))
                .or_else(|| model.get("id").filter(|id| truthy(id)))?;
            Some(describe(&string(id), &model["name"], context))
        })
        .collect::<Vec<_>>();
    if !described.is_empty() {
        return described;
    }
    reply["configOptions"]
        .as_array()
        .into_iter()
        .flatten()
        .find(|option| {
            format!("{} {}", or_empty(&option["id"]), or_empty(&option["name"]))
                .to_ascii_lowercase()
                .contains("model")
        })
        .and_then(|option| option["options"].as_array())
        .into_iter()
        .flatten()
        .filter(|option| truthy(&option["value"]))
        .map(|option| describe(&string(&option["value"]), &option["name"], context))
        .collect()
}

pub fn listed_models(text: &str) -> Vec<Value> {
    let mut seen = std::collections::BTreeSet::new();
    text.lines()
        .filter_map(|line| line.split(whitespace).find(|part| !part.is_empty()))
        .filter(|id| {
            let mut bytes = id.bytes();
            bytes.next().is_some_and(|c| c.is_ascii_alphanumeric())
                && bytes.all(|c| c.is_ascii_alphanumeric() || matches!(c, b'_' | b'.' | b'-'))
                && !matches!(
                    id.to_ascii_lowercase().as_str(),
                    "model" | "models" | "available"
                )
        })
        .filter(|id| seen.insert((*id).to_owned()))
        .map(|id| describe(id, &json!(id), 256000.))
        .collect()
}

pub fn image_type(file: &str) -> Option<&'static str> {
    match Path::new(file)
        .extension()?
        .to_str()?
        .to_ascii_lowercase()
        .as_str()
    {
        "png" => Some("image/png"),
        "jpg" | "jpeg" => Some("image/jpeg"),
        "webp" => Some("image/webp"),
        "gif" => Some("image/gif"),
        _ => None,
    }
}
pub fn image_blocks(content: &Value) -> Vec<Value> {
    fn take(block: &Value, out: &mut Vec<Value>) {
        if block["type"] == "image" && block["data"].as_str().is_some_and(|data| !data.is_empty()) {
            let mime = block
                .get("mimeType")
                .filter(|v| truthy(v))
                .or_else(|| block.get("mime").filter(|v| truthy(v)))
                .map(string)
                .unwrap_or_else(|| "image/png".into());
            out.push(json!({"label":"","url":format!("data:{mime};base64,{}",block["data"].as_str().unwrap_or(""))}));
        } else if block["type"] == "resource"
            && block["resource"]["blob"]
                .as_str()
                .is_some_and(|blob| !blob.is_empty())
        {
            let resource = &block["resource"];
            let mime = resource
                .get("mimeType")
                .filter(|v| truthy(v))
                .map(string)
                .unwrap_or_else(|| "image/png".into());
            let label = resource
                .get("name")
                .filter(|v| truthy(v))
                .cloned()
                .unwrap_or(json!(""));
            out.push(json!({"label":label,"url":format!("data:{mime};base64,{}",resource["blob"].as_str().unwrap_or(""))}));
        } else if let Some(content) = block["content"].as_array() {
            for block in content {
                take(block, out);
            }
        }
    }
    let mut out = Vec::new();
    if let Some(blocks) = content.as_array() {
        for block in blocks {
            take(block, &mut out);
        }
    } else {
        take(content, &mut out);
    }
    out.into_iter()
        .filter(|item| {
            item["url"]
                .as_str()
                .is_some_and(|url| url.encode_utf16().count() <= 25 * 1024 * 1024 * 2)
        })
        .take(4)
        .collect()
}
fn pairs(items: &Value) -> Vec<Value> {
    items.as_array().into_iter().flatten().filter(|item|item["name"].as_str().is_some_and(|name|!name.is_empty())).take(64).map(|item|json!({"name":item["name"],"value":if item["value"].is_null(){String::new()}else{string(&item["value"])}})).collect()
}
pub fn mcp_servers(list: &Value) -> Vec<Value> {
    list.as_array().into_iter().flatten().filter(|server|server["name"].as_str().is_some_and(|name|!trim(name).is_empty()))
        .filter_map(|server|{
            if server["command"].as_str().is_some_and(|command|!trim(command).is_empty()){
                Some(json!({"name":server["name"],"command":server["command"],"args":server["args"].as_array().into_iter().flatten().take(64).map(string).collect::<Vec<_>>(),"env":pairs(&server["env"])}))
            }else if server["url"].as_str().is_some_and(|url|!url.is_empty()){
                Some(json!({"name":server["name"],"url":server["url"],"headers":pairs(&server["headers"])}))
            }else{None}
        }).take(16).collect()
}
pub fn additional_directories(list: &Value) -> Vec<Value> {
    list.as_array()
        .into_iter()
        .flatten()
        .filter(|item| {
            item.as_str()
                .is_some_and(|path| !path.is_empty() && Path::new(path).is_absolute())
        })
        .take(8)
        .cloned()
        .collect()
}
pub fn commands(update: &Value) -> Vec<Value> {
    update["availableCommands"].as_array().into_iter().flatten().filter(|command|command["name"].as_str().is_some_and(|name|!name.is_empty())).take(100).map(|command|json!({"name":cut(command["name"].as_str().unwrap_or(""),80),"description":cut(&or_empty(&command["description"]),200)})).collect()
}

fn reset_time(text: &str) -> Option<i64> {
    let text = trim(text);
    if let Ok(at) = DateTime::parse_from_rfc3339(text) {
        return Some(at.timestamp_millis());
    }
    if let Ok(at) = DateTime::parse_from_rfc2822(text) {
        return Some(at.timestamp_millis());
    }
    if let Ok(at) = NaiveDate::parse_from_str(text, "%Y-%m-%d") {
        return at
            .and_hms_opt(0, 0, 0)
            .map(|at| Utc.from_utc_datetime(&at).timestamp_millis());
    }
    for format in ["%Y-%m-%dT%H:%M:%S%.f", "%Y-%m-%d %H:%M:%S%.f"] {
        if let Ok(at) = NaiveDateTime::parse_from_str(text, format) {
            return Local
                .from_local_datetime(&at)
                .earliest()
                .map(|at| at.timestamp_millis());
        }
    }
    None
}
pub fn parse_usage(text: &str) -> Vec<Value> {
    text.lines().filter_map(|line|{
        let columns=line.split('\t').map(trim).collect::<Vec<_>>();if columns.len()<4{return None;}
        let percent=columns[2].strip_suffix('%')?;if percent.is_empty()||!percent.bytes().all(|byte|byte.is_ascii_digit()||byte==b'.'){return None;}
        let resets=reset_time(columns[3])?;if resets<946684800000{return None;}
        Some(json!({"name":cut(columns[0],60),"window":cut(columns[1],60),"remaining":percent.parse::<f64>().ok().map(normalized_number).unwrap_or(Value::Null),"resets":resets}))
    }).take(8).collect()
}

/// Source desktop/antigravity.js:227–236: prefer allow_once, then its
/// legacy allow-ID/name fallback; never treat Disallow as an Allow prefix.
pub fn permission(params: &Value, live: bool) -> Value {
    let options = params["options"].as_array();
    let options = options.map(Vec::as_slice).unwrap_or(&[]);
    let allow = options
        .iter()
        .find(|option| option["kind"] == "allow_once")
        .or_else(|| {
            options.iter().find(|option| {
                let id = or_empty(&option["optionId"]).to_ascii_lowercase();
                id.starts_with("allow") && !id.contains("disallow")
            })
        })
        .or_else(|| {
            options.iter().find(|option| {
                let name = or_empty(&option["name"]).to_ascii_lowercase();
                name.starts_with("allow")
                    && name
                        .chars()
                        .nth(5)
                        .is_none_or(|c| !c.is_ascii_alphanumeric() && c != '_')
            })
        });
    if live && let Some(allow) = allow {
        let mut outcome = json!({"outcome":"selected"});
        if let Some(id) = allow.get("optionId") {
            outcome["optionId"] = id.clone();
        }
        json!({"outcome":outcome})
    } else {
        json!({"outcome":{"outcome":"cancelled"}})
    }
}
pub fn chunk_text(update: &Value) -> String {
    match &update["content"] {
        Value::String(text) => text.clone(),
        Value::Array(parts) => parts
            .iter()
            .map(|part| or_empty(&part["text"]))
            .collect::<Vec<_>>()
            .join(""),
        Value::Object(object) => object.get("text").map(or_empty).unwrap_or_default(),
        _ => String::new(),
    }
}

#[derive(Clone, Debug)]
pub struct Prompt {
    pub system: String,
    pub history: String,
    pub blocks: Vec<Value>,
    pub turns: Vec<Value>,
    pub tool_names: BTreeMap<String, String>,
}
fn extract(content: &Value, vision: bool, blocks: &mut Vec<Value>) {
    if let Some(text) = content.as_str() {
        if !text.is_empty() {
            blocks.push(json!({"type":"text","text":text}));
        }
        return;
    }
    for part in content.as_array().into_iter().flatten() {
        if part["type"] == "image_url" {
            let image = part["image_url"]["url"]
                .as_str()
                .and_then(|url| url.strip_prefix("data:"))
                .and_then(|url| url.split_once(";base64,"))
                .filter(|(mime, _)| !mime.is_empty() && !mime.contains([',', ';']));
            if vision && let Some((mime, data)) = image {
                blocks.push(json!({"type":"image","data":data,"mimeType":mime}));
            } else {
                blocks.push(json!({"type":"text","text":NO_VISION}));
            }
        } else if truthy(&part["text"]) {
            blocks.push(json!({"type":"text","text":part["text"]}));
        }
    }
}
fn assistant_text(message: &Value) -> String {
    let mut parts = Vec::new();
    if let Some(text) = message["content"].as_str().filter(|text| !text.is_empty()) {
        parts.push(text.to_owned());
    }
    for call in message["tool_calls"].as_array().into_iter().flatten() {
        parts.push(format!(
            "[Tool Call id={} name={} args={}]",
            string(&call["id"]),
            string(&call["function"]["name"]),
            if truthy(&call["function"]["arguments"]) {
                string(&call["function"]["arguments"])
            } else {
                "{}".into()
            }
        ));
    }
    parts.join("\n")
}
fn plain(content: &Value) -> String {
    if let Some(text) = content.as_str() {
        return text.into();
    }
    content
        .as_array()
        .into_iter()
        .flatten()
        .filter(|part| truthy(&part["text"]))
        .map(|part| string(&part["text"]))
        .collect::<Vec<_>>()
        .join("\n")
}
pub fn tail_blocks(turns: &[Value], vision: bool, names: &BTreeMap<String, String>) -> Vec<Value> {
    let mut blocks = Vec::new();
    for message in turns {
        match message["role"].as_str().unwrap_or(""){
        "user"=>extract(&message["content"],vision,&mut blocks),"assistant"=>{let text=assistant_text(message);if !text.is_empty(){blocks.push(json!({"type":"text","text":format!("Assistant:\n{text}")}));}},
        "tool"=>blocks.push(json!({"type":"text","text":format!("Tool Result ({}, id={}):\n{}",names.get(message["tool_call_id"].as_str().unwrap_or("")).map(String::as_str).unwrap_or("tool"),string(&message["tool_call_id"]),or_empty(&message["content"]))})),_=>{}
    }
    }
    blocks
}
pub fn build_prompt(messages: &[Value], vision: bool) -> Prompt {
    let mut system = Vec::new();
    let mut turns = Vec::new();
    let mut tool_names = BTreeMap::new();
    for message in messages {
        if message["role"] == "system" {
            let mut blocks = Vec::new();
            extract(&message["content"], false, &mut blocks);
            let text = blocks
                .iter()
                .map(|block| or_empty(&block["text"]))
                .filter(|text| !text.is_empty())
                .collect::<Vec<_>>()
                .join("\n");
            if !text.is_empty() {
                system.push(text);
            }
        } else {
            if message["role"] == "assistant" {
                for call in message["tool_calls"].as_array().into_iter().flatten() {
                    if let (Some(id), Some(name)) = (
                        call["id"].as_str().filter(|id| !id.is_empty()),
                        call["function"]["name"]
                            .as_str()
                            .filter(|name| !name.is_empty()),
                    ) {
                        tool_names.insert(id.into(), name.into());
                    }
                }
            }
            turns.push(message.clone());
        }
    }
    let mut split = turns.len();
    if let Some(last) = turns.last()
        && ["user", "tool"].iter().any(|role| last["role"] == *role)
    {
        while split > 0 && turns[split - 1]["role"] == last["role"] {
            split -= 1;
        }
    }
    let mut earlier = Vec::new();
    for message in &turns[..split] {
        match message["role"].as_str().unwrap_or("") {
            "user" => earlier.push(format!("User:\n{}", plain(&message["content"]))),
            "assistant" => {
                let text = assistant_text(message);
                if !text.is_empty() {
                    earlier.push(format!("Assistant:\n{text}"));
                }
            }
            "tool" => earlier.push(format!(
                "Tool Result ({}, id={}):\n{}",
                tool_names
                    .get(message["tool_call_id"].as_str().unwrap_or(""))
                    .map(String::as_str)
                    .unwrap_or("tool"),
                string(&message["tool_call_id"]),
                or_empty(&message["content"])
            )),
            _ => {}
        }
    }
    let history = if earlier.is_empty() {
        String::new()
    } else {
        format!(
            "<conversation_history>\n{}\n</conversation_history>\nContinue the conversation naturally from the history above.",
            earlier.join("\n\n")
        )
    };
    let mut blocks = Vec::new();
    if !history.is_empty() {
        blocks.push(json!({"type":"text","text":history}));
    }
    blocks.extend(tail_blocks(&turns[split..], vision, &tool_names));
    if blocks.is_empty() {
        blocks.push(json!({"type":"text","text":"…"}));
    }
    Prompt {
        system: system.join("\n\n"),
        history,
        blocks,
        turns,
        tool_names,
    }
}
pub fn format_prompt(messages: &[Value], vision: bool) -> Vec<Value> {
    let built = build_prompt(messages, vision);
    let lead = [built.system.as_str(), built.history.as_str()]
        .into_iter()
        .filter(|text| !text.is_empty())
        .collect::<Vec<_>>()
        .join("\n\n");
    let mut blocks = Vec::new();
    if !lead.is_empty() {
        blocks.push(json!({"type":"text","text":format!("{lead}\n\n")}));
    }
    blocks.extend(
        built
            .blocks
            .into_iter()
            .filter(|block| built.history.is_empty() || block["text"] != built.history),
    );
    if blocks.is_empty() {
        blocks.push(json!({"type":"text","text":"…"}));
    }
    blocks
}
pub fn hash_text(text: &str) -> String {
    format!("{:x}", Sha256::digest(text.as_bytes()))[..24].into()
}
pub fn hash_turns(turns: &[Value]) -> String {
    let shape = turns
        .iter()
        .map(|message| {
            json!([
                if truthy(&message["role"]) {
                    message["role"].clone()
                } else {
                    json!("")
                },
                if let Some(text) = message["content"].as_str() {
                    cut(text, 4000)
                } else {
                    message["content"]
                        .as_array()
                        .into_iter()
                        .flatten()
                        .map(|part| {
                            if part["type"] == "image_url" {
                                "<image>".into()
                            } else {
                                cut(&or_empty(&part["text"]), 4000)
                            }
                        })
                        .collect::<Vec<_>>()
                        .join("\n")
                },
                message["tool_calls"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .map(|call| format!(
                        "{}:{}",
                        or_empty(&call["function"]["name"]),
                        cut(&or_empty(&call["function"]["arguments"]), 500)
                    ))
                    .collect::<Vec<_>>()
                    .join(","),
                if truthy(&message["tool_call_id"]) {
                    message["tool_call_id"].clone()
                } else {
                    json!("")
                }
            ])
        })
        .collect::<Vec<_>>();
    hash_text(&json!(shape).to_string())
}
