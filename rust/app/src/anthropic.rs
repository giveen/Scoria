//! Native Anthropic Messages transport and catalogue, preserving desktop/anthropic.js.
use crate::providers::ProviderConfig;
use anyhow::{Context, Result};
use serde_json::{Value, json};
use std::{
    collections::{BTreeMap, HashSet},
    fmt,
    future::Future,
    sync::{
        Mutex, OnceLock,
        atomic::{AtomicBool, Ordering},
    },
    time::Duration,
};

const MAX_OUTPUT: u32 = 64000;
const MAX_EVENT: usize = 16 * 1024 * 1024;
const NO_VISION: &str = "[A picture was here, but the selected model can't see pictures]";
const FALLBACK_BETA: &str = "server-side-fallback-2026-07-01";
#[derive(Default)]
struct Refusals {
    fallbacks: HashSet<String>,
    quiet: HashSet<String>,
}
static REFUSALS: OnceLock<Mutex<Refusals>> = OnceLock::new();

#[derive(Clone, Debug)]
pub struct AnthropicOptions {
    pub tools: Vec<Value>,
    pub max_tokens: Option<u32>,
    pub output_limit: Option<u32>,
    pub thinking: String,
    pub effort: String,
    pub fast: bool,
    pub speed: String,
    pub fast_beta: String,
    pub vision: bool,
    pub once: bool,
    pub aside: bool,
    pub allow_fallbacks: bool,
    pub timeout: Duration,
}
impl Default for AnthropicOptions {
    fn default() -> Self {
        Self {
            tools: Vec::new(),
            max_tokens: None,
            output_limit: None,
            thinking: "none".into(),
            effort: "none".into(),
            fast: false,
            speed: String::new(),
            fast_beta: String::new(),
            vision: true,
            once: false,
            aside: false,
            allow_fallbacks: true,
            timeout: Duration::from_secs(600),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AnthropicError {
    pub message: String,
    pub status: u16,
    pub code: String,
    pub aborted: bool,
}
impl fmt::Display for AnthropicError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(if self.aborted {
            "Aborted"
        } else {
            &self.message
        })
    }
}
impl std::error::Error for AnthropicError {}
impl AnthropicError {
    fn new(message: impl Into<String>, status: u16, code: &str) -> Self {
        Self {
            message: message.into(),
            status,
            code: code.into(),
            aborted: false,
        }
    }
    fn protocol(message: &str) -> Self {
        Self::new(message, 0, "protocol")
    }
    fn cancelled() -> Self {
        Self {
            message: "Aborted".into(),
            status: 0,
            code: String::new(),
            aborted: true,
        }
    }
    pub fn metadata(&self) -> Value {
        json!({"message":self.message,"status":self.status,"code":self.code,"aborted":self.aborted})
    }
}

pub fn fast_capability(id: &str, now: chrono::DateTime<chrono::Utc>) -> Value {
    let version = id.strip_prefix("claude-opus-").and_then(|tail| {
        ["5-5", "5", "4-8"].into_iter().find(|version| {
            tail == *version
                || tail
                    .strip_prefix(&format!("{version}-"))
                    .is_some_and(|date| date.len() == 8 && date.bytes().all(|c| c.is_ascii_digit()))
        })
    });
    match version {
        Some("4-8") if now.timestamp() >= 1795996800 => json!({"fast":false}),
        Some(version) => {
            json!({"fast":true,"fastBeta":if version=="5-5"{""}else{"fast-mode-2026-02-01"}})
        }
        None => json!({"fast":false}),
    }
}
pub fn describe_model(model: &Value) -> Result<Value> {
    let id = model["id"]
        .as_str()
        .context("Anthropic model has no identifier")?;
    let caps = &model["capabilities"];
    let levels = ["low", "medium", "high", "xhigh", "max"]
        .into_iter()
        .filter(|level| caps["effort"][*level]["supported"] == true)
        .map(str::to_owned)
        .collect::<Vec<_>>();
    let quiet_refused = REFUSALS
        .get_or_init(|| Mutex::new(Refusals::default()))
        .lock()
        .map_err(|_| anyhow::anyhow!("Anthropic compatibility lock poisoned"))?
        .quiet
        .contains(id);
    let (thinking, efforts) = if caps["thinking"]["types"]["adaptive"]["supported"] == true {
        let mut efforts = if quiet_refused {
            Vec::new()
        } else {
            vec!["none".into()]
        };
        efforts.extend(if levels.is_empty() {
            vec!["high".into()]
        } else {
            levels
        });
        ("adaptive", efforts)
    } else if caps["thinking"]["types"]["enabled"]["supported"] == true {
        ("budget", vec!["none".into(), "low".into(), "high".into()])
    } else {
        ("none", vec!["none".into()])
    };
    let default = if efforts.iter().any(|effort| effort == "high") {
        "high"
    } else {
        efforts.last().map(String::as_str).unwrap_or("none")
    };
    let mut result = json!({"id":format!("anthropic:{id}"),"provider":"anthropic","api":id,"name":model["display_name"].as_str().filter(|name|!name.is_empty()).unwrap_or(id),"context":model["max_input_tokens"].as_u64().filter(|value|*value>0).unwrap_or(200000),"output":model["max_tokens"].as_u64().filter(|value|*value>0).unwrap_or(u64::from(MAX_OUTPUT)),"vision":caps["image_input"]["supported"]==true,"efforts":efforts,"defaultEffort":default,"thinking":thinking});
    if let (Some(result), Some(fast)) = (
        result.as_object_mut(),
        fast_capability(id, chrono::Utc::now()).as_object(),
    ) {
        result.extend(fast.clone());
    }
    Ok(result)
}

fn content_text(value: &Value) -> String {
    value.as_str().map(str::to_owned).unwrap_or_else(|| {
        value
            .as_array()
            .map(|parts| {
                parts
                    .iter()
                    .filter(|part| part["type"] == "text")
                    .filter_map(|part| part["text"].as_str())
                    .collect::<Vec<_>>()
                    .join("\n")
            })
            .unwrap_or_default()
    })
}
fn user_blocks(content: &Value, vision: bool) -> Vec<Value> {
    let blocks = if let Some(text) = content.as_str() {
        vec![json!({"type":"text","text":text})]
    } else {
        content.as_array().map(|parts|parts.iter().map(|part|{
        if part["type"]=="image_url" {let image=part.pointer("/image_url/url").and_then(Value::as_str).and_then(|url|url.strip_prefix("data:")).and_then(|url|url.split_once(";base64,"));match image {Some((mime,data)) if vision&&["image/jpeg","image/png","image/gif","image/webp"].contains(&mime)=>json!({"type":"image","source":{"type":"base64","media_type":mime,"data":data}}),_=>json!({"type":"text","text":NO_VISION})}}
        else {json!({"type":"text","text":part["text"].as_str().unwrap_or("")})}
    }).collect()).unwrap_or_default()
    };
    let kept = blocks
        .into_iter()
        .filter(|block| {
            block["type"] != "text"
                || block["text"]
                    .as_str()
                    .is_some_and(|text| !text.trim().is_empty())
        })
        .collect::<Vec<_>>();
    if kept.is_empty() {
        vec![json!({"type":"text","text":"…"})]
    } else {
        kept
    }
}
fn marked(mut blocks: Vec<Value>) -> Vec<Value> {
    if let Some(block) = blocks.iter_mut().rev().find(|block| {
        ["text", "image", "tool_use", "tool_result", "document"]
            .contains(&block["type"].as_str().unwrap_or(""))
            && (block["type"] != "text"
                || block["text"].as_str().is_some_and(|text| !text.is_empty()))
    }) {
        block["cache_control"] = json!({"type":"ephemeral"});
    }
    blocks
}
pub fn convert_messages(
    messages: &[Value],
    system: &str,
    vision: bool,
    once: bool,
) -> Result<Value> {
    let mut systems = Vec::new();
    if !system.is_empty() {
        systems.push(system.to_owned());
    }
    let mut history = Vec::<Value>::new();
    for message in messages {
        let role = message["role"]
            .as_str()
            .context("Conversation message has no role")?;
        let mut content = message
            .get("content")
            .filter(|value| !value.is_null())
            .cloned()
            .unwrap_or_else(|| message.get("text").cloned().unwrap_or(json!("")));
        if role == "system" {
            let text = content_text(&content);
            if !text.is_empty() {
                systems.push(text);
            }
            continue;
        }
        if role == "user"
            && message["attachments"]
                .as_array()
                .is_some_and(|items| !items.is_empty())
        {
            let attachments: Vec<crate::attachments::Attachment> =
                serde_json::from_value(message["attachments"].clone())
                    .context("Invalid saved attachments")?;
            content = crate::attachments::openai_content(
                message["text"]
                    .as_str()
                    .or_else(|| content.as_str())
                    .unwrap_or(""),
                &attachments,
                message["nativeAttachmentAgent"].as_bool().unwrap_or(false),
            );
        }
        if role == "user" {
            content = crate::skills::with_instructions(message, content);
        }
        let mut blocks = if role == "tool" {
            vec![
                json!({"type":"tool_result","tool_use_id":message["tool_call_id"],"content":if content.as_str()==Some("")||content.is_null(){json!("…")}else{content}}),
            ]
        } else if role != "assistant" {
            user_blocks(&content, vision)
        } else if message.pointer("/native/provider").and_then(Value::as_str) == Some("anthropic") {
            message
                .pointer("/native/content")
                .and_then(Value::as_array)
                .context("Saved Anthropic native history has no content")?
                .clone()
        } else {
            let text = content_text(&content);
            let mut blocks = if text.trim().is_empty() {
                Vec::new()
            } else {
                vec![json!({"type":"text","text":text})]
            };
            if let Some(calls) = message["tool_calls"].as_array() {
                for call in calls {
                    let input: Value = serde_json::from_str(
                        call["function"]["arguments"]
                            .as_str()
                            .filter(|text| !text.is_empty())
                            .unwrap_or("{}"),
                    )
                    .unwrap_or_else(|_| json!({}));
                    let input = if input.is_null() || input == false || input == 0 || input == "" {
                        json!({})
                    } else {
                        input
                    };
                    blocks.push(json!({"type":"tool_use","id":call["id"],"name":call["function"]["name"],"input":input}));
                }
            }
            blocks
        };
        if message["cache"] == true && !once {
            blocks = marked(blocks);
        }
        if blocks.is_empty() {
            continue;
        }
        let role = if role == "assistant" {
            "assistant"
        } else {
            "user"
        };
        if let Some(last) = history.last_mut().filter(|last| last["role"] == role) {
            last["content"]
                .as_array_mut()
                .context("Invalid Anthropic history")?
                .extend(blocks);
        } else {
            history.push(json!({"role":role,"content":blocks}));
        }
    }
    Ok(json!({"system":systems,"messages":history}))
}
pub fn build_request(
    config: &ProviderConfig,
    messages: &[Value],
    system: &str,
    options: &AnthropicOptions,
    quiet: bool,
) -> Result<Value> {
    if config.model.trim().is_empty() {
        return Err(
            AnthropicError::new("Choose a model before sending", 0, "invalid_request").into(),
        );
    }
    let converted = convert_messages(messages, system, options.vision, options.once)?;
    let max = options
        .max_tokens
        .filter(|v| *v > 0)
        .unwrap_or(MAX_OUTPUT)
        .min(
            options
                .output_limit
                .filter(|v| *v > 0)
                .unwrap_or(MAX_OUTPUT),
        );
    let mut body = json!({"model":config.model,"max_tokens":max,"messages":converted["messages"]});
    if options.thinking == "adaptive" {
        if options.effort == "none" && quiet {
            body["thinking"] = json!({"type":"disabled"});
        } else {
            body["thinking"] = json!({"type":"adaptive","display":"summarized"});
            body["output_config"] =
                json!({"effort":if options.effort=="none"{"low"}else{&options.effort}});
        }
    } else if options.thinking == "budget" {
        let budget = match options.effort.as_str() {
            "low" => 4096,
            "high" => 16000,
            _ => 0,
        };
        let budget = budget.min(max.saturating_sub(1024));
        if budget >= 1024 {
            body["thinking"] = json!({"type":"enabled","budget_tokens":budget});
        }
    }
    if options.fast && options.speed == "fast" {
        body["speed"] = json!("fast");
    }
    if let Some(system) = converted["system"]
        .as_array()
        .filter(|parts| !parts.is_empty())
    {
        body["system"] = Value::Array(
            system
                .iter()
                .enumerate()
                .map(|(index, text)| {
                    let mut block = json!({"type":"text","text":text});
                    if !options.once && (index == 0 || index + 1 == system.len()) {
                        block["cache_control"] = json!({"type":"ephemeral"});
                    }
                    block
                })
                .collect(),
        );
    }
    if !options.once && !options.aside {
        body["cache_control"] = json!({"type":"ephemeral"});
    }
    if !options.tools.is_empty() {
        body["tools"]=Value::Array(options.tools.iter().map(|tool|{let function=tool.get("function").unwrap_or(tool);json!({"name":function["name"],"description":function["description"],"input_schema":function["parameters"],"eager_input_streaming":true})}).collect());
    }
    Ok(body)
}

fn endpoint(config: &ProviderConfig, route: &str) -> Result<reqwest::Url> {
    let base = if config.base_url.trim().is_empty() {
        "https://api.anthropic.com"
    } else {
        config.base_url.trim().trim_end_matches('/')
    };
    let mut url = reqwest::Url::parse(base).context("Invalid Anthropic address")?;
    if !["http", "https"].contains(&url.scheme())
        || url.host_str().is_none()
        || !url.username().is_empty()
        || url.password().is_some()
        || url.query().is_some()
        || url.fragment().is_some()
    {
        return Err(AnthropicError::new(
            "Anthropic address must be HTTP(S) without credentials, query or fragment",
            0,
            "invalid_request",
        )
        .into());
    }
    let path = url
        .path()
        .trim_end_matches('/')
        .trim_end_matches("/messages");
    let prefix = if path.ends_with("/v1") {
        path.to_owned()
    } else {
        format!("{path}/v1")
    };
    url.set_path(&format!("{prefix}/{route}"));
    Ok(url)
}
async fn wait<T>(
    future: impl Future<Output = T>,
    timeout: Duration,
    cancel: &AtomicBool,
) -> Result<T> {
    if cancel.load(Ordering::Acquire) {
        return Err(AnthropicError::cancelled().into());
    }
    tokio::select! {result=tokio::time::timeout(timeout,future)=>result.map_err(|_|AnthropicError::new("network",0,"network").into()),_=async{loop{if cancel.load(Ordering::Acquire){return;}tokio::time::sleep(Duration::from_millis(20)).await;}}=>Err(AnthropicError::cancelled().into())}
}
fn problem(status: u16, body: &Value) -> AnthropicError {
    let detail = body
        .pointer("/error/message")
        .and_then(Value::as_str)
        .filter(|value| !value.is_empty())
        .map(str::to_owned)
        .unwrap_or_else(|| format!("Anthropic returned error {status}"));
    AnthropicError::new(
        detail,
        status,
        body.pointer("/error/type")
            .and_then(Value::as_str)
            .unwrap_or(""),
    )
}
async fn json_body(
    mut response: reqwest::Response,
    timeout: Duration,
    cancel: &AtomicBool,
) -> Result<Value> {
    let mut bytes = Vec::new();
    while let Some(chunk) = wait(response.chunk(), timeout, cancel)
        .await?
        .map_err(|_| AnthropicError::new("network", 0, "network"))?
    {
        if bytes.len() + chunk.len() > MAX_EVENT {
            return Err(AnthropicError::protocol("Anthropic response exceeds 16 MiB").into());
        }
        bytes.extend_from_slice(&chunk);
    }
    Ok(serde_json::from_slice(&bytes).unwrap_or(Value::Null))
}
fn unthought(messages: &mut [Value]) {
    for message in messages {
        if message["role"] == "assistant"
            && message.pointer("/native/provider").and_then(Value::as_str) == Some("anthropic")
            && let Some(blocks) = message
                .pointer_mut("/native/content")
                .and_then(Value::as_array_mut)
        {
            blocks.retain(|block| {
                !["thinking", "redacted_thinking"].contains(&block["type"].as_str().unwrap_or(""))
            });
        }
    }
}

pub fn complete(
    config: &ProviderConfig,
    messages: &[Value],
    system: &str,
    options: &AnthropicOptions,
    mut on_event: impl FnMut(Value),
    cancel: &AtomicBool,
) -> Result<Value> {
    let (mut fallbacks, mut quiet) = {
        let refuses = REFUSALS
            .get_or_init(|| Mutex::new(Refusals::default()))
            .lock()
            .map_err(|_| anyhow::anyhow!("Anthropic compatibility lock poisoned"))?;
        (
            options.allow_fallbacks && !options.once && !refuses.fallbacks.contains(&config.model),
            !refuses.quiet.contains(&config.model),
        )
    };
    let mut messages = messages.to_vec();
    let mut dropped = "";
    let mut unbound = false;
    let mut began = false;
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()?;
    runtime.block_on(async {
        let client = reqwest::Client::builder()
            .connect_timeout(options.timeout.min(Duration::from_secs(15)))
            .redirect(reqwest::redirect::Policy::none())
            .build()?;
        loop {
            let mut body = build_request(config, &messages, system, options, quiet)?;
            body["stream"] = json!(true);
            if fallbacks {
                body["fallbacks"] = json!("default");
            }
            let mut betas = Vec::new();
            if fallbacks {
                betas.push(FALLBACK_BETA);
            }
            if options.fast
                && options.speed == "fast"
                && !options.fast_beta.is_empty()
                && !betas.contains(&options.fast_beta.as_str())
            {
                betas.push(&options.fast_beta);
            }
            let mut request = client
                .post(endpoint(config, "messages")?)
                .header("x-api-key", &config.api_key)
                .header("anthropic-version", "2023-06-01")
                .header("Accept", "text/event-stream")
                .json(&body);
            if !betas.is_empty() {
                request = request.header("anthropic-beta", betas.join(","));
            }
            let response = wait(request.send(), options.timeout, cancel)
                .await?
                .map_err(|_| AnthropicError::new("network", 0, "network"))?;
            if !response.status().is_success() {
                let status = response.status().as_u16();
                let value = json_body(response, options.timeout, cancel).await?;
                let error = problem(status, &value);
                let detail = error.message.to_lowercase();
                if !began && !unbound && detail.contains("bound to a different conversation") {
                    unbound = true;
                    unthought(&mut messages);
                    continue;
                }
                let declined =
                    (400..500).contains(&status) && ![401, 403, 408, 409, 429].contains(&status);
                let fast = options.fast && options.speed == "fast";
                let extra = if began || !declined {
                    ""
                } else if fast {
                    if fallbacks
                        && detail.contains("fallback")
                        && !detail.contains("speed")
                        && !detail.contains("fast")
                    {
                        "fallbacks"
                    } else {
                        ""
                    }
                } else if fallbacks {
                    "fallbacks"
                } else if quiet && options.thinking == "adaptive" && options.effort == "none" {
                    "quiet"
                } else {
                    ""
                };
                match extra {
                    "fallbacks" => fallbacks = false,
                    "quiet" => quiet = false,
                    _ => return Err(error.into()),
                }
                dropped = extra;
                continue;
            }
            let mut response = response;
            let mut state = MessageState::default();
            let mut decoder = Decoder::default();
            loop {
                let chunk = wait(response.chunk(), options.timeout, cancel)
                    .await?
                    .map_err(|_| AnthropicError::new("network", 0, "network"))?;
                let mut apply = |event| {
                    began = true;
                    if cancel.load(Ordering::Acquire) {
                        return Err(AnthropicError::cancelled().into());
                    }
                    state.apply(event, &mut on_event)
                };
                let ended = match chunk {
                    Some(chunk) => decoder.feed(&chunk, &mut apply)?,
                    None => {
                        if !decoder.finish(&mut apply)? {
                            return Err(AnthropicError::new("network", 0, "network").into());
                        }
                        true
                    }
                };
                if ended {
                    let mut result = state.finish()?;
                    if !dropped.is_empty() {
                        let mut refuses = REFUSALS
                            .get_or_init(|| Mutex::new(Refusals::default()))
                            .lock()
                            .map_err(|_| {
                                anyhow::anyhow!("Anthropic compatibility lock poisoned")
                            })?;
                        if dropped == "quiet" {
                            refuses.quiet.insert(config.model.clone());
                            result["stale"] = json!(true);
                        } else {
                            refuses.fallbacks.insert(config.model.clone());
                        }
                    }
                    return Ok(result);
                }
            }
        }
    })
}

#[derive(Default)]
struct Decoder {
    pending: Vec<u8>,
    data: String,
}
impl Decoder {
    fn feed(
        &mut self,
        chunk: &[u8],
        apply: &mut impl FnMut(Value) -> Result<bool>,
    ) -> Result<bool> {
        self.pending.extend_from_slice(chunk);
        let mut start = 0;
        while let Some(end) = self.pending[start..].iter().position(|byte| *byte == b'\n') {
            let end = start + end;
            let line = String::from_utf8_lossy(
                self.pending[start..end]
                    .strip_suffix(b"\r")
                    .unwrap_or(&self.pending[start..end]),
            )
            .into_owned();
            if line.len() > MAX_EVENT {
                return Err(
                    AnthropicError::protocol("Anthropic stream event exceeds 16 MiB").into(),
                );
            }
            if self.line(&line, apply)? {
                return Ok(true);
            }
            start = end + 1;
        }
        self.pending.drain(..start);
        if self.pending.len() > MAX_EVENT {
            return Err(AnthropicError::protocol("Anthropic stream event exceeds 16 MiB").into());
        }
        Ok(false)
    }
    fn line(&mut self, line: &str, apply: &mut impl FnMut(Value) -> Result<bool>) -> Result<bool> {
        if line.is_empty() {
            let data = std::mem::take(&mut self.data);
            if data.is_empty() || data == "[DONE]" {
                return Ok(false);
            }
            let value = serde_json::from_str(&data)
                .map_err(|_| AnthropicError::protocol("Anthropic sent an invalid stream event"))?;
            return apply(value);
        }
        if let Some(data) = line.strip_prefix("data:") {
            if !self.data.is_empty() {
                self.data.push('\n');
            }
            self.data.push_str(data.trim_start());
            if self.data.len() > MAX_EVENT {
                return Err(
                    AnthropicError::protocol("Anthropic stream event exceeds 16 MiB").into(),
                );
            }
        }
        Ok(false)
    }
    fn finish(&mut self, apply: &mut impl FnMut(Value) -> Result<bool>) -> Result<bool> {
        if !self.pending.is_empty() {
            let line = String::from_utf8_lossy(&std::mem::take(&mut self.pending))
                .trim_end_matches('\r')
                .to_owned();
            if self.line(&line, apply)? {
                return Ok(true);
            }
        }
        self.line("", apply)
    }
}
#[derive(Default)]
struct MessageState {
    started: bool,
    blocks: BTreeMap<u64, Value>,
    inputs: BTreeMap<u64, String>,
    usage: Value,
    stop_reason: String,
    content: String,
    text_blocks: usize,
}
fn append(block: &mut Value, key: &str, delta: &str) {
    let value = block[key].as_str().unwrap_or("");
    block[key] = json!(format!("{value}{delta}"));
}
impl MessageState {
    fn apply(&mut self, event: Value, on_event: &mut impl FnMut(Value)) -> Result<bool> {
        let kind = event["type"].as_str().unwrap_or("");
        if kind == "error" {
            let problem = &event["error"];
            return Err(AnthropicError::new(
                problem["message"]
                    .as_str()
                    .unwrap_or("Anthropic stopped the answer"),
                0,
                problem["type"].as_str().unwrap_or(""),
            )
            .into());
        }
        let index = event["index"].as_u64().unwrap_or(0);
        if (kind == "content_block_start"
            && ["tool_use", "thinking", "redacted_thinking"]
                .contains(&event["content_block"]["type"].as_str().unwrap_or("")))
            || (kind == "content_block_delta"
                && ["input_json_delta", "thinking_delta", "signature_delta"]
                    .contains(&event["delta"]["type"].as_str().unwrap_or("")))
        {
            on_event(
                json!({"type":"activity","calling":event["content_block"]["type"]=="tool_use"||event["delta"]["type"]=="input_json_delta"}),
            );
        }
        match kind {
            "message_start" => {
                self.started = true;
                self.usage = event["message"]["usage"].clone();
                if let Some(content) = event["message"]["content"].as_array() {
                    self.blocks.extend(
                        content
                            .iter()
                            .enumerate()
                            .map(|(index, block)| (index as u64, block.clone())),
                    );
                }
            }
            "content_block_start" => {
                if !self.started {
                    return Err(AnthropicError::protocol(
                        "Anthropic content arrived before message_start",
                    )
                    .into());
                }
                let block = event["content_block"].clone();
                if block["type"] == "text" {
                    if self.text_blocks > 0 && !self.content.is_empty() {
                        self.content.push_str("\n\n");
                        on_event(json!({"type":"content","delta":"\n\n"}));
                    }
                    self.text_blocks += 1;
                }
                self.blocks.insert(index, block);
            }
            "content_block_delta" => {
                let block = self.blocks.get_mut(&index).ok_or_else(|| {
                    AnthropicError::protocol("Anthropic delta has no content block")
                })?;
                let delta = &event["delta"];
                match delta["type"].as_str().unwrap_or("") {
                    "text_delta" => {
                        let text = delta["text"].as_str().unwrap_or("");
                        append(block, "text", text);
                        self.content.push_str(text);
                        on_event(json!({"type":"content","delta":text}));
                    }
                    "thinking_delta" => {
                        let text = delta["thinking"].as_str().unwrap_or("");
                        append(block, "thinking", text);
                        on_event(json!({"type":"reasoning","delta":text}));
                    }
                    "signature_delta" => block["signature"] = delta["signature"].clone(),
                    "input_json_delta" => self
                        .inputs
                        .entry(index)
                        .or_default()
                        .push_str(delta["partial_json"].as_str().unwrap_or("")),
                    "citations_delta" => {
                        if !block["citations"].is_array() {
                            block["citations"] = json!([]);
                        }
                        block["citations"]
                            .as_array_mut()
                            .context("Invalid citation accumulator")?
                            .push(delta["citation"].clone());
                    }
                    _ => {}
                }
            }
            "message_delta" => {
                if let Some(reason) = event["delta"]["stop_reason"].as_str() {
                    self.stop_reason = reason.into();
                }
                if let Some(usage) = event["usage"].as_object() {
                    if !self.usage.is_object() {
                        self.usage = json!({});
                    }
                    self.usage["output_tokens"] =
                        usage.get("output_tokens").cloned().unwrap_or(Value::Null);
                    for key in [
                        "input_tokens",
                        "cache_creation_input_tokens",
                        "cache_read_input_tokens",
                        "server_tool_use",
                        "output_tokens_details",
                    ] {
                        if let Some(value) = usage.get(key).filter(|value| !value.is_null()) {
                            self.usage[key] = value.clone();
                        }
                    }
                }
            }
            "message_stop" => {
                if !self.started {
                    return Err(AnthropicError::protocol(
                        "Anthropic message_stop arrived before message_start",
                    )
                    .into());
                }
                return Ok(true);
            }
            _ => {}
        }
        Ok(false)
    }
    fn finish(mut self) -> Result<Value> {
        let truncated = ["max_tokens", "refusal"].contains(&self.stop_reason.as_str());
        let last_fallback = self
            .blocks
            .iter()
            .rev()
            .find(|(_, block)| block["type"] == "fallback")
            .map(|(index, _)| *index);
        for (index, input) in self.inputs {
            if let Some(block) = self.blocks.get_mut(&index) {
                let discarded =
                    last_fallback.is_some_and(|last| index < last && block["type"] != "text");
                if !discarded && !(truncated && block["type"] == "tool_use") {
                    block["input"] = serde_json::from_str(&input).map_err(|_| {
                        AnthropicError::protocol("Anthropic returned invalid tool-call JSON")
                    })?;
                }
            }
        }
        let blocks = self.blocks.into_values().collect::<Vec<_>>();
        let last = blocks.iter().rposition(|block| block["type"] == "fallback");
        let kept = blocks
            .into_iter()
            .enumerate()
            .filter(|(index, block)| {
                last.is_none_or(|last| *index > last || block["type"] == "text")
            })
            .map(|(_, block)| block)
            .filter(|block| {
                block["type"] != "fallback" && !(truncated && block["type"] == "tool_use")
            })
            .collect::<Vec<_>>();
        let reasoning = kept
            .iter()
            .filter(|block| block["type"] == "thinking")
            .filter_map(|block| block["thinking"].as_str())
            .collect::<Vec<_>>()
            .join("\n\n");
        let calls=kept.iter().filter(|block|block["type"]=="tool_use").map(|block|json!({"id":block["id"],"type":"function","function":{"name":block["name"],"arguments":block.get("input").filter(|v|!v.is_null()).cloned().unwrap_or_else(||json!({})).to_string()}})).collect::<Vec<_>>();
        let n = |name: &str| self.usage[name].as_u64().unwrap_or(0);
        let cached = n("cache_read_input_tokens");
        let written = n("cache_creation_input_tokens");
        let prompt = n("input_tokens") + cached + written;
        let completion = n("output_tokens");
        let finish = match self.stop_reason.as_str() {
            "end_turn" | "pause_turn" | "stop_sequence" | "" => "stop",
            "tool_use" => "tool_calls",
            "max_tokens" => "length",
            "refusal" => "content_filter",
            other => other,
        };
        let mut result = json!({"content":self.content,"reasoning":reasoning,"toolCalls":calls,"finishReason":finish,"usage":{"prompt_tokens":prompt,"completion_tokens":completion,"total_tokens":prompt+completion,"cached_tokens":cached,"written_tokens":written},"native":{"provider":"anthropic","content":kept}});
        if let Some(speed) = self.usage["speed"].as_str() {
            result["speed"] = json!(speed);
        }
        Ok(result)
    }
}

async fn get_json(
    client: &reqwest::Client,
    url: reqwest::Url,
    config: &ProviderConfig,
    cancel: &AtomicBool,
) -> Result<Value> {
    let response = wait(
        client
            .get(url)
            .header("x-api-key", &config.api_key)
            .header("anthropic-version", "2023-06-01")
            .send(),
        Duration::from_secs(30),
        cancel,
    )
    .await?
    .map_err(|_| AnthropicError::new("network", 0, "network"))?;
    let status = response.status().as_u16();
    let value = json_body(response, Duration::from_secs(30), cancel).await?;
    if !(200..300).contains(&status) {
        return Err(problem(status, &value).into());
    }
    Ok(value)
}
pub fn models(
    config: &ProviderConfig,
    names: &[String],
    cancel: &AtomicBool,
) -> Result<Vec<Value>> {
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()?;
    runtime.block_on(async {
        let client = reqwest::Client::builder()
            .connect_timeout(Duration::from_secs(15))
            .redirect(reqwest::redirect::Policy::none())
            .build()?;
        let mut all = Vec::new();
        let mut cursor: Option<String> = None;
        let mut seen = HashSet::new();
        for page in 0..100 {
            let mut url = endpoint(config, "models")?;
            url.query_pairs_mut().append_pair("limit", "1000");
            if let Some(cursor) = &cursor {
                url.query_pairs_mut().append_pair("after_id", cursor);
            }
            let value = get_json(&client, url, config, cancel).await?;
            let items = value["data"]
                .as_array()
                .context("Anthropic sent no list of models")?;
            all.extend(items.iter().cloned());
            if value["has_more"] != true {
                break;
            }
            let next = value["last_id"]
                .as_str()
                .or_else(|| items.last().and_then(|model| model["id"].as_str()))
                .context("Anthropic pagination has no cursor")?
                .to_owned();
            if !seen.insert(next.clone()) || page == 99 {
                return Err(AnthropicError::protocol(
                    "Anthropic model pagination repeated or exceeded its limit",
                )
                .into());
            }
            cursor = Some(next);
        }
        let released = |model: &Value| {
            model["created_at"]
                .as_str()
                .and_then(|date| chrono::DateTime::parse_from_rfc3339(date).ok())
                .map(|date| date.timestamp_millis())
                .unwrap_or(0)
        };
        all.sort_by_key(|model| std::cmp::Reverse(released(model)));
        let mut listed = all.iter().map(describe_model).collect::<Result<Vec<_>>>()?;
        let mut have = listed
            .iter()
            .filter_map(|model| model["api"].as_str().map(str::to_owned))
            .collect::<HashSet<_>>();
        for name in names {
            if !have.insert(name.clone()) {
                continue;
            }
            let mut url = endpoint(config, "models")?;
            url.path_segments_mut()
                .map_err(|_| AnthropicError::protocol("Invalid Anthropic model path"))?
                .push(name);
            let model = match get_json(&client, url, config, cancel).await {
                Ok(model) => model,
                Err(_) if !cancel.load(Ordering::Acquire) => json!({"id":name,"display_name":name}),
                Err(error) => return Err(error),
            };
            listed.push(describe_model(&model)?);
        }
        Ok(listed)
    })
}
pub fn account(config: &ProviderConfig, cancel: &AtomicBool) -> Result<Option<Value>> {
    if config.api_key.is_empty() {
        return Ok(None);
    }
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()?;
    runtime.block_on(async {
        let client = reqwest::Client::builder()
            .connect_timeout(Duration::from_secs(15))
            .redirect(reqwest::redirect::Policy::none())
            .build()?;
        let now = chrono::Utc::now();
        let mut url = endpoint(config, "organizations/costs_report")?;
        url.query_pairs_mut()
            .append_pair(
                "start_date",
                &(now - chrono::Duration::days(30))
                    .to_rfc3339_opts(chrono::SecondsFormat::Millis, true),
            )
            .append_pair(
                "end_date",
                &now.to_rfc3339_opts(chrono::SecondsFormat::Millis, true),
            );
        let value = match get_json(&client, url, config, cancel).await {
            Ok(value) => value,
            Err(_) if !cancel.load(Ordering::Acquire) => return Ok(None),
            Err(error) => return Err(error),
        };
        fn sum(value: &Value, spent: &mut f64) {
            match value {
                Value::Array(items) => {
                    for item in items {
                        sum(item, spent);
                    }
                }
                Value::Object(object) => {
                    // Object.entries visits array-index property names first,
                    // numerically, then other keys in insertion order.
                    let mut entries = object.iter().collect::<Vec<_>>();
                    entries.sort_by_key(|(key, _)| {
                        key.parse::<u32>()
                            .ok()
                            .filter(|index| *index < u32::MAX && index.to_string() == key.as_str())
                            .map(|index| (0, index))
                            .unwrap_or((1, 0))
                    });
                    for (key, value) in entries {
                        let key = key.to_lowercase();
                        if (key.contains("cost") || key.contains("amount")) && value.is_number() {
                            *spent += value
                                .as_f64()
                                .filter(|value| value.is_finite())
                                .unwrap_or(0.0);
                        } else {
                            sum(value, spent);
                        }
                    }
                }
                _ => {}
            }
        }
        // Preserve the original depth-first running sum; subtree aggregation
        // changes floating-point cancellation for credits and adjustments.
        let mut spent = 0.;
        sum(
            value
                .get("data")
                .filter(|data| !data.is_null())
                .unwrap_or(&value),
            &mut spent,
        );
        Ok(if spent > 0.0 {
            Some(json!({"spent30":spent}))
        } else {
            None
        })
    })
}
