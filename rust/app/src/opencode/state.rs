use super::helpers::{number, truthy};
use anyhow::{Result, bail};
use serde_json::{Value, json};

/// The source adapter consumes each data line independently, not SSE joined fields.
#[derive(Default)]
pub struct Lines {
    pending: Vec<u8>,
}
impl Lines {
    pub fn push(&mut self, bytes: &[u8], eof: bool) -> Result<Vec<Option<Value>>> {
        let mut events = Vec::new();
        for part in bytes.split_inclusive(|b| *b == b'\n') {
            if self.pending.len() + part.len() > 16 * 1024 * 1024 {
                bail!("OpenCode event exceeds 16 MiB");
            }
            self.pending.extend_from_slice(part);
            if part.last() == Some(&b'\n') {
                Self::line(&self.pending, &mut events);
                self.pending.clear();
            }
        }
        if eof && !self.pending.is_empty() {
            Self::line(&self.pending, &mut events);
            self.pending.clear();
        }
        Ok(events)
    }
    fn line(bytes: &[u8], events: &mut Vec<Option<Value>>) {
        let line = String::from_utf8_lossy(bytes);
        let Some(data) = line.trim_end().strip_prefix("data:").map(str::trim) else {
            return;
        };
        if data == "[DONE]" {
            events.push(None);
        } else if let Ok(value) = serde_json::from_str(data) {
            events.push(Some(value));
        }
    }
}
pub struct State {
    result: Value,
    calls: Vec<Value>,
    parts: Vec<Value>,
    raw_finish: String,
    ended: bool,
    gemini: bool,
    provider: String,
    model: String,
    field: String,
}
fn tokens(value: &Value) -> Value {
    if truthy(value) {
        value.clone()
    } else {
        json!(0)
    }
}
fn add(a: &Value, b: &Value) -> Value {
    number(a.as_f64().unwrap_or(0.) + b.as_f64().unwrap_or(0.))
}
impl State {
    pub fn new(provider: &str, model: &str, field: &str, gemini: bool) -> Self {
        Self {
            result: json!({"content":"","reasoning":"","toolCalls":[],"finishReason":null,"usage":null}),
            calls: Vec::new(),
            parts: Vec::new(),
            raw_finish: String::new(),
            ended: false,
            gemini,
            provider: provider.into(),
            model: model.into(),
            field: field.into(),
        }
    }
    fn append(&mut self, key: &str, value: &str) {
        let current = self.result[key].as_str().unwrap_or_default();
        self.result[key] = json!(format!("{current}{value}"));
    }
    pub fn has_finish(&self) -> bool {
        !self.raw_finish.is_empty()
    }
    pub fn apply(
        &mut self,
        event: Option<Value>,
        on_delta: &mut impl FnMut(String),
    ) -> Result<bool> {
        let Some(event) = event else {
            self.ended = true;
            return Ok(false);
        };
        if truthy(&event["error"]) {
            bail!(
                "{}",
                event["error"]["message"]
                    .as_str()
                    .unwrap_or("OpenCode stopped the answer")
            );
        }
        if self.gemini {
            self.gemini(&event, on_delta);
        } else {
            self.chat(&event, on_delta)?;
        }
        Ok(true)
    }
    fn chat(&mut self, event: &Value, on_delta: &mut impl FnMut(String)) -> Result<()> {
        let usage = &event["usage"];
        if truthy(usage) {
            let prompt = tokens(&usage["prompt_tokens"]);
            let completion = tokens(&usage["completion_tokens"]);
            self.result["usage"] = json!({"prompt_tokens":prompt,"completion_tokens":completion,"total_tokens":if truthy(&usage["total_tokens"]){usage["total_tokens"].clone()}else{add(&prompt,&completion)},"cached_tokens":usage.pointer("/prompt_tokens_details/cached_tokens").filter(|v|!v.is_null()).or_else(||usage.get("prompt_cache_hit_tokens")).cloned().unwrap_or(json!(0)),"written_tokens":tokens(&usage["prompt_tokens_details"]["cache_write_tokens"])});
        }
        let choice = &event["choices"][0];
        let delta = &choice["delta"];
        let thought = [self.field.as_str(), "reasoning_content", "reasoning"]
            .into_iter()
            .find_map(|key| delta[key].as_str().filter(|s| !s.is_empty()))
            .unwrap_or("")
            .to_owned();
        self.append("reasoning", &thought);
        if let Some(text) = delta["content"].as_str().filter(|s| !s.is_empty()) {
            self.append("content", text);
            on_delta(text.into());
        }
        for part in delta["tool_calls"].as_array().into_iter().flatten() {
            let last = self.calls.len().saturating_sub(1);
            let fresh = truthy(&part["id"])
                && self
                    .calls
                    .last()
                    .is_some_and(|call| truthy(&call["id"]) && call["id"] != part["id"]);
            let index = if part["index"].is_null() {
                if fresh { last + 1 } else { last }
            } else {
                // Never attach a malformed index to a different executable call.
                let index = part["index"]
                    .as_u64()
                    .ok_or_else(|| anyhow::anyhow!("OpenCode sent an invalid tool index"))?;
                if index > 16384 {
                    bail!("OpenCode tool index exceeds 16384");
                }
                index as usize
            };
            if index > 16384 {
                bail!("OpenCode tool index exceeds 16384");
            }
            while self.calls.len() <= index {
                self.calls
                    .push(json!({"id":"","type":"function","function":{"name":"","arguments":""}}));
            }
            let call = &mut self.calls[index];
            if truthy(&part["id"]) {
                call["id"] = part["id"].clone();
            }
            for key in ["name", "arguments"] {
                if let Some(value) = part["function"][key].as_str().filter(|s| !s.is_empty()) {
                    call["function"][key] = json!(format!(
                        "{}{value}",
                        call["function"][key].as_str().unwrap_or("")
                    ));
                }
            }
        }
        if let Some(finish) = choice["finish_reason"].as_str().filter(|s| !s.is_empty()) {
            self.raw_finish = finish.into();
        }
        Ok(())
    }
    fn gemini(&mut self, event: &Value, on_delta: &mut impl FnMut(String)) {
        let usage = &event["usageMetadata"];
        if truthy(usage) {
            let prompt = tokens(&usage["promptTokenCount"]);
            let completion = add(
                &tokens(&usage["candidatesTokenCount"]),
                &tokens(&usage["thoughtsTokenCount"]),
            );
            self.result["usage"] = json!({"prompt_tokens":prompt,"completion_tokens":completion,"total_tokens":if truthy(&usage["totalTokenCount"]){usage["totalTokenCount"].clone()}else{add(&prompt,&completion)},"cached_tokens":tokens(&usage["cachedContentTokenCount"]),"written_tokens":0});
        }
        let candidate = &event["candidates"][0];
        for part in candidate["content"]["parts"]
            .as_array()
            .into_iter()
            .flatten()
        {
            if let Some(last) = self.parts.last_mut().filter(|last| {
                last["text"].is_string()
                    && part["text"].is_string()
                    && !truthy(&last["thoughtSignature"])
                    && !truthy(&part["thoughtSignature"])
                    && truthy(&last["thought"]) == truthy(&part["thought"])
            }) {
                last["text"] = json!(format!(
                    "{}{}",
                    last["text"].as_str().unwrap(),
                    part["text"].as_str().unwrap()
                ));
            } else {
                self.parts.push(part.clone());
            }
            if let Some(text) = part["text"].as_str().filter(|s| !s.is_empty()) {
                let key = if truthy(&part["thought"]) {
                    "reasoning"
                } else {
                    "content"
                };
                self.append(key, text);
                if key == "content" {
                    on_delta(text.into());
                }
            } else if truthy(&part["functionCall"]["name"]) {
                let call = &part["functionCall"];
                let id = if truthy(&call["id"]) {
                    call["id"].clone()
                } else {
                    json!(format!(
                        "call_{}",
                        self.calls
                            .iter()
                            .filter(|v| v["nativeGenerated"] == true)
                            .count()
                            + 1
                    ))
                };
                let mut entry = json!({"id":id,"type":"function","function":{"name":call["name"],"arguments":serde_json::to_string(call.get("args").filter(|v|!v.is_null()).unwrap_or(&json!({}))).unwrap()}});
                if !truthy(&call["id"]) {
                    entry["nativeGenerated"] = json!(true);
                }
                self.calls.push(entry);
            }
        }
        if let Some(finish) = candidate["finishReason"].as_str().filter(|s| !s.is_empty()) {
            self.raw_finish = finish.into();
        }
    }
    pub fn finish(mut self) -> Result<Value> {
        if self.gemini {
            if self.raw_finish.is_empty()
                && !truthy(&self.result["content"])
                && self.calls.is_empty()
            {
                bail!("OpenCode disconnected before completing the answer");
            }
        } else if !self.ended && self.raw_finish.is_empty() {
            bail!("OpenCode disconnected before completing the answer");
        }
        self.calls.retain(|call| truthy(&call["function"]["name"]));
        for call in &mut self.calls {
            call.as_object_mut().unwrap().remove("nativeGenerated");
        }
        let mapped = if self.gemini {
            match self.raw_finish.as_str() {
                "MAX_TOKENS" => "length",
                "SAFETY" | "RECITATION" | "BLOCKLIST" | "PROHIBITED_CONTENT" | "SPII" => {
                    "content_filter"
                }
                _ => "stop",
            }
        } else {
            match self.raw_finish.as_str() {
                "stop" => "stop",
                "tool_calls" => "tool_calls",
                "length" => "length",
                "content_filter" => "content_filter",
                _ => {
                    if self.calls.is_empty() {
                        "stop"
                    } else {
                        "tool_calls"
                    }
                }
            }
        };
        if mapped == "length" {
            self.calls.clear();
        }
        let finish = if self.gemini && mapped == "stop" && !self.calls.is_empty() {
            "tool_calls"
        } else {
            mapped
        };
        if self.gemini
            && self
                .parts
                .iter()
                .any(|part| truthy(&part["thoughtSignature"]) || truthy(&part["functionCall"]))
        {
            self.result["native"] =
                json!({"provider":"opencode-gemini","model":self.model,"parts":self.parts});
        } else if !self.gemini && truthy(&self.result["reasoning"]) && !self.calls.is_empty() {
            self.result["native"] = json!({"provider":self.provider,"model":self.model,"reasoning":self.result["reasoning"]});
        }
        self.result["toolCalls"] = json!(self.calls);
        self.result["finishReason"] = json!(finish);
        Ok(self.result)
    }
}
