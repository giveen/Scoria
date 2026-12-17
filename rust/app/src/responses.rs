//! OpenAI Responses transport, characterized against desktop/openai.js.
use crate::providers::ProviderConfig;
use anyhow::{Context, Result};
use reqwest::header::{HeaderMap, HeaderName, HeaderValue};
use serde_json::{Value, json};
use std::{
    collections::HashMap,
    fmt,
    future::Future,
    sync::{
        Mutex, OnceLock,
        atomic::{AtomicBool, Ordering},
    },
    time::Duration,
};

#[derive(Clone, Debug)]
pub struct ModelCatalogOptions {
    pub codex_url: String,
    pub account: Option<ChatGptCredentials>,
    pub timeout: Duration,
}
impl Default for ModelCatalogOptions {
    fn default() -> Self {
        Self {
            codex_url: "https://chatgpt.com/backend-api/codex".into(),
            account: None,
            timeout: Duration::from_secs(30),
        }
    }
}

#[derive(Clone)]
struct Catalog {
    etag: String,
    models: Vec<Value>,
}
static CATALOGS: OnceLock<Mutex<HashMap<String, Catalog>>> = OnceLock::new();

fn describe(provider: &str, entry: &Value) -> Value {
    let api = entry["slug"].as_str().unwrap_or("");
    let mut efforts = entry["supported_reasoning_levels"]
        .as_array()
        .map(|levels| {
            levels
                .iter()
                .filter_map(|level| level.as_str().or_else(|| level["effort"].as_str()))
                .filter(|level| !level.is_empty())
                .map(str::to_owned)
                .collect::<Vec<_>>()
        })
        .unwrap_or_default();
    if efforts.is_empty() {
        efforts = vec!["low".into(), "medium".into(), "high".into()];
    }
    let contains = |level: &str| efforts.iter().any(|value| value == level);
    let number = |field: &str| {
        entry[field]
            .as_u64()
            .or_else(|| {
                entry[field]
                    .as_str()
                    .and_then(|value| value.parse::<u64>().ok())
            })
            .filter(|value| *value > 0)
    };
    let default = entry["default_reasoning_level"]
        .as_str()
        .filter(|level| contains(level))
        .unwrap_or_else(|| {
            if contains("medium") {
                "medium"
            } else {
                &efforts[0]
            }
        });
    let fast = entry["service_tiers"].as_array().is_some_and(|tiers| {
        tiers.iter().any(|tier| {
            ["priority", "fast"]
                .contains(&tier.as_str().or_else(|| tier["id"].as_str()).unwrap_or(""))
        })
    }) || entry["additional_speed_tiers"]
        .as_array()
        .is_some_and(|tiers| tiers.iter().any(|tier| tier == "fast"));
    let mut model = json!({"id":format!("{provider}:{api}"),"provider":provider,"api":api,"name":entry["display_name"].as_str().filter(|name|!name.is_empty()).unwrap_or(api),"context":number("max_context_window").or_else(||number("context_window")).unwrap_or(272000),"output":number("max_output_tokens").or_else(||number("max_completion_tokens")).unwrap_or(0),"vision":entry["input_modalities"].as_array().is_none_or(|items|items.iter().any(|item|item=="image")),"efforts":efforts,"fast":fast,"defaultEffort":default});
    if contains("ultra") {
        let ultra = entry["multi_agent_reasoning_effort"]
            .as_str()
            .filter(|level| *level != "ultra" && contains(level))
            .unwrap_or_else(|| {
                if contains("max") {
                    "max"
                } else {
                    efforts
                        .iter()
                        .rev()
                        .find(|level| level.as_str() != "ultra")
                        .map(String::as_str)
                        .unwrap_or("medium")
                }
            });
        model["ultraEffort"] = json!(ultra);
    }
    model
}
fn by_name(id: &str) -> Value {
    let mut title = if let Some(rest) = id.strip_prefix("gpt") {
        format!("GPT{rest}")
    } else {
        id.into()
    };
    if !id.starts_with("ft:") {
        let mut capital = false;
        title = title
            .chars()
            .map(|c| {
                let next = if capital && c.is_ascii_lowercase() {
                    c.to_ascii_uppercase()
                } else {
                    c
                };
                capital = c == '-';
                next
            })
            .collect();
    } else {
        title = id.into();
    }
    describe("openai", &json!({"slug":id,"display_name":title}))
}
fn named_chat(id: &str) -> bool {
    let chat = id
        .strip_prefix("gpt-")
        .is_some_and(|rest| rest.starts_with(|c: char| c.is_ascii_digit()))
        || id
            .strip_prefix('o')
            .is_some_and(|rest| rest.starts_with(|c: char| c.is_ascii_digit()))
        || id.starts_with("chatgpt-")
        || id.starts_with("ft:");
    chat && ![
        "audio",
        "realtime",
        "image",
        "tts",
        "transcribe",
        "search",
        "embedding",
        "moderation",
        "instruct",
    ]
    .iter()
    .any(|other| id.contains(other))
}
fn priority(entry: &Value) -> f64 {
    entry["priority"].as_f64().unwrap_or(f64::INFINITY)
}

