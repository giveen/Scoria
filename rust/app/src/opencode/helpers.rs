use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::collections::BTreeMap;
pub const LEVELS: [&str; 7] = ["none", "minimal", "low", "medium", "high", "xhigh", "max"];
pub const NO_VISION: &str = "[A picture was here, but the selected model can't see pictures]";
pub fn truthy(value: &Value) -> bool {
    match value {
        Value::Null => false,
        Value::Bool(v) => *v,
        Value::Number(n) => n.as_f64().is_some_and(|n| n != 0.),
        Value::String(v) => !v.is_empty(),
        _ => true,
    }
}
pub fn string(value: &Value) -> String {
    match value {
        Value::String(v) => v.clone(),
        Value::Null => "null".into(),
        Value::Array(values) => values
            .iter()
            .map(|v| {
                if v.is_null() {
                    String::new()
                } else {
                    string(v)
                }
            })
            .collect::<Vec<_>>()
            .join(","),
        Value::Object(_) => "[object Object]".into(),
        _ => value.to_string(),
    }
}
pub fn text(value: &Value) -> String {
    if let Some(text) = value.as_str() {
        text.into()
    } else {
        value
            .as_array()
            .into_iter()
            .flatten()
            .filter(|part| part["type"] == "text")
            .map(|part| {
                part.get("text")
                    .filter(|v| !v.is_null())
                    .map(string)
                    .unwrap_or_default()
            })
            .collect::<Vec<_>>()
            .join("\n")
    }
}
fn trim(text: &str) -> &str {
    text.trim_matches(|c: char| (c.is_whitespace() && c != '\u{85}') || c == '\u{feff}')
}
fn numeric(value: Option<&Value>) -> Option<f64> {
    match value? {
        Value::Null => Some(0.),
        Value::Bool(v) => Some(if *v { 1. } else { 0. }),
        Value::Number(v) => v.as_f64(),
        Value::Array(_) => numeric(Some(&json!(string(value?)))),
        Value::String(raw) => {
            let raw = trim(raw);
            if raw.is_empty() {
                return Some(0.);
            }
            for (prefix, radix) in [
                ("0x", 16),
                ("0X", 16),
                ("0o", 8),
                ("0O", 8),
                ("0b", 2),
                ("0B", 2),
            ] {
                if let Some(digits) = raw.strip_prefix(prefix) {
                    if digits.is_empty() {
                        return None;
                    }
                    return digits.chars().try_fold(0., |n, c| {
                        Some(n * f64::from(radix) + f64::from(c.to_digit(radix)?))
                    });
                }
            }
            if matches!(raw, "Infinity" | "+Infinity") {
                return Some(f64::INFINITY);
            }
            if raw == "-Infinity" {
                return Some(f64::NEG_INFINITY);
            }
            if raw.to_ascii_lowercase().contains("inf") {
                return None;
            }
            raw.parse().ok().filter(|n: &f64| !n.is_nan())
        }
        _ => None,
    }
}
pub fn number(n: f64) -> Value {
    if n.fract() == 0. {
        if n >= 0. && n < u64::MAX as f64 {
            return json!(n as u64);
        }
        if n >= i64::MIN as f64 && n < i64::MAX as f64 {
            return json!(n as i64);
        }
    }
    json!(n)
}
pub fn normalized(value: Value) -> Value {
    match value {
        Value::Number(ref n) => number(n.as_f64().unwrap_or_default()),
        Value::Array(values) => Value::Array(values.into_iter().map(normalized).collect()),
        Value::Object(map) => {
            Value::Object(map.into_iter().map(|(k, v)| (k, normalized(v))).collect())
        }
        _ => value,
    }
}
pub fn paid_chat(model: &Value) -> bool {
    truthy(&model["id"])
        && model["type"] == "chat"
        && !string(&model["id"]).to_ascii_lowercase().ends_with("-free")
        && numeric(model.pointer("/cost/text/input/price")) != Some(0.)
}
pub fn pick_route(model: &Value) -> Option<Value> {
    let mut kinds = vec![
        "messages",
        "responses",
        "chat-completions",
        "generate-content",
    ];
    if let Some(recommended) = model["recommended_api"]
        .as_str()
        .filter(|kind| kinds.contains(kind))
    {
        kinds.retain(|kind| *kind != recommended);
        kinds.insert(0, recommended);
    }
    kinds.into_iter().find_map(|kind| {
        let entry = &model["api"][kind];
        if !truthy(&entry["base_url"]) {
            return None;
        }
        let mut route =
            json!({"kind":kind,"baseUrl":string(&entry["base_url"]).trim_end_matches('/')});
        if truthy(&entry["compatibility"]["reasoning_field"]) {
            route["reasoningField"] = entry["compatibility"]["reasoning_field"].clone();
        }
        Some(route)
    })
}
fn token_price(value: Option<&Value>) -> Option<Value> {
    numeric(value)
        .filter(|n| n.is_finite() && *n >= 0.)
        .map(|n| number(n / 1e6))
}
pub fn pricing(cost: &Value) -> Value {
    let input = &cost["text"]["input"];
    let output = &cost["text"]["output"];
    let Some(base) = token_price(input.get("price")) else {
        return json!({"steps":[],"price":null});
    };
    let mut price = json!({"in":base});
    for (key, value) in [
        ("hit", input.pointer("/cache/read")),
        ("write", input.pointer("/cache/write")),
        ("out", output.get("price")),
    ] {
        if let Some(value) = token_price(value) {
            price[key] = value;
        }
    }
    let mut over = Vec::<(f64, Value)>::new();
    for item in input["overrides"].as_array().into_iter().flatten() {
        let Some(at) =
            numeric(item.pointer("/when/context/gt")).filter(|n| n.is_finite() && *n > 0.)
        else {
            continue;
        };
        let key = at.round();
        let mut row = json!({"at":number(at.round())});
        for (key, value) in [
            ("in", item.get("price")),
            ("hit", item.pointer("/cache/read")),
            ("write", item.pointer("/cache/write")),
        ] {
            if let Some(value) = token_price(value) {
                row[key] = value;
            }
        }
        if let Some(existing) = over.iter_mut().find(|(at, _)| *at == key) {
            existing.1 = row;
        } else {
            over.push((key, row));
        }
    }
    for item in output["overrides"].as_array().into_iter().flatten() {
        let Some(at) =
            numeric(item.pointer("/when/context/gt")).filter(|n| n.is_finite() && *n > 0.)
        else {
            continue;
        };
        let key = at.round();
        if !over.iter().any(|(at, _)| *at == key) {
            over.push((key, json!({"at":number(key)})));
        }
        let row = &mut over.iter_mut().find(|(at, _)| *at == key).unwrap().1;
        if let Some(value) = token_price(item.get("price")) {
            row["out"] = value;
        }
    }
    over.sort_by(|(left, _), (right, _)| left.total_cmp(right));
    let over = over.into_iter().map(|(_, row)| row).collect::<Vec<_>>();
    let steps = over
        .iter()
        .filter(|item| item.get("in").is_none() || item["in"].as_f64() > base.as_f64())
        .map(|item| item["at"].clone())
        .collect::<Vec<_>>();
    price["over"] = json!(over);
    json!({"steps":steps,"price":price})
}
pub fn efforts(model: &Value, kind: &str) -> Value {
    let reasoning = &model["capabilities"]["reasoning"];
    if !truthy(&reasoning["supported"]) {
        return json!({"efforts":["none"],"defaultEffort":"none","thinking":"none"});
    }
    let raw = reasoning["effort"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|level| level.as_str().filter(|level| !level.is_empty()))
        .collect::<Vec<_>>();
    let mut ordered = LEVELS
        .iter()
        .copied()
        .filter(|level| raw.contains(level))
        .chain(raw.iter().copied().filter(|level| !LEVELS.contains(level)))
        .collect::<Vec<_>>();
    let toggle = reasoning["toggle"] == true;
    if kind == "messages" {
        if ordered.is_empty() {
            return json!({"efforts":["none","low","high"],"defaultEffort":"high","thinking":"budget"});
        }
        if toggle && !ordered.contains(&"none") {
            ordered.insert(0, "none");
        }
        let default = if ordered.contains(&"high") {
            "high"
        } else {
            ordered.last().copied().unwrap_or("none")
        };
        return json!({"efforts":ordered,"defaultEffort":default,"thinking":"adaptive"});
    }
    let explicit = !ordered.is_empty();
    if !explicit {
        ordered = vec!["low", "medium", "high"];
    }
    let off = toggle && !ordered.contains(&"none");
    if off {
        ordered.insert(0, "none");
    }
    let default = if ordered.contains(&"medium") {
        "medium"
    } else if ordered.contains(&"high") {
        "high"
    } else {
        ordered.last().copied().unwrap_or("none")
    };
    json!({"efforts":ordered,"defaultEffort":default,"thinking":if !explicit{"toggle"}else if off{"switch"}else{"levels"}})
}
fn group(model: &Value) -> String {
    let canonical = if truthy(&model["canonical_id"]) {
        string(&model["canonical_id"])
    } else {
        String::new()
    };
    let prefix = canonical.split('/').next().unwrap_or("").to_lowercase();
    match prefix.as_str() {
        "" => "OpenCode".into(),
        "alibaba" | "qwen" => "Qwen".into(),
        "anthropic" => "Anthropic".into(),
        "deepseek" => "DeepSeek".into(),
        "google" => "Google".into(),
        "meituan" => "Meituan".into(),
        "meta" => "Meta".into(),
        "minimax" => "MiniMax".into(),
        "mistral" => "Mistral".into(),
        "moonshotai" | "kimi" => "Moonshot".into(),
        "openai" => "OpenAI".into(),
        "tencent" => "Tencent".into(),
        "xai" => "xAI".into(),
        "xiaomi" => "Xiaomi".into(),
        "zhipuai" | "zai" | "z-ai" => "Z.AI".into(),
        _ => prefix
            .split(['-', '_'])
            .filter(|part| !part.is_empty())
            .map(|part| {
                let mut chars = part.chars();
                chars
                    .next()
                    .map(|first| first.to_uppercase().collect::<String>() + chars.as_str())
                    .unwrap_or_default()
            })
            .collect::<Vec<_>>()
            .join(" "),
    }
}
pub fn describe(provider: &str, model: &Value) -> Option<Value> {
    let route = pick_route(model)?;
    let mut value = json!({"id":format!("{provider}:{}",string(&model["id"])),"provider":provider,"api":model["id"],"name":if truthy(&model["name"]){model["name"].clone()}else{model["id"].clone()},"group":group(model),"context":number(numeric(model.pointer("/limit/input")).filter(|n|*n!=0.).or_else(||numeric(model.pointer("/limit/context"))).unwrap_or(0.)),"output":number(numeric(model.pointer("/limit/output")).unwrap_or(0.)),"vision":model["modalities"]["input"].as_array().is_some_and(|inputs|inputs.iter().any(|v|string(v).starts_with("image/"))),"tools":model["capabilities"]["tools"]["supported"]!=false,"fast":model["capabilities"]["service_tier"].as_array().is_some_and(|values|values.contains(&json!("priority"))),"route":route});
    let effort = efforts(model, value["route"]["kind"].as_str().unwrap_or(""));
    value.as_object_mut()?.extend(effort.as_object()?.clone());
    if provider != "opencode-go" {
        let pricing = pricing(&model["cost"]);
        if pricing["steps"]
            .as_array()
            .is_some_and(|steps| !steps.is_empty())
        {
            value["steps"] = pricing["steps"].clone();
        }
        if truthy(&pricing["price"]) {
            value["price"] = pricing["price"].clone();
        }
    }
    Some(value)
}
pub fn described(provider: &str, list: &Value) -> Vec<Value> {
    list.as_array()
        .into_iter()
        .flatten()
        .filter(|model| paid_chat(model))
        .filter_map(|model| describe(provider, model))
        .collect()
}
fn canonical(value: Value) -> Value {
    match normalized(value) {
        Value::Object(map) => {
            let mut entries = map.into_iter().collect::<Vec<_>>();
            entries.sort_by_key(|(key, _)| {
                key.parse::<u32>()
                    .ok()
                    .filter(|n| *n < u32::MAX && n.to_string() == *key)
                    .map(|n| (0, n))
                    .unwrap_or((1, 0))
            });
            Value::Object(
                entries
                    .into_iter()
                    .map(|(k, v)| (k, canonical(v)))
                    .collect(),
            )
        }
        Value::Array(values) => Value::Array(values.into_iter().map(canonical).collect()),
        other => other,
    }
}
pub fn session_id(
    provider: &str,
    model: &str,
    messages: &[Value],
    explicit: Option<&str>,
) -> String {
    if let Some(session) = explicit.map(trim).filter(|session| !session.is_empty()) {
        return session.into();
    }
    let seed = serde_json::to_string(&canonical(json!(&messages[..messages.len().min(2)])))
        .unwrap_or_default();
    format!(
        "og-{}",
        Sha256::digest(format!("{provider}:{model}:{seed}").as_bytes())
            .iter()
            .map(|b| format!("{b:02x}"))
            .collect::<String>()
            .chars()
            .take(24)
            .collect::<String>()
    )
}
fn parts(content: &Value, vision: bool) -> Value {
    if let Some(parts) = content.as_array() {
        json!(parts.iter().map(|part|if part["type"]=="image_url"{if vision{json!({"type":"image_url","image_url":{"url":part["image_url"]["url"]}})}else{json!({"type":"text","text":NO_VISION})}}else{json!({"type":"text","text":if truthy(&part["text"]){part["text"].clone()}else{json!("")}})}).collect::<Vec<_>>())
    } else if truthy(content) {
        content.clone()
    } else {
        json!("")
    }
}
pub fn chat_convert(
    messages: &[Value],
    provider: &str,
    model: &str,
    vision: bool,
    reasoning_field: &str,
) -> Vec<Value> {
    let lead = messages
        .iter()
        .position(|message| message["role"] != "system")
        .unwrap_or(messages.len());
    let system = messages[..lead]
        .iter()
        .map(|m| text(&m["content"]))
        .filter(|s| !s.is_empty())
        .collect::<Vec<_>>()
        .join("\n\n");
    let mut out = Vec::new();
    if !system.is_empty() {
        out.push(json!({"role":"system","content":system}));
    }
    for message in &messages[lead..] {
        match message["role"].as_str().unwrap_or(""){
        "tool"=>out.push(json!({"role":"tool","tool_call_id":message["tool_call_id"],"content":if truthy(&message["content"]){message["content"].clone()}else{json!("")}})),
        "assistant"=>{
            let calls=message["tool_calls"].as_array().into_iter().flatten().map(|call|json!({"id":call["id"],"type":"function","function":{"name":call["function"]["name"],"arguments":if truthy(&call["function"]["arguments"]){call["function"]["arguments"].clone()}else{json!("{}")}}})).collect::<Vec<_>>();
            let mut entry=json!({"role":"assistant","content":if truthy(&message["content"]){message["content"].clone()}else if !calls.is_empty(){Value::Null}else{json!("")}});
            if !calls.is_empty(){entry["tool_calls"]=json!(calls);}
            if message["native"]["provider"]==provider&&message["native"]["model"]==model&&truthy(&message["native"]["reasoning"]){entry[reasoning_field]=message["native"]["reasoning"].clone();}
            out.push(entry);
        },
        _=>out.push(json!({"role":if message["role"]=="system"{"system"}else{"user"},"content":parts(&message["content"],vision)})),
    }
    }
    out
}
pub fn clean_schema(schema: &Value) -> Option<Value> {
    if let Some(values) = schema.as_array() {
        return Some(json!(
            values
                .iter()
                .map(|v| clean_schema(v).unwrap_or(Value::Null))
                .collect::<Vec<_>>()
        ));
    }
    let object = schema.as_object()?;
    let mut out = serde_json::Map::new();
    for (key, value) in object {
        if ["$schema", "additionalProperties", "$defs", "definitions"].contains(&key.as_str()) {
            continue;
        }
        if key == "type"
            && let Some(types) = value.as_array()
        {
            out.insert(
                "type".into(),
                types
                    .iter()
                    .find(|v| *v != &json!("null"))
                    .cloned()
                    .filter(truthy)
                    .unwrap_or(json!("string")),
            );
            if types.contains(&json!("null")) {
                out.insert("nullable".into(), json!(true));
            }
            continue;
        }
        if key == "properties"
            && let Some(properties) = value.as_object()
        {
            out.insert(
                key.clone(),
                Value::Object(
                    properties
                        .iter()
                        .filter_map(|(k, v)| Some((k.clone(), clean_schema(v)?)))
                        .collect(),
                ),
            );
            continue;
        }
        if key == "items" {
            if let Some(value) = clean_schema(value) {
                out.insert(key.clone(), value);
            }
            continue;
        }
        if matches!(key.as_str(), "anyOf" | "oneOf") && value.is_array() {
            out.insert(
                "anyOf".into(),
                json!(
                    value
                        .as_array()?
                        .iter()
                        .map(|v| clean_schema(v).unwrap_or(Value::Null))
                        .collect::<Vec<_>>()
                ),
            );
            continue;
        }
        out.insert(key.clone(), value.clone());
    }
    Some(Value::Object(out))
}
fn gemini_parts(content: &Value, vision: bool) -> Vec<Value> {
    if let Some(text) = content.as_str() {
        return vec![json!({"text":if text.is_empty(){"…"}else{text}})];
    }
    let mut parts = Vec::new();
    for part in content.as_array().into_iter().flatten() {
        if part["type"] == "image_url" {
            let image = part["image_url"]["url"]
                .as_str()
                .and_then(|url| url.strip_prefix("data:"))
                .and_then(|url| url.split_once(";base64,"))
                .filter(|(mime, _)| !mime.is_empty() && !mime.contains([',', ';']));
            parts.push(if let Some((mime, data)) = image.filter(|_| vision) {
                json!({"inlineData":{"mimeType":mime,"data":data}})
            } else {
                json!({"text":NO_VISION})
            });
        } else if truthy(&part["text"]) {
            parts.push(json!({"text":part["text"]}));
        }
    }
    if parts.is_empty() {
        parts.push(json!({"text":"…"}));
    }
    parts
}
pub fn gemini_convert(messages: &[Value], model: &str, vision: bool) -> Value {
    let mut system = Vec::new();
    let mut contents = Vec::<Value>::new();
    let mut tools = BTreeMap::<String, String>::new();
    let mut push = |role: &str, parts: Vec<Value>| {
        if parts.is_empty() {
            return;
        }
        if let Some(last) = contents.last_mut().filter(|last| last["role"] == role) {
            last["parts"].as_array_mut().unwrap().extend(parts);
        } else {
            contents.push(json!({"role":role,"parts":parts}));
        }
    };
    for message in messages {
        match message["role"].as_str().unwrap_or("") {
            "system" => {
                let text = text(&message["content"]);
                if !text.is_empty() {
                    system.push(text);
                }
            }
            "assistant" => {
                let calls = message["tool_calls"]
                    .as_array()
                    .cloned()
                    .unwrap_or_default();
                for call in &calls {
                    if let (Some(id), Some(name)) = (
                        call["id"].as_str().filter(|s| !s.is_empty()),
                        call["function"]["name"].as_str().filter(|s| !s.is_empty()),
                    ) {
                        tools.insert(id.into(), name.into());
                    }
                }
                if message["native"]["provider"] == "opencode-gemini"
                    && message["native"]["model"] == model
                    && let Some(parts) = message["native"]["parts"]
                        .as_array()
                        .filter(|p| !p.is_empty())
                {
                    push("model", parts.clone());
                    continue;
                }
                let mut parts = Vec::new();
                if truthy(&message["content"]) {
                    parts.push(json!({"text":message["content"]}));
                }
                for call in calls {
                    let args = call["function"]["arguments"]
                        .as_str()
                        .and_then(|s| {
                            serde_json::from_str::<Value>(if s.is_empty() { "{}" } else { s }).ok()
                        })
                        .filter(|v| v.is_object() || v.is_array())
                        .unwrap_or(json!({}));
                    let mut function = json!({"name":call["function"]["name"],"args":args});
                    if truthy(&call["id"]) {
                        function["id"] = call["id"].clone();
                    }
                    parts.push(json!({"functionCall":function}));
                }
                push("model", parts);
            }
            "tool" => {
                let mut response = json!({"name":tools.get(message["tool_call_id"].as_str().unwrap_or("")).map_or("tool",String::as_str),"response":{"result":if truthy(&message["content"]){message["content"].clone()}else{json!("")}}});
                if truthy(&message["tool_call_id"]) {
                    response["id"] = message["tool_call_id"].clone();
                }
                push("user", vec![json!({"functionResponse":response})]);
            }
            _ => push("user", gemini_parts(&message["content"], vision)),
        }
    }
    json!({"system":system.join("\n\n"),"contents":contents})
}
pub fn chat_body(request: &Value, route: &Value, reasoning: bool, stream_options: bool) -> Value {
    let mut body = json!({"model":request["model"],"messages":chat_convert(request["messages"].as_array().map_or(&[],Vec::as_slice),request["provider"].as_str().unwrap_or(""),request["model"].as_str().unwrap_or(""),request["vision"]!=false,route["reasoningField"].as_str().filter(|s|!s.is_empty()).unwrap_or("reasoning_content")),"stream":true});
    if stream_options {
        body["stream_options"] = json!({"include_usage":true});
    }
    if reasoning && truthy(&request["thinking"]) && request["thinking"] != "none" {
        if truthy(&request["effort"]) && request["effort"] != "none" {
            body["reasoning_effort"] = request["effort"].clone();
        } else if matches!(request["thinking"].as_str(), Some("switch" | "toggle")) {
            body["reasoning_effort"] = json!("none");
        }
    }
    if truthy(&request["maxTokens"]) {
        let max = numeric(request.get("maxTokens")).unwrap_or(0.);
        body["max_tokens"] = number(if truthy(&request["output"]) {
            max.min(numeric(request.get("output")).unwrap_or(0.))
        } else {
            max
        });
    }
    if let Some(tools) = request["tools"].as_array().filter(|t| !t.is_empty()) {
        body["tools"] = json!(
            tools
                .iter()
                .map(|tool| {
                    let mut function = json!({"name":tool["function"]["name"]});
                    for key in ["description", "parameters"] {
                        if let Some(value) = tool["function"].get(key) {
                            function[key] = value.clone();
                        }
                    }
                    json!({"type":"function","function":function})
                })
                .collect::<Vec<_>>()
        );
    }
    body
}
pub fn gemini_body(request: &Value, thinking: bool) -> Value {
    let converted = gemini_convert(
        request["messages"].as_array().map_or(&[], Vec::as_slice),
        request["model"].as_str().unwrap_or(""),
        request["vision"] != false,
    );
    let mut body = json!({"contents":converted["contents"]});
    if truthy(&converted["system"]) {
        body["systemInstruction"] = json!({"parts":[{"text":converted["system"]}]});
    }
    let mut generation = json!({});
    if truthy(&request["maxTokens"]) {
        let max = numeric(request.get("maxTokens")).unwrap_or(0.);
        generation["maxOutputTokens"] = number(if truthy(&request["output"]) {
            max.min(numeric(request.get("output")).unwrap_or(0.))
        } else {
            max
        });
    }
    if thinking && truthy(&request["thinking"]) && request["thinking"] != "none" {
        if truthy(&request["effort"]) && request["effort"] != "none" {
            generation["thinkingConfig"] = json!({"includeThoughts":true,"thinkingLevel":string(&request["effort"]).to_uppercase()});
        } else if matches!(request["thinking"].as_str(), Some("switch" | "toggle")) {
            generation["thinkingConfig"] = json!({"thinkingBudget":0});
        }
    }
    if generation.as_object().is_some_and(|o| !o.is_empty()) {
        body["generationConfig"] = generation;
    }
    if let Some(tools) = request["tools"].as_array().filter(|t| !t.is_empty()) {
        body["tools"] = json!([{"functionDeclarations":tools.iter().map(|tool|{let mut item=json!({"name":tool["function"]["name"],"description":if truthy(&tool["function"]["description"]){tool["function"]["description"].clone()}else{json!("")}});if truthy(&tool["function"]["parameters"])&&let Some(schema)=clean_schema(&tool["function"]["parameters"]){item["parameters"]=schema;}item}).collect::<Vec<_>>()}]);
    }
    body
}
