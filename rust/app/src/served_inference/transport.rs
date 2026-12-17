use super::*;
use crate::{
    provider_catalog::CatalogueError,
    providers::{CompletionOptions, ProviderConfig, cancellable},
    served_catalog,
};
use anyhow::{Context, Result, ensure};
use std::{
    sync::atomic::{AtomicBool, Ordering},
    time::Duration,
};

const MAX_LINE: usize = 4 * 1024 * 1024;
const MAX_REPLY: usize = 64 * 1024 * 1024;
const MAX_CALLS: usize = 256;
fn failure(message: &str, status: u16, code: &str) -> anyhow::Error {
    CatalogueError {
        message: message.into(),
        status,
        code: code.into(),
    }
    .into()
}
fn network(message: &str) -> anyhow::Error {
    failure(message, 0, "network")
}
pub fn complete(
    config: &ProviderConfig,
    messages: &[Value],
    system: &str,
    options: &CompletionOptions,
    mut on_delta: impl FnMut(String),
    cancel: &AtomicBool,
) -> Result<Value> {
    ensure!(
        !config.model.trim().is_empty(),
        "Choose a model before sending"
    );
    let mut messages = messages.to_vec();
    if !system.is_empty() {
        messages.insert(0, json!({"role":"system","content":system}));
    }
    let mut request = json!({"provider":config.id,"address":config.base_url,"key":if config.id=="custom"{&config.api_key}else{&config.base_url},"model":config.model,"messages":messages,"tools":options.tools,"vision":options.vision.unwrap_or(config.id=="custom"),"effort":options.effort.as_deref().unwrap_or("auto"),"thinking":options.thinking.as_deref().unwrap_or("none"),"session":options.session});
    if let Some(window) = options.window {
        request["window"] = json!(window);
    }
    if let Some(max) = options.max_tokens {
        ensure!(max > 0, "Maximum output tokens must be positive");
        request["maxTokens"] = json!(max);
    }
    let result = stream(
        &request,
        |event| {
            if event["type"] == "content"
                && let Some(delta) = event["delta"].as_str()
            {
                on_delta(delta.into());
            }
        },
        cancel,
    )?;
    if result["stale"] == true
        && let Some(notify) = &options.served_stale
    {
        notify.notify();
    }
    Ok(result)
}
pub fn stream(request: &Value, on_event: impl FnMut(Value), cancel: &AtomicBool) -> Result<Value> {
    ensure!(!cancel.load(Ordering::Acquire), "Request cancelled");
    tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()?
        .block_on(run(request, on_event, cancel))
}
async fn read_body(
    response: &mut reqwest::Response,
    cancel: &AtomicBool,
    limit: usize,
) -> Result<Vec<u8>> {
    let mut bytes = Vec::new();
    while let Some(chunk) = cancellable(response.chunk(), cancel).await?? {
        ensure!(
            bytes.len().saturating_add(chunk.len()) <= limit,
            "Provider response exceeds its bounded body limit"
        );
        bytes.extend_from_slice(&chunk);
    }
    Ok(bytes)
}
async fn run(
    request: &Value,
    mut on_event: impl FnMut(Value),
    cancel: &AtomicBool,
) -> Result<Value> {
    let provider = request["provider"].as_str().unwrap_or("local");
    let mut where_ = served_catalog::place(
        provider,
        if provider == "custom" {
            request["address"].as_str().unwrap_or("")
        } else {
            request["key"].as_str().unwrap_or("")
        },
        request["key"].as_str().unwrap_or(""),
    )?;
    let kind = if where_.root.is_empty() {
        "service".into()
    } else {
        served_catalog::kind(&where_.root, cancel).await?
    };
    let ollama = kind == "ollama";
    let effort = request["effort"].as_str().unwrap_or("");
    let level = if request["thinking"] != "levels" || effort.is_empty() || effort == "auto" {
        ""
    } else if kind == "lmstudio" && effort == "none" {
        "off"
    } else {
        effort
    };
    let thinking = if ollama {
        request["thinking"] == "levels" && !effort.is_empty()
    } else {
        !level.is_empty()
    };
    // The original Ollama caller passes a boolean, so even think:false refusal
    // disables thinking generally; only the compatible API records quiet alone.
    let quiet = !ollama && thinking && effort == "none";
    let model = request["model"].as_str().unwrap_or("");
    let rejected = refused(&where_.id, model);
    let pictured = request["vision"] == true
        && request["messages"]
            .as_array()
            .into_iter()
            .flatten()
            .any(|message| {
                message["content"]
                    .as_array()
                    .is_some_and(|parts| parts.iter().any(|part| part["type"] == "image_url"))
            });
    let mut asked = Asked {
        tools: !rejected.tools
            && request["tools"]
                .as_array()
                .is_some_and(|tools| !tools.is_empty()),
        pictures: pictured && !rejected.pictures,
        thinking: thinking && !rejected.thinking && !(quiet && rejected.quiet),
    };
    // Match patient(): a new connection per request, twenty minutes of idle time,
    // no global deadline that cuts off a model's slow first-token prefill.
    let client = reqwest::Client::builder()
        .no_proxy()
        .redirect(reqwest::redirect::Policy::none())
        .connect_timeout(Duration::from_secs(1200))
        .read_timeout(Duration::from_secs(1200))
        .pool_max_idle_per_host(0)
        .http1_only()
        .build()?;
    let mut stale = false;
    let mut response = loop {
        let body = if ollama {
            ollama_body(request, asked)
        } else {
            build(
                &{
                    let mut request = request.clone();
                    request["vision"] = json!(asked.pictures);
                    request
                },
                asked.tools,
                if asked.thinking { level } else { "" },
            )
        };
        let mut response = None;
        let bases = if ollama {
            vec![where_.root.clone()]
        } else {
            where_.bases.clone()
        };
        for base in bases {
            let url = format!(
                "{base}{}",
                if ollama {
                    "/api/chat"
                } else {
                    "/chat/completions"
                }
            );
            crate::provider_catalog::validate_url(&reqwest::Url::parse(&url)?)?;
            let mut sent = client.post(&url).header("Connection", "close").json(&body);
            if !ollama {
                sent = sent.header("Accept", "text/event-stream");
                if !where_.token().is_empty() {
                    sent = sent.bearer_auth(where_.token());
                }
                if provider == "basalt" && truthy(&request["session"]) {
                    sent = sent
                        .header("x-session-id", string(&request["session"]))
                        .header("x-session-conversations", "1");
                }
            }
            let got = cancellable(sent.send(), cancel)
                .await?
                .map_err(|_| network("network"))?;
            let status = got.status().as_u16();
            response = Some(got);
            if ollama || !matches!(status, 404 | 405) {
                if !ollama {
                    served_catalog::remember_base(&where_.id, &base)?;
                    where_.bases.retain(|item| item != &base);
                    where_.bases.insert(0, base);
                }
                break;
            }
        }
        let mut response = response.context("No provider address was available")?;
        if response.status().is_success() {
            break response;
        }
        let status = response.status().as_u16();
        let bytes = read_body(&mut response, cancel, 64 * 1024).await?;
        let body = serde_json::from_slice::<Value>(&bytes).unwrap_or(Value::Null);
        let error = served_catalog::problem(&body, status);
        let message = error.message.to_ascii_lowercase();
        let turned = if status != 400 {
            None
        } else if asked.tools && (message.contains("tool") || message.contains("function")) {
            Some(Capability::Tools)
        } else if asked.pictures
            && ["image", "vision", "multimodal", "multi-modal"]
                .iter()
                .any(|word| message.contains(word))
        {
            Some(Capability::Pictures)
        } else if asked.thinking
            && ["think", "reason", "effort"]
                .iter()
                .any(|word| message.contains(word))
        {
            Some(if quiet {
                Capability::Quiet
            } else {
                Capability::Thinking
            })
        } else {
            None
        };
        let Some(turned) = turned else {
            return Err(error.into());
        };
        let mut refusal = Refused::default();
        match turned {
            Capability::Tools => {
                asked.tools = false;
                refusal.tools = true;
            }
            Capability::Pictures => {
                asked.pictures = false;
                refusal.pictures = true;
            }
            Capability::Thinking => {
                asked.thinking = false;
                refusal.thinking = true;
            }
            Capability::Quiet => {
                asked.thinking = false;
                refusal.quiet = true;
            }
        }
        record_refusal(&where_.id, model, refusal);
        stale = true;
    };
    if !ollama
        && response
            .headers()
            .get(reqwest::header::CONTENT_TYPE)
            .and_then(|v| v.to_str().ok())
            .is_some_and(|value| {
                value
                    .split(';')
                    .next()
                    .is_some_and(|value| value.trim().eq_ignore_ascii_case("application/json"))
            })
    {
        // Keep the native port's existing non-stream compatibility. The original
        // adapter is compared separately on its supported SSE/NDJSON protocols.
        let bytes = read_body(&mut response, cancel, MAX_REPLY).await?;
        let value: Value = serde_json::from_slice(&bytes).context("Invalid provider JSON reply")?;
        if truthy(&value["error"]) || value["type"] == "error" {
            return Err(served_catalog::problem(&value, 0).into());
        }
        let message = value.pointer("/choices/0/message").unwrap_or(&value);
        let mut result = Answer {
            content: message["content"].as_str().unwrap_or("").into(),
            reasoning: message["reasoning_content"]
                .as_str()
                .or_else(|| message["reasoning"].as_str())
                .unwrap_or("")
                .into(),
            calls: message["tool_calls"]
                .as_array()
                .cloned()
                .unwrap_or_default(),
            finish: value
                .pointer("/choices/0/finish_reason")
                .filter(|v| truthy(v))
                .cloned()
                .unwrap_or(json!("stop")),
            // Existing native JSON responses preserve their usage envelope,
            // including direct cached_tokens/written_tokens extensions. Source
            // SSE normalization below remains limited to its documented shape.
            usage: value.get("usage").cloned().unwrap_or(Value::Null),
        };
        for call in &mut result.calls {
            if call["function"]["arguments"].is_array() || call["function"]["arguments"].is_object()
            {
                call["function"]["arguments"] = json!(call["function"]["arguments"].to_string());
            }
        }
        if message.get("refusal").is_some_and(|value| !value.is_null()) {
            result.calls.clear();
        }
        if !result.reasoning.is_empty() {
            on_event(json!({"type":"reasoning","delta":result.reasoning}));
        }
        if !result.content.is_empty() {
            on_event(json!({"type":"content","delta":result.content}));
        }
        // Native JSON compatibility predates the Source SSE adapter. Retain its
        // exact string reason: the Source stream-only FINISH set must not erase
        // JSON-only provider reasons such as insufficient_system_resource.
        let finish = result.finish.as_str().unwrap_or("stop").to_owned();
        if matches!(finish.as_str(), "length" | "content_filter") {
            result.calls.clear();
        }
        let mut result = result.finished(stale)?;
        result["finishReason"] = json!(finish);
        return Ok(result);
    }
    let mut answer = Answer::default();
    let mut decoder = Lines::default();
    let mut ended = false;
    while !ended {
        let chunk = cancellable(response.chunk(), cancel)
            .await?
            .map_err(|_| network("network"))?;
        let Some(chunk) = chunk else {
            for line in decoder.finish() {
                ensure!(!cancel.load(Ordering::Acquire), "Request cancelled");
                ended = answer.line(&line, ollama, &mut on_event)? || ended;
            }
            break;
        };
        for line in decoder.feed(&chunk)? {
            ensure!(!cancel.load(Ordering::Acquire), "Request cancelled");
            if answer.line(&line, ollama, &mut on_event)? {
                ended = true;
                break;
            }
        }
    }
    ensure!(!cancel.load(Ordering::Acquire), "Request cancelled");
    if ollama && !ended {
        return Err(network("Ollama disconnected before completing the answer"));
    }
    if !ollama && !ended && !truthy(&answer.finish) {
        return Err(network(
            "The server disconnected before completing the answer",
        ));
    }
    answer.finished(stale)
}