async fn json_response(
    mut response: reqwest::Response,
    timeout: Duration,
    cancel: &AtomicBool,
) -> Result<Value> {
    let status = response.status().as_u16();
    let mut bytes = Vec::new();
    loop {
        let chunk = wait(
            response.chunk(),
            timeout,
            cancel,
            "OpenAI model catalogue timed out",
        )
        .await?
        .map_err(|_| ResponsesError::new("network", 0, "network"))?;
        let Some(chunk) = chunk else {
            break;
        };
        if bytes.len() + chunk.len() > MAX_EVENT {
            return Err(ResponsesError::new(
                "OpenAI model catalogue exceeds 16 MiB",
                0,
                "protocol",
            )
            .into());
        }
        bytes.extend_from_slice(&chunk);
    }
    let value: Value = serde_json::from_slice(&bytes).map_err(|_| {
        ResponsesError::new("OpenAI sent an invalid model catalogue", 0, "protocol")
    })?;
    if !(200..300).contains(&status) {
        return Err(failure(status, &value).into());
    }
    Ok(value)
}

async fn catalog(
    client: &reqwest::Client,
    config: &ProviderConfig,
    options: &ModelCatalogOptions,
    cancel: &AtomicBool,
) -> Result<Vec<Value>> {
    use sha2::{Digest, Sha256};
    let mut auth = ResponsesOptions {
        account: options.account.clone(),
        ..ResponsesOptions::default()
    };
    auth.session.clear();
    let mut headers = headers(config, &auth)?;
    headers.insert("originator", HeaderValue::from_static("openghost"));
    let endpoint_config = ProviderConfig {
        base_url: options.codex_url.clone(),
        ..config.clone()
    };
    let responses = endpoint(&endpoint_config)?;
    let url = format!(
        "{}/models?client_version=99.0.0",
        responses.trim_end_matches("/responses")
    );
    let identity = if config.id == "chatgpt" {
        format!(
            "chatgpt {}",
            options
                .account
                .as_ref()
                .map(|account| account.account.as_str())
                .unwrap_or("")
        )
    } else {
        format!("key {}", config.api_key)
    };
    let key = format!(
        "{:x}",
        Sha256::digest(format!("{url}\n{identity}").as_bytes())
    );
    let had = CATALOGS
        .get_or_init(|| Mutex::new(HashMap::new()))
        .lock()
        .map_err(|_| anyhow::anyhow!("OpenAI model cache lock poisoned"))?
        .get(&key)
        .cloned();
    if let Some(had) = &had {
        headers.insert("if-none-match", HeaderValue::from_str(&had.etag)?);
    }
    let response = wait(
        client.get(url).headers(headers).send(),
        options.timeout,
        cancel,
        format!("OpenAI did not answer in {} s", options.timeout.as_secs()),
    )
    .await?
    .map_err(|_| ResponsesError::new("network", 0, "network"))?;
    if response.status().as_u16() == 304 {
        return had.map(|had| had.models).ok_or_else(|| {
            ResponsesError::new(
                "OpenAI returned 304 without a cached model catalogue",
                0,
                "protocol",
            )
            .into()
        });
    }
    let etag = response
        .headers()
        .get("etag")
        .and_then(|value| value.to_str().ok())
        .map(str::to_owned);
    let value = json_response(response, options.timeout, cancel).await?;
    let models = value["models"]
        .as_array()
        .context("OpenAI sent no list of models")?
        .clone();
    if let Some(etag) = etag {
        CATALOGS
            .get_or_init(|| Mutex::new(HashMap::new()))
            .lock()
            .map_err(|_| anyhow::anyhow!("OpenAI model cache lock poisoned"))?
            .insert(
                key,
                Catalog {
                    etag,
                    models: models.clone(),
                },
            );
    }
    Ok(models)
}

/// API-key entitlements intersect the richer Codex catalogue; inaccessible
/// catalogue metadata falls back to public chat names and explicit manual names.
pub fn models(
    config: &ProviderConfig,
    names: &[String],
    options: &ModelCatalogOptions,
    cancel: &AtomicBool,
) -> Result<Vec<Value>> {
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()?;
    runtime.block_on(async {
        let client = reqwest::Client::builder()
            .connect_timeout(options.timeout.min(Duration::from_secs(15)))
            .redirect(reqwest::redirect::Policy::none())
            .build()?;
        if config.id == "chatgpt" {
            let mut offered = catalog(&client, config, options, cancel).await?;
            offered.retain(|entry| {
                entry["slug"].as_str().is_some_and(|slug| !slug.is_empty())
                    && entry["visibility"] == "list"
            });
            offered.sort_by(|a, b| priority(a).total_cmp(&priority(b)));
            return Ok(offered
                .iter()
                .map(|entry| describe("chatgpt", entry))
                .collect());
        }
        let url = format!(
            "{}/models",
            endpoint(config)?.trim_end_matches("/responses")
        );
        let response = wait(
            client.get(url).bearer_auth(&config.api_key).send(),
            options.timeout,
            cancel,
            format!("OpenAI did not answer in {} s", options.timeout.as_secs()),
        )
        .await?
        .map_err(|_| ResponsesError::new("network", 0, "network"))?;
        let value = json_response(response, options.timeout, cancel).await?;
        let mut usable = Vec::<Value>::new();
        if let Some(items) = value.get("data").filter(|value| !value.is_null()) {
            for item in items
                .as_array()
                .context("OpenAI public model list is invalid")?
            {
                if let Some(id) = item["id"].as_str() {
                    if let Some(old) = usable.iter_mut().find(|old| old["id"].as_str() == Some(id))
                    {
                        *old = item.clone();
                    } else {
                        usable.push(item.clone());
                    }
                }
            }
        }
        let listed = match catalog(&client, config, options, cancel).await {
            Ok(listed) => listed,
            Err(_) if !cancel.load(Ordering::Acquire) => Vec::new(),
            Err(error) => return Err(error),
        };
        let mut rich = listed
            .iter()
            .filter(|entry| {
                entry["slug"].as_str().is_some_and(|slug| {
                    !slug.is_empty() && usable.iter().any(|model| model["id"] == slug)
                }) && entry["supported_in_api"] != false
            })
            .collect::<Vec<_>>();
        rich.sort_by(|a, b| {
            usize::from(a["visibility"] != "list")
                .cmp(&usize::from(b["visibility"] != "list"))
                .then_with(|| priority(a).total_cmp(&priority(b)))
        });
        let mut models = rich
            .into_iter()
            .map(|entry| describe("openai", entry))
            .collect::<Vec<_>>();
        let mut have = models
            .iter()
            .filter_map(|model| model["api"].as_str().map(str::to_owned))
            .collect::<std::collections::HashSet<_>>();
        for entry in &listed {
            if entry["supported_in_api"] == false
                && let Some(slug) = entry["slug"].as_str()
            {
                have.insert(slug.into());
            }
        }
        usable.retain(|item| {
            item["id"]
                .as_str()
                .is_some_and(|id| named_chat(id) && !have.contains(id))
        });
        usable.sort_by(|a, b| {
            b["created"]
                .as_f64()
                .unwrap_or(0.0)
                .total_cmp(&a["created"].as_f64().unwrap_or(0.0))
        });
        for item in usable {
            if let Some(id) = item["id"].as_str() {
                models.push(by_name(id));
                have.insert(id.into());
            }
        }
        for id in names {
            if have.insert(id.clone()) {
                models.push(by_name(id));
            }
        }
        Ok(models)
    })
}

const NO_VISION: &str = "[A picture was here, but the selected model can't see pictures]";
const MAX_EVENT: usize = 16 * 1024 * 1024;

#[derive(Clone, Default)]
pub struct ChatGptCredentials {
    pub access: String,
    pub account: String,
    pub residency: String,
}
impl fmt::Debug for ChatGptCredentials {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("ChatGptCredentials { [redacted] }")
    }
}
impl Drop for ChatGptCredentials {
    fn drop(&mut self) {
        zeroize::Zeroize::zeroize(&mut self.access);
    }
}