#[derive(Default)]
struct Lines {
    pending: Vec<u8>,
}
impl Lines {
    fn feed(&mut self, bytes: &[u8]) -> Result<Vec<String>> {
        self.pending.extend_from_slice(bytes);
        let mut start = 0;
        let mut lines = Vec::new();
        while let Some(end) = self.pending[start..].iter().position(|c| *c == b'\n') {
            let end = start + end;
            ensure!(end - start <= MAX_LINE, "Provider stream line exceeds4MiB");
            let text = String::from_utf8_lossy(&self.pending[start..end]);
            let line = crate::js_value::trim(&text);
            if !line.is_empty() {
                lines.push(line.into());
            }
            start = end + 1;
        }
        self.pending.drain(..start);
        ensure!(
            self.pending.len() <= MAX_LINE,
            "Provider stream line exceeds4MiB"
        );
        Ok(lines)
    }
    fn finish(&mut self) -> Vec<String> {
        // Original TextDecoder never flushes an incomplete terminal codepoint.
        let mut at = 0;
        let tail = loop {
            match std::str::from_utf8(&self.pending[at..]) {
                Ok(_) => break self.pending.len(),
                Err(error) => {
                    if let Some(length) = error.error_len() {
                        at += error.valid_up_to() + length;
                    } else {
                        break at + error.valid_up_to();
                    }
                }
            }
        };
        let text = String::from_utf8_lossy(&self.pending[..tail]);
        let text = crate::js_value::trim(&text);
        if text.is_empty() {
            Vec::new()
        } else {
            vec![text.into()]
        }
    }
}
fn compatible_usage(value: &Value) -> Value {
    if !truthy(value) {
        return Value::Null;
    }
    let prompt = if truthy(&value["prompt_tokens"]) {
        value["prompt_tokens"].clone()
    } else {
        json!(0)
    };
    let completion = if truthy(&value["completion_tokens"]) {
        value["completion_tokens"].clone()
    } else {
        json!(0)
    };
    let total = if truthy(&value["total_tokens"]) {
        value["total_tokens"].clone()
    } else {
        number(numeric(Some(&prompt)).unwrap_or(0.) + numeric(Some(&completion)).unwrap_or(0.))
    };
    json!({"prompt_tokens":prompt,"completion_tokens":completion,"total_tokens":total,"cached_tokens":if truthy(&value["prompt_tokens_details"]["cached_tokens"]){value["prompt_tokens_details"]["cached_tokens"].clone()}else{json!(0)},"written_tokens":0})
}
#[derive(Default)]
struct Answer {
    content: String,
    reasoning: String,
    calls: Vec<Value>,
    finish: Value,
    usage: Value,
}
impl Answer {
    fn bounded(&self) -> Result<()> {
        ensure!(
            self.calls.len() <= MAX_CALLS,
            "Provider returned too many tool calls"
        );
        let mut total = self.content.len().saturating_add(self.reasoning.len());
        for call in &self.calls {
            for value in [
                &call["id"],
                &call["function"]["name"],
                &call["function"]["arguments"],
            ] {
                total = total.saturating_add(
                    value
                        .as_str()
                        .map_or_else(|| value.to_string().len(), str::len),
                );
            }
        }
        ensure!(
            total <= MAX_REPLY,
            "Provider answer and tool arguments exceed64MiB"
        );
        Ok(())
    }
    fn append(
        &mut self,
        delta: &str,
        reasoning: bool,
        on_event: &mut impl FnMut(Value),
    ) -> Result<()> {
        ensure!(
            self.content
                .len()
                .saturating_add(self.reasoning.len())
                .saturating_add(delta.len())
                <= MAX_REPLY,
            "Provider answer exceeds64MiB"
        );
        if delta.is_empty() {
            return Ok(());
        }
        if reasoning {
            self.reasoning.push_str(delta);
        } else {
            self.content.push_str(delta);
        }
        on_event(json!({"type":if reasoning{"reasoning"}else{"content"},"delta":delta}));
        Ok(())
    }
    fn line(&mut self, line: &str, ollama: bool, on_event: &mut impl FnMut(Value)) -> Result<bool> {
        let raw = if ollama {
            line
        } else {
            let Some(line) = line.strip_prefix("data:") else {
                return Ok(false);
            };
            crate::js_value::trim(line)
        };
        if !ollama && raw == "[DONE]" {
            return Ok(true);
        }
        let Ok(event) = serde_json::from_str::<Value>(raw) else {
            return Ok(false);
        };
        if truthy(&event["error"]) || (!ollama && event["type"] == "error") {
            if ollama {
                let error = if let Some(error) = event["error"].as_str() {
                    error.to_owned()
                } else if truthy(&event["error"]["message"]) {
                    string(&event["error"]["message"])
                } else {
                    "Ollama stopped the answer".into()
                };
                return Err(failure(&error, 500, ""));
            }
            return Err(served_catalog::problem(&event, 0).into());
        }
        if ollama {
            let message = &event["message"];
            if let Some(thought) = message["thinking"].as_str() {
                self.append(thought, true, on_event)?;
            }
            if let Some(delta) = message["content"].as_str() {
                self.append(delta, false, on_event)?;
            }
            for call in message["tool_calls"].as_array().into_iter().flatten() {
                if !truthy(&call["function"]["name"]) {
                    continue;
                }
                ensure!(
                    self.calls.len() < MAX_CALLS,
                    "Provider returned too many tool calls"
                );
                on_event(json!({"type":"activity","calling":true}));
                let args = &call["function"]["arguments"];
                self.calls.push(json!({"id":format!("call_{}_{}",uuid::Uuid::new_v4().simple(),self.calls.len()),"type":"function","function":{"name":call["function"]["name"],"arguments":if let Some(args)=args.as_str(){args.to_owned()}else{if truthy(args){args.clone()}else{json!({})}.to_string()}}}));
            }
            self.bounded()?;
            if truthy(&event["done"]) {
                if truthy(&event["done_reason"]) {
                    self.finish = event["done_reason"].clone();
                }
                let prompt = positive(event.get("prompt_eval_count")).unwrap_or(json!(0));
                let completion = positive(event.get("eval_count")).unwrap_or(json!(0));
                if truthy(&prompt) || truthy(&completion) {
                    self.usage = json!({"prompt_tokens":prompt,"completion_tokens":completion,"total_tokens":number(numeric(Some(&prompt)).unwrap_or(0.)+numeric(Some(&completion)).unwrap_or(0.)),"cached_tokens":0,"written_tokens":0});
                }
                return Ok(true);
            }
            return Ok(false);
        }
        if truthy(&event["usage"]) {
            self.usage = compatible_usage(&event["usage"]);
        }
        let Some(choice) = event.pointer("/choices/0") else {
            return Ok(false);
        };
        let delta = &choice["delta"];
        let thought = delta["reasoning_content"]
            .as_str()
            .filter(|s| !s.is_empty())
            .or_else(|| delta["reasoning"].as_str())
            .unwrap_or("");
        self.append(thought, true, on_event)?;
        if let Some(content) = delta["content"].as_str() {
            self.append(content, false, on_event)?;
        }
        for part in delta["tool_calls"].as_array().into_iter().flatten() {
            on_event(json!({"type":"activity","calling":true}));
            let last = self.calls.len().saturating_sub(1);
            let fresh = truthy(&part["id"])
                && !self.calls.is_empty()
                && truthy(&self.calls[last]["id"])
                && self.calls[last]["id"] != part["id"];
            let index = part
                .get("index")
                .and_then(Value::as_u64)
                .map(|i| i as usize)
                .unwrap_or(if fresh { self.calls.len() } else { last });
            ensure!(index < MAX_CALLS, "Provider tool call index is too large");
            while self.calls.len() <= index {
                self.calls
                    .push(json!({"id":"","type":"function","function":{"name":"","arguments":""}}));
            }
            let call = &mut self.calls[index];
            if truthy(&part["id"]) {
                call["id"] = part["id"].clone();
            }
            if truthy(&part["function"]["name"]) {
                let name = call["function"]["name"].as_str().unwrap_or("").to_owned()
                    + &string(&part["function"]["name"]);
                call["function"]["name"] = json!(name);
            }
            let given = &part["function"]["arguments"];
            if let Some(given) = given.as_str() {
                let previous = call["function"]["arguments"].as_str().unwrap_or("");
                ensure!(
                    previous.len().saturating_add(given.len()) <= MAX_REPLY,
                    "Provider tool arguments exceed64MiB"
                );
                call["function"]["arguments"] = json!(previous.to_owned() + given);
            } else if given.is_array() || given.is_object() {
                call["function"]["arguments"] = json!(given.to_string());
            }
        }
        self.bounded()?;
        if truthy(&choice["finish_reason"]) {
            self.finish = choice["finish_reason"].clone();
        }
        Ok(false)
    }
    fn finished(mut self, stale: bool) -> Result<Value> {
        self.bounded()?;
        self.calls.retain(|call| truthy(&call["function"]["name"]));
        if self.finish == "length" {
            self.calls.clear();
        }
        for (k, call) in self.calls.iter_mut().enumerate() {
            if !truthy(&call["id"]) {
                call["id"] = json!(format!("call_{}_{k}", uuid::Uuid::new_v4().simple()));
            }
        }
        if !matches!(
            self.finish.as_str(),
            Some("stop" | "tool_calls" | "length" | "content_filter")
        ) || (self.finish == "stop" && !self.calls.is_empty())
        {
            self.finish = json!(if self.calls.is_empty() {
                "stop"
            } else {
                "tool_calls"
            });
        }
        let mut result = json!({"content":self.content,"reasoning":self.reasoning,"toolCalls":self.calls,"finishReason":self.finish,"usage":self.usage});
        if stale {
            result["stale"] = json!(true);
        }
        Ok(result)
    }
}

#[cfg(test)]
mod tests;