#[derive(Clone, Debug)]
pub struct ResponsesOptions {
    pub tools: Vec<Value>,
    pub max_tokens: Option<u32>,
    pub output_limit: Option<u32>,
    pub effort: String,
    pub ultra_effort: Option<String>,
    pub fast: bool,
    pub speed: String,
    pub session: String,
    pub vision: bool,
    pub account: Option<ChatGptCredentials>,
    pub begin_timeout: Option<Duration>,
    pub quiet_timeout: Option<Duration>,
}
impl Default for ResponsesOptions {
    fn default() -> Self {
        Self {
            tools: Vec::new(),
            max_tokens: None,
            output_limit: None,
            effort: String::new(),
            ultra_effort: None,
            fast: false,
            speed: String::new(),
            session: String::new(),
            vision: true,
            account: None,
            begin_timeout: None,
            quiet_timeout: None,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ResponsesError {
    pub message: String,
    pub status: u16,
    pub code: String,
    pub param: String,
    pub aborted: bool,
}
impl fmt::Display for ResponsesError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        if self.aborted {
            f.write_str("Request cancelled")
        } else {
            f.write_str(&self.message)
        }
    }
}
impl std::error::Error for ResponsesError {}
impl ResponsesError {
    fn new(message: impl Into<String>, status: u16, code: &str) -> Self {
        Self {
            message: message.into(),
            status,
            code: code.into(),
            param: String::new(),
            aborted: false,
        }
    }
    fn cancelled() -> Self {
        Self {
            message: String::new(),
            status: 0,
            code: String::new(),
            param: String::new(),
            aborted: true,
        }
    }
    pub fn metadata(&self) -> Value {
        json!({"message":self.message,"status":self.status,"code":self.code,"param":self.param,"aborted":self.aborted})
    }
}

fn text(content: &Value) -> String {
    if let Some(text) = content.as_str() {
        return text.into();
    }
    content
        .as_array()
        .map(|parts| {
            parts
                .iter()
                .filter(|part| {
                    ["text", "input_text", "output_text"]
                        .contains(&part["type"].as_str().unwrap_or(""))
                })
                .filter_map(|part| part["text"].as_str())
                .collect::<Vec<_>>()
                .join("\n")
        })
        .unwrap_or_default()
}

/// Converts existing chat history and native attachment records without reading
/// any paths or fetching remote images during conversion.
pub fn convert_messages(messages: &[Value], system: &str, vision: bool) -> Result<Value> {
    let mut instructions = Vec::new();
    if !system.is_empty() {
        instructions.push(system.to_owned());
    }
    let mut input = Vec::new();
    for message in messages {
        let role = message["role"]
            .as_str()
            .context("Conversation message has no role")?;
        let mut content = message
            .get("content")
            .filter(|value| !value.is_null())
            .cloned()
            .unwrap_or_else(|| message.get("text").cloned().unwrap_or(json!("")));
        if role == "user"
            && message["attachments"]
                .as_array()
                .is_some_and(|items| !items.is_empty())
        {
            let attachments: Vec<crate::attachments::Attachment> =
                serde_json::from_value(message["attachments"].clone())
                    .context("Invalid saved attachments")?;
            let written = message["text"]
                .as_str()
                .or_else(|| content.as_str())
                .unwrap_or("");
            content = crate::attachments::openai_content(
                written,
                &attachments,
                message["nativeAttachmentAgent"].as_bool().unwrap_or(false),
            );
        }
        if role == "user" {
            content = crate::skills::with_instructions(message, content);
        }
        match role {
            "system"|"developer"=>instructions.push(text(&content)),
            "tool"=>input.push(json!({"type":"function_call_output","call_id":message["tool_call_id"],"output":if content.is_null(){json!("")}else{content}})),
            "assistant" if message.pointer("/native/provider").and_then(Value::as_str)==Some("openai")=> {
                let items=message.pointer("/native/items").and_then(Value::as_array).context("Saved OpenAI native history has no items")?;
                input.extend(items.iter().cloned());
            },
            "assistant"=> {
                let content=text(&content);if !content.is_empty(){input.push(json!({"role":"assistant","content":[{"type":"output_text","text":content}]}));}
                if let Some(calls)=message["tool_calls"].as_array(){for call in calls {let function=&call["function"];let arguments=function["arguments"].as_str().filter(|value|!value.is_empty()).unwrap_or("{}");input.push(json!({"type":"function_call","call_id":call["id"],"name":function["name"],"arguments":arguments}));}}
            },
            "user"=> {
                let mut parts=Vec::new();if let Some(written)=content.as_str(){parts.push(json!({"type":"input_text","text":written}));}else if let Some(items)=content.as_array(){for part in items {match part["type"].as_str().unwrap_or("") {
                    "image_url"=>parts.push(if vision {json!({"type":"input_image","image_url":part["image_url"]["url"],"detail":"auto"})}else{json!({"type":"input_text","text":NO_VISION})}),
                    "input_image"=>parts.push(if vision {part.clone()}else{json!({"type":"input_text","text":NO_VISION})}),
                    "input_file"=>parts.push(part.clone()),
                    _=>parts.push(json!({"type":"input_text","text":part["text"].as_str().unwrap_or("")})),
                }}}
                input.push(json!({"role":"user","content":parts}));
            },
            _=>return Err(ResponsesError::new(format!("Unsupported conversation role {role}"),0,"invalid_request").into()),
        }
    }
    Ok(json!({"instructions":instructions.join("\n\n"),"input":input}))
}

pub fn build_request(
    config: &ProviderConfig,
    messages: &[Value],
    system: &str,
    options: &ResponsesOptions,
) -> Result<Value> {
    if config.model.trim().is_empty() {
        return Err(
            ResponsesError::new("Choose a model before sending", 0, "invalid_request").into(),
        );
    }
    let converted = convert_messages(messages, system, options.vision)?;
    let effort = if options.effort == "ultra" {
        options
            .ultra_effort
            .as_deref()
            .filter(|value| !value.is_empty())
            .unwrap_or("xhigh")
    } else if options.effort.is_empty() {
        "none"
    } else {
        &options.effort
    };
    let mut body = json!({"model":config.model,"instructions":converted["instructions"],"input":converted["input"],"store":false,"stream":true,"include":["reasoning.encrypted_content"],"reasoning":if effort=="none" {json!({"effort":"none"})}else{json!({"effort":effort,"summary":"auto"})}});
    if options.fast && ["standard", "fast"].contains(&options.speed.as_str()) {
        body["service_tier"] = json!(if options.speed == "fast" {
            "priority"
        } else {
            "default"
        });
    }
    if !options.tools.is_empty() {
        let tools=options.tools.iter().map(|tool|{let function=tool.get("function").unwrap_or(tool);json!({"type":"function","name":function["name"],"description":function["description"],"parameters":function["parameters"],"strict":false})}).collect::<Vec<_>>();
        body["tools"] = json!(tools);
        body["tool_choice"] = json!("auto");
        body["parallel_tool_calls"] = json!(true);
    }
    if !options.session.is_empty() {
        body["prompt_cache_key"] = json!(options.session);
    }
    if let Some(max) = options.max_tokens {
        if max == 0 {
            return Err(ResponsesError::new(
                "Maximum output tokens must be positive",
                0,
                "invalid_request",
            )
            .into());
        }
        body["max_output_tokens"] = json!(
            options
                .output_limit
                .filter(|limit| *limit > 0)
                .map(|limit| limit.min(max))
                .unwrap_or(max)
        );
    }
    Ok(body)
}

fn endpoint(config: &ProviderConfig) -> Result<String> {
    let base = if config.base_url.trim().is_empty() {
        if config.id == "chatgpt" {
            "https://chatgpt.com/backend-api/codex"
        } else {
            "https://api.openai.com/v1"
        }
    } else {
        config.base_url.trim().trim_end_matches('/')
    };
    let url = reqwest::Url::parse(base).context("Invalid OpenAI Responses address")?;
    if !["http", "https"].contains(&url.scheme())
        || url.host_str().is_none()
        || !url.username().is_empty()
        || url.password().is_some()
        || url.query().is_some()
        || url.fragment().is_some()
    {
        return Err(ResponsesError::new(
            "OpenAI address must be HTTP(S) without embedded credentials, query or fragment",
            0,
            "invalid_request",
        )
        .into());
    }
    Ok(if url.path().ends_with("/responses") {
        base.into()
    } else {
        format!("{base}/responses")
    })
}

fn headers(config: &ProviderConfig, options: &ResponsesOptions) -> Result<HeaderMap> {
    let mut headers = HeaderMap::new();
    let mut insert = |name: &'static str, value: &str| -> Result<()> {
        headers.insert(
            HeaderName::from_static(name),
            HeaderValue::from_str(value)
                .with_context(|| format!("Invalid OpenAI {name} header"))?,
        );
        Ok(())
    };
    insert("accept", "text/event-stream")?;
    insert("content-type", "application/json")?;
    if config.id == "chatgpt" {
        let account = options
            .account
            .as_ref()
            .filter(|account| !account.access.is_empty())
            .ok_or_else(|| {
                ResponsesError::new(
                    "ChatGPT requires an authenticated account; sign in before sending",
                    401,
                    "auth_required",
                )
            })?;
        insert("authorization", &format!("Bearer {}", account.access))?;
        insert("originator", "openghost")?;
        insert(
            "user-agent",
            &format!(
                "OpenGhost/{} ({}; {})",
                env!("CARGO_PKG_VERSION"),
                std::env::consts::OS,
                std::env::consts::ARCH
            ),
        )?;
        if !account.account.is_empty() {
            insert("chatgpt-account-id", &account.account)?;
        }
        if !account.residency.is_empty() {
            insert("x-openai-internal-codex-residency", &account.residency)?;
        }
        if !options.session.is_empty() {
            insert("session-id", &options.session)?;
        }
        if config
            .model
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || "._:/[]-".contains(c))
        {
            insert(
                "x-codex-routing-hint",
                &format!(
                    "model={}{}",
                    config.model,
                    if options.fast && options.speed == "fast" {
                        ";tier=priority"
                    } else {
                        ""
                    }
                ),
            )?;
        }
    } else {
        insert("authorization", &format!("Bearer {}", config.api_key))?;
    }
    Ok(headers)
}

fn failure(status: u16, body: &Value) -> ResponsesError {
    let detail = body
        .pointer("/error/message")
        .or_else(|| body.pointer("/detail/message"))
        .or_else(|| body.get("detail").filter(|value| value.is_string()))
        .or_else(|| body.get("message"))
        .and_then(Value::as_str)
        .filter(|value| !value.is_empty());
    let code = body
        .pointer("/error/code")
        .or_else(|| body.pointer("/error/type"))
        .or_else(|| body.pointer("/detail/code"))
        .and_then(Value::as_str)
        .unwrap_or("");
    let mut error = ResponsesError::new(
        detail
            .map(str::to_owned)
            .unwrap_or_else(|| format!("OpenAI returned error {status}")),
        status,
        code,
    );
    error.param = body
        .pointer("/error/param")
        .or_else(|| body.pointer("/detail/param"))
        .and_then(Value::as_str)
        .unwrap_or("")
        .into();
    error
}

fn omit_unsupported(body: &mut Value, error: &ResponsesError) -> bool {
    if error.status != 400
        || !["unsupported_parameter", "unknown_parameter"].contains(&error.code.as_str())
    {
        return false;
    }
    if error.param == "reasoning" && body.get("reasoning").is_some() {
        if let Some(body) = body.as_object_mut() {
            body.remove("reasoning");
            body.remove("include");
        }
        true
    } else if error.param == "reasoning.summary" && body.pointer("/reasoning/summary").is_some() {
        if let Some(reasoning) = body["reasoning"].as_object_mut() {
            reasoning.remove("summary");
        }
        true
    } else if (error.param == "include"
        || error
            .param
            .strip_prefix("include[")
            .and_then(|value| value.strip_suffix(']'))
            .is_some_and(|value| !value.is_empty() && value.bytes().all(|c| c.is_ascii_digit())))
        && body.get("include").is_some()
    {
        if let Some(body) = body.as_object_mut() {
            body.remove("include");
        }
        true
    } else {
        false
    }
}

async fn wait<T>(
    future: impl Future<Output = T>,
    timeout: Duration,
    cancel: &AtomicBool,
    message: impl Into<String>,
) -> Result<T> {
    if cancel.load(Ordering::Acquire) {
        return Err(ResponsesError::cancelled().into());
    }
    tokio::select! {
        result=tokio::time::timeout(timeout,future)=>result.map_err(|_|ResponsesError::new(message,0,"network").into()),
        _=async {loop {if cancel.load(Ordering::Acquire){return;}tokio::time::sleep(Duration::from_millis(20)).await;}}=>Err(ResponsesError::cancelled().into()),
    }
}

/// `on_event` receives the same content/reasoning/activity objects as Electron.
/// Cancellation drops in-flight network futures, including silent connections.
pub fn complete(
    config: &ProviderConfig,
    messages: &[Value],
    system: &str,
    options: &ResponsesOptions,
    mut on_event: impl FnMut(Value),
    cancel: &AtomicBool,
) -> Result<Value> {
    let mut body = build_request(config, messages, system, options)?;
    let url = endpoint(config)?;
    let headers = headers(config, options)?;
    let begin = options.begin_timeout.unwrap_or(Duration::from_secs(120));
    let quiet = options
        .quiet_timeout
        .unwrap_or(Duration::from_secs(if config.id == "chatgpt" {
            30
        } else {
            300
        }));
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()?;
    runtime.block_on(async {
        let client = reqwest::Client::builder()
            .connect_timeout(begin.min(Duration::from_secs(15)))
            .redirect(reqwest::redirect::Policy::none())
            .build()?;
        let mut response = loop {
            let response = wait(
                client
                    .post(&url)
                    .headers(headers.clone())
                    .json(&body)
                    .send(),
                begin,
                cancel,
                format!("OpenAI did not start answering in {} s", begin.as_secs()),
            )
            .await?
            .map_err(|_| ResponsesError::new("network", 0, "network"))?;
            if response.status().is_success() {
                break response;
            }
            let status = response.status().as_u16();
            let mut response = response;
            let mut bytes = Vec::new();
            while bytes.len() < 64 * 1024 {
                let chunk = wait(
                    response.chunk(),
                    quiet,
                    cancel,
                    "OpenAI error response timed out",
                )
                .await?
                .map_err(|_| ResponsesError::new("network", 0, "network"))?;
                let Some(chunk) = chunk else {
                    break;
                };
                let room = 64 * 1024 - bytes.len();
                bytes.extend(chunk.iter().take(room));
            }
            let value: Value = serde_json::from_slice(&bytes).unwrap_or(Value::Null);
            let error = failure(status, &value);
            if config.id == "chatgpt" || !omit_unsupported(&mut body, &error) {
                return Err(error.into());
            }
        };
        let rates = rate_limits(response.headers());
        let mut state = ResponseState::new(rates);
        let mut decoder = Decoder::default();
        loop {
            let chunk = wait(
                response.chunk(),
                quiet,
                cancel,
                format!(
                    "OpenAI sent nothing for {} s: the connection was lost",
                    quiet.as_secs()
                ),
            )
            .await?
            .map_err(|_| ResponsesError::new("network", 0, "network"))?;
            let mut apply = |event| {
                if cancel.load(Ordering::Acquire) {
                    return Err(ResponsesError::cancelled().into());
                }
                state.apply(event, &mut on_event)
            };
            match chunk {
                Some(chunk) => {
                    if decoder.feed(&chunk, &mut apply)? {
                        return Ok(state.result);
                    }
                }
                None => {
                    if decoder.finish(&mut apply)? {
                        return Ok(state.result);
                    }
                    return Err(ResponsesError::new(
                        "OpenAI disconnected before completing the answer",
                        0,
                        "network",
                    )
                    .into());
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
                return Err(ResponsesError::new(
                    "OpenAI stream event exceeds 16 MiB",
                    0,
                    "protocol",
                )
                .into());
            }
            if self.line(&line, apply)? {
                return Ok(true);
            }
            start = end + 1;
        }
        self.pending.drain(..start);
        if self.pending.len() > MAX_EVENT {
            return Err(
                ResponsesError::new("OpenAI stream event exceeds 16 MiB", 0, "protocol").into(),
            );
        }
        Ok(false)
    }
    fn line(&mut self, line: &str, apply: &mut impl FnMut(Value) -> Result<bool>) -> Result<bool> {
        if line.is_empty() {
            let data = std::mem::take(&mut self.data);
            if data.is_empty() || data == "[DONE]" {
                return Ok(false);
            }
            let event = serde_json::from_str(&data).map_err(|_| {
                ResponsesError::new("OpenAI sent an invalid stream event", 0, "protocol")
            })?;
            return apply(event);
        }
        if let Some(data) = line.strip_prefix("data:") {
            if !self.data.is_empty() {
                self.data.push('\n');
            }
            self.data.push_str(data.trim_start());
            if self.data.len() > MAX_EVENT {
                return Err(ResponsesError::new(
                    "OpenAI stream event exceeds 16 MiB",
                    0,
                    "protocol",
                )
                .into());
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

fn keep(item: &Value) -> Option<Value> {
    match item["type"].as_str()? {
        "reasoning" => {
            let mut kept = json!({"type":"reasoning","summary":item.get("summary").cloned().unwrap_or_else(||json!([]))});
            if let Some(encrypted) = item.get("encrypted_content") {
                kept["encrypted_content"] = encrypted.clone();
            }
            Some(kept)
        }
        "function_call" => Some(
            json!({"type":"function_call","call_id":item["call_id"],"name":item["name"],"arguments":item["arguments"].as_str().filter(|value|!value.is_empty()).unwrap_or("{}")}),
        ),
        "message" => Some(
            json!({"type":"message","role":item["role"].as_str().unwrap_or("assistant"),"content":item["content"].as_array().map(|parts|parts.iter().filter(|part|part["type"]=="output_text").map(|part|json!({"type":"output_text","text":part["text"]})).collect::<Vec<_>>()).unwrap_or_default()}),
        ),
        _ => None,
    }
}
struct ResponseState {
    result: Value,
    text_item: String,
}
impl ResponseState {
    fn new(rates: Option<Value>) -> Self {
        let mut result = json!({"content":"","reasoning":"","toolCalls":[],"finishReason":null,"usage":null,"native":{"provider":"openai","items":[]}});
        if let Some(rates) = rates {
            result["rateLimits"] = rates;
        }
        Self {
            result,
            text_item: String::new(),
        }
    }
    fn say(&mut self, key: &str, delta: &str, on_event: &mut impl FnMut(Value)) {
        let mut text = self.result[key].as_str().unwrap_or("").to_owned();
        text.push_str(delta);
        self.result[key] = json!(text);
        on_event(json!({"type":if key=="content"{"content"}else{"reasoning"},"delta":delta}));
    }
    fn apply(&mut self, event: Value, on_event: &mut impl FnMut(Value)) -> Result<bool> {
        let kind = event["type"].as_str().unwrap_or("");
        if (["response.output_item.added", "response.output_item.done"].contains(&kind)
            && ["function_call", "reasoning"]
                .contains(&event["item"]["type"].as_str().unwrap_or("")))
            || kind == "response.function_call_arguments.delta"
        {
            on_event(
                json!({"type":"activity","calling":kind=="response.function_call_arguments.delta"||event["item"]["type"]=="function_call"}),
            );
        }
        match kind {
            "response.output_text.delta" => {
                let item = event["item_id"].as_str().unwrap_or("");
                if !self.text_item.is_empty()
                    && item != self.text_item
                    && !self.result["content"].as_str().unwrap_or("").is_empty()
                {
                    self.say("content", "\n\n", on_event);
                }
                self.text_item = item.into();
                self.say("content", event["delta"].as_str().unwrap_or(""), on_event);
            }
            "response.reasoning_summary_text.delta" => {
                self.say("reasoning", event["delta"].as_str().unwrap_or(""), on_event)
            }
            "response.output_item.done" => {
                if let Some(item) = keep(&event["item"]) {
                    if item["type"] == "function_call" {
                        self.result["toolCalls"].as_array_mut().context("Invalid tool-call accumulator")?.push(json!({"id":item["call_id"],"type":"function","function":{"name":item["name"],"arguments":item["arguments"]}}));
                    }
                    self.result["native"]["items"]
                        .as_array_mut()
                        .context("Invalid native item accumulator")?
                        .push(item);
                }
            }
            "response.completed" | "response.incomplete" => {
                let response = &event["response"];
                if let Some(tier) = response["service_tier"].as_str() {
                    self.result["serviceTier"] = json!(tier);
                }
                let usage = &response["usage"];
                let n = |name: &str| usage[name].as_u64().unwrap_or(0);
                self.result["usage"] = json!({"prompt_tokens":n("input_tokens"),"completion_tokens":n("output_tokens"),"total_tokens":n("total_tokens"),"cached_tokens":usage["input_tokens_details"]["cached_tokens"].as_u64().unwrap_or(0),"written_tokens":usage["input_tokens_details"]["cache_write_tokens"].as_u64().unwrap_or(0)});
                self.result["finishReason"] =
                    json!(match response["incomplete_details"]["reason"].as_str() {
                        Some("max_output_tokens") => "length",
                        Some("content_filter") => "content_filter",
                        _ if self.result["toolCalls"]
                            .as_array()
                            .is_some_and(|calls| !calls.is_empty()) =>
                            "tool_calls",
                        _ => "stop",
                    });
                return Ok(true);
            }
            "response.failed" | "error" => {
                let nested = event
                    .pointer("/response/error")
                    .or_else(|| event.get("error"))
                    .filter(|value| !value.is_null());
                let problem = nested.unwrap_or(&event);
                let code = problem["code"]
                    .as_str()
                    .filter(|value| !value.is_empty())
                    .or_else(|| {
                        if nested.is_some() {
                            problem["type"].as_str()
                        } else {
                            None
                        }
                    })
                    .unwrap_or("");
                return Err(ResponsesError::new(
                    problem["message"]
                        .as_str()
                        .unwrap_or("OpenAI stopped the answer"),
                    problem["status"]
                        .as_u64()
                        .or_else(|| problem["status_code"].as_u64())
                        .and_then(|status| u16::try_from(status).ok())
                        .unwrap_or(0),
                    code,
                )
                .into());
            }
            _ => {}
        }
        Ok(false)
    }
}

pub fn rate_limits(headers: &HeaderMap) -> Option<Value> {
    let mut rates = serde_json::Map::new();
    for name in ["requests", "tokens"] {
        let numeric = |field: &str| {
            headers
                .get(format!("x-ratelimit-{field}-{name}"))
                .and_then(|value| value.to_str().ok())
                .and_then(|value| value.parse::<f64>().ok())
                .filter(|value| value.is_finite())
        };
        let Some(left) = numeric("remaining") else {
            continue;
        };
        let mut row = json!({"left":left,"limit":numeric("limit")});
        let reset = headers
            .get(format!("x-ratelimit-reset-{name}"))
            .and_then(|value| value.to_str().ok())
            .map(reset_seconds)
            .unwrap_or(0.0)
            .round();
        if reset > 0.0 {
            row["resetAfterSec"] = json!(reset);
        }
        rates.insert(name.into(), row);
    }
    if rates.is_empty() {
        None
    } else {
        Some(Value::Object(rates))
    }
}
fn reset_seconds(raw: &str) -> f64 {
    let raw = raw.trim();
    if let Ok(value) = raw.parse::<f64>()
        && value.is_finite()
        && value >= 0.0
    {
        return value;
    }
    let compact = raw.split_whitespace().collect::<String>();
    let mut total = 0.0;
    let mut number = String::new();
    let mut previous = -1;
    let mut valid = true;
    for c in compact.chars() {
        if c.is_ascii_digit() || c == '.' {
            number.push(c);
            continue;
        }
        let (rank, multiplier) = match c {
            'd' => (0, 86400.0),
            'h' => (1, 3600.0),
            'm' => (2, 60.0),
            's' => (3, 1.0),
            _ => {
                valid = false;
                break;
            }
        };
        if rank <= previous || number.is_empty() || (rank < 3 && number.contains('.')) {
            valid = false;
            break;
        }
        let Ok(value) = number.parse::<f64>() else {
            valid = false;
            break;
        };
        total += value * multiplier;
        number.clear();
        previous = rank;
    }
    if valid && number.is_empty() && previous >= 0 {
        return total;
    }
    chrono::DateTime::parse_from_rfc2822(raw)
        .or_else(|_| chrono::DateTime::parse_from_rfc3339(raw))
        .map(|at| {
            ((at.timestamp_millis() - chrono::Utc::now().timestamp_millis()) as f64 / 1000.0)
                .max(0.0)
        })
        .unwrap_or(0.0)
}
