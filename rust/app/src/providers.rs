//! Real HTTP streaming transports. OAuth/CLI harnesses require their own adapters.
use anyhow::{Context, Result, bail};
use reqwest::blocking::{Client, Response};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::{
    collections::BTreeMap,
    future::Future,
    io::Read,
    sync::atomic::{AtomicBool, Ordering},
    time::Duration,
};

#[derive(Clone, Serialize, Deserialize, Default, PartialEq)]
pub struct ProviderConfig {
    pub id: String,
    pub name: String,
    pub base_url: String,
    #[serde(skip)]
    pub api_key: String,
    pub model: String,
    pub kind: String,
}

impl std::fmt::Debug for ProviderConfig {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ProviderConfig")
            .field("id", &self.id)
            .field("name", &self.name)
            .field("base_url", &self.base_url)
            .field("model", &self.model)
            .field("kind", &self.kind)
            .field("api_key", &"[redacted]")
            .finish()
    }
}

/// Structured provider failure used by automatic retry/resume decisions.
/// Display keeps the original error text so existing callers and tests see the
/// same message, while status/code/message remain available for classification.
#[derive(Debug, Clone)]
pub struct ProviderError {
    pub status: u16,
    pub code: String,
    pub message: String,
    detail: String,
}
impl ProviderError {
    pub fn new(
        status: u16,
        code: impl Into<String>,
        message: impl Into<String>,
        detail: impl Into<String>,
    ) -> Self {
        Self {
            status,
            code: code.into(),
            message: message.into(),
            detail: detail.into(),
        }
    }
}
impl std::fmt::Display for ProviderError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.detail)
    }
}
impl std::error::Error for ProviderError {}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct FailureInfo {
    pub status: u16,
    pub code: String,
    pub message: String,
}

const PERMANENT_CODES: [&str; 7] = [
    "insufficient_quota",
    "billing_error",
    "content_filter",
    "credit_balance_exhausted",
    "organization_spend_limit_exceeded",
    "project_spend_limit_exceeded",
    "organization_usage_limit_exceeded",
];
const TRANSIENT_STATUSES: [u16; 8] = [408, 409, 429, 500, 502, 503, 504, 529];
const TRANSIENT_CODES: [&str; 11] = [
    "server_error",
    "internal_server_error",
    "server_overloaded",
    "server_is_overloaded",
    "overloaded_error",
    "service_unavailable",
    "service_unavailable_error",
    "temporarily_unavailable",
    "rate_limit_exceeded",
    "rate_limit_error",
    "slow_down",
];
const OVERLOAD_MESSAGE: &str = "our servers are currently overloaded. please try again later.";
/// Source Providers.retry waits for one outage budget shared by replay and continuation.
pub const RETRY_WAITS_MS: [u64; 6] = [1000, 2000, 4000, 8000, 16000, 32000];

fn nonempty_text(value: Option<&Value>) -> Option<String> {
    value
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|text| !text.is_empty())
        .map(str::to_owned)
}

/// Extract status, code/type and message from Source-shaped provider error values.
/// Envelope types such as `error` and `response.failed` are not provider codes.
fn error_fields(value: &Value) -> (u16, String, String) {
    let mut status = value
        .get("status")
        .or_else(|| value.get("status_code"))
        .and_then(Value::as_u64)
        .unwrap_or(0) as u16;
    let mut code = String::new();
    let mut message = String::new();
    let candidates = [
        value.get("error"),
        value.pointer("/response/error"),
        value.get("response"),
        Some(value),
    ];
    for candidate in candidates.into_iter().flatten() {
        match candidate {
            Value::String(text) => {
                if message.is_empty() {
                    message = text.clone();
                }
            }
            Value::Object(map) => {
                if status == 0
                    && let Some(found) = map
                        .get("status")
                        .or_else(|| map.get("status_code"))
                        .and_then(Value::as_u64)
                {
                    status = found as u16;
                }
                if code.is_empty() {
                    if let Some(found) = nonempty_text(map.get("code")) {
                        code = found;
                    } else if let Some(found) = nonempty_text(map.get("type"))
                        && !matches!(
                            found.as_str(),
                            "error" | "response.failed" | "response.completed" | "response"
                        )
                    {
                        code = found;
                    }
                }
                if message.is_empty()
                    && let Some(found) = nonempty_text(map.get("message"))
                {
                    message = found;
                }
            }
            _ => {}
        }
    }
    (status, code, message)
}

fn http_error(status: u16, body: &Value) -> ProviderError {
    let (_, code, mut message) = error_fields(body);
    if message.is_empty() {
        message = "Provider rejected the request".to_owned();
    }
    ProviderError::new(
        status,
        code,
        message.clone(),
        format!("HTTP {status}: {message}"),
    )
}

fn stream_error(event: &Value) -> ProviderError {
    let (status, code, mut message) = error_fields(event);
    if message.is_empty() {
        message = "Provider rejected the request".to_owned();
    }
    ProviderError::new(
        status,
        code,
        message,
        format!(
            "Provider stream error: {}",
            event.get("error").unwrap_or(event)
        ),
    )
}

fn json_error(value: &Value) -> ProviderError {
    let error_value = value.get("error").cloned().unwrap_or_else(|| value.clone());
    let (status, code, mut message) = error_fields(value);
    if message.is_empty() {
        message = "Provider rejected the request".to_owned();
    }
    ProviderError::new(
        status,
        code,
        message,
        format!("Provider error: {error_value}"),
    )
}

fn chain_has_reqwest(error: &anyhow::Error) -> bool {
    error
        .chain()
        .any(|cause| cause.downcast_ref::<reqwest::Error>().is_some())
}

/// Classify an arbitrary provider error, including errors from adapters that
/// still report Source-shaped text or JSON in their message.
pub fn failure_info(error: &anyhow::Error) -> FailureInfo {
    if let Some(provider) = error
        .chain()
        .find_map(|cause| cause.downcast_ref::<ProviderError>())
    {
        return FailureInfo {
            status: provider.status,
            code: provider.code.to_ascii_lowercase(),
            message: provider.message.clone(),
        };
    }
    let text = error.to_string();
    let trimmed = text.trim();
    if trimmed.eq_ignore_ascii_case("request cancelled") || trimmed.eq_ignore_ascii_case("aborted")
    {
        return FailureInfo {
            status: 0,
            code: "cancelled".into(),
            message: trimmed.into(),
        };
    }
    if let Some(rest) = trimmed.strip_prefix("HTTP ")
        && let Some((status, message)) = rest.split_once(':')
        && let Ok(status) = status.trim().parse::<u16>()
    {
        return FailureInfo {
            status,
            code: String::new(),
            message: message.trim().to_owned(),
        };
    }
    for prefix in ["Provider stream error: ", "Provider error: "] {
        if let Some(rest) = trimmed.split(prefix).nth(1) {
            if let Ok(value) = serde_json::from_str::<Value>(rest.trim()) {
                let (status, code, mut message) = error_fields(&value);
                if message.is_empty() {
                    message = rest.trim().to_owned();
                }
                return FailureInfo {
                    status,
                    code: code.to_ascii_lowercase(),
                    message,
                };
            }
            return FailureInfo {
                status: 0,
                code: String::new(),
                message: rest.trim().to_owned(),
            };
        }
    }
    let lower = trimmed.to_ascii_lowercase();
    if lower.contains("invalid json in provider stream")
        || lower.contains("invalid utf-8")
        || lower.contains("provider stream event exceeds")
    {
        return FailureInfo {
            status: 0,
            code: "protocol".into(),
            message: trimmed.into(),
        };
    }
    if chain_has_reqwest(error)
        || lower.contains("provider disconnected while streaming")
        || lower.contains("disconnected before completing the answer")
        || lower.contains("error sending request")
        || lower.contains("connection refused")
        || lower.contains("connection reset")
        || lower.contains("unexpected eof")
        || lower.contains("timed out")
    {
        return FailureInfo {
            status: 0,
            code: "network".into(),
            message: trimmed.into(),
        };
    }
    FailureInfo {
        status: 0,
        code: String::new(),
        message: trimmed.into(),
    }
}

/// Source `Providers.transient`: whether waiting and continuing is safe.
pub fn is_transient_info(provider: &str, info: &FailureInfo) -> bool {
    let provider = provider.to_ascii_lowercase();
    let code = info.code.trim().to_ascii_lowercase();
    if matches!(
        code.as_str(),
        "cancelled" | "canceled" | "aborted" | "protocol"
    ) {
        return false;
    }
    if PERMANENT_CODES.contains(&code.as_str()) {
        return false;
    }
    if info.status >= 400 {
        if provider == "local" && info.status == 500 {
            return false;
        }
        return TRANSIENT_STATUSES.contains(&info.status);
    }
    if code == "network" {
        return true;
    }
    if provider == "local" {
        return false;
    }
    if TRANSIENT_CODES.contains(&code.as_str()) {
        return true;
    }
    let normalized = info
        .message
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .to_ascii_lowercase();
    code.is_empty()
        && matches!(provider.as_str(), "openai" | "chatgpt")
        && normalized == OVERLOAD_MESSAGE
}

pub fn transient_failure(config: &ProviderConfig, error: &anyhow::Error) -> bool {
    is_transient_info(&config.id, &failure_info(error))
}

fn credential_entry(provider: &str) -> Result<keyring::Entry> {
    if provider.is_empty()
        || provider.len() > 64
        || !provider
            .bytes()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == b'-')
    {
        bail!("Invalid provider credential identifier");
    }
    keyring::Entry::new("com.scoria.app", &format!("native-api-key/{provider}")).map_err(|error| {
        anyhow::anyhow!("The operating system credential store is unavailable: {error}")
    })
}

/// Saves a provider key only in the operating system credential store. An empty
/// key explicitly removes it. Callers update in-memory credentials only on success.
pub fn credential_set(provider: &str, key: &str) -> Result<()> {
    let entry = credential_entry(provider)?;
    if key.trim().is_empty() {
        match entry.delete_credential() {
            Ok(()) | Err(keyring::Error::NoEntry) => Ok(()),
            Err(error) => Err(anyhow::anyhow!(
                "Could not remove the provider credential: {error}"
            )),
        }
    } else {
        entry
            .set_password(key.trim())
            .map_err(|error| anyhow::anyhow!("Could not save the provider credential: {error}"))
    }
}

/// A missing key is distinct from an unavailable/locked credential store.
pub fn credential_get(provider: &str) -> Result<Option<String>> {
    match credential_entry(provider)?.get_password() {
        Ok(key) => Ok(Some(key)),
        Err(keyring::Error::NoEntry) => Ok(None),
        Err(error) => Err(anyhow::anyhow!(
            "Could not read the provider credential: {error}"
        )),
    }
}

fn endpoint(config: &ProviderConfig, suffix: &str) -> Result<String> {
    if ["chatgpt", "copilot", "antigravity"].contains(&config.id.as_str())
        || ["oauth", "acp", "copilot"].contains(&config.kind.as_str())
    {
        bail!(
            "{} requires its account/CLI adapter; API-key transport cannot impersonate it",
            config.name
        );
    }
    let mut url = reqwest::Url::parse(config.base_url.trim())
        .context("Provider address is not a valid URL")?;
    if !["http", "https"].contains(&url.scheme())
        || url.host_str().is_none()
        || !url.username().is_empty()
        || url.password().is_some()
    {
        bail!("Provider address must be an HTTP(S) URL without embedded credentials");
    }
    if url.query().is_some() || url.fragment().is_some() {
        bail!("Provider address cannot contain a query or fragment");
    }
    let path = url.path().trim_end_matches('/');
    if path.ends_with("/chat/completions")
        || path.ends_with("/messages")
        || path.ends_with("/models")
    {
        let prefix = path
            .rsplit_once('/')
            .map(|(prefix, _)| prefix)
            .unwrap_or("");
        let prefix = if path.ends_with("/chat/completions") {
            prefix.trim_end_matches("/chat")
        } else {
            prefix
        };
        url.set_path(&format!("{prefix}/{suffix}"));
    } else {
        let path = if path.is_empty() {
            "/v1".to_owned()
        } else {
            path.to_owned()
        };
        url.set_path(&format!("{path}/{suffix}"));
    }
    Ok(url.into())
}

/// Validate the same endpoint the transport will use, without sending a request.
fn uses_served_transport(config: &ProviderConfig) -> bool {
    matches!(config.id.as_str(), "local" | "custom" | "basalt")
        && !matches!(
            config.kind.as_str(),
            "responses" | "anthropic" | "oauth" | "acp" | "copilot"
        )
}
pub fn validate_api_config(config: &ProviderConfig) -> Result<()> {
    if uses_served_transport(config) {
        crate::served_catalog::place(&config.id, &config.base_url, &config.api_key)?;
        return Ok(());
    }
    let suffix = if config.id == "anthropic" || config.kind == "anthropic" {
        "messages"
    } else if config.kind == "responses" {
        "responses"
    } else {
        "chat/completions"
    };
    endpoint(config, suffix).map(|_| ())
}

fn client() -> Result<Client> {
    Client::builder()
        .connect_timeout(Duration::from_secs(15))
        .timeout(Duration::from_secs(300))
        .redirect(reqwest::redirect::Policy::none())
        .build()
        .context("Create provider HTTP client")
}

fn checked(response: Response) -> Result<Response> {
    if response.status().is_success() {
        return Ok(response);
    }
    let status = response.status();
    let mut bytes = Vec::new();
    response.take(16 * 1024).read_to_end(&mut bytes)?;
    let body: Value = serde_json::from_slice(&bytes).unwrap_or(Value::Null);
    Err(http_error(status.as_u16(), &body).into())
}

pub fn models(config: &ProviderConfig) -> Result<Vec<Value>> {
    let names = crate::model_catalog::hand(&config.model, "")["names"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(Value::as_str)
        .map(str::to_owned)
        .collect::<Vec<_>>();
    models_with_cancel(config, &names, &AtomicBool::new(false))
}
pub fn models_with_cancel(
    config: &ProviderConfig,
    names: &[String],
    cancel: &AtomicBool,
) -> Result<Vec<Value>> {
    if cancel.load(Ordering::Acquire) {
        bail!("Request cancelled");
    }
    if matches!(config.id.as_str(), "local" | "custom" | "basalt") && config.kind == "anthropic" {
        let mut config = config.clone();
        let place = crate::served_catalog::place(&config.id, &config.base_url, &config.api_key)?;
        config.base_url = place.bases[0].clone();
        return crate::anthropic::models(&config, names, cancel);
    }
    if matches!(config.id.as_str(), "local" | "custom" | "basalt") {
        return crate::served_catalog::models(config, cancel);
    }
    if matches!(config.id.as_str(), "anthropic" | "deepseek" | "openrouter") {
        return crate::provider_catalog::models(config, names, cancel);
    }
    if matches!(config.id.as_str(), "opencode" | "opencode-go") {
        return crate::opencode::models(config, cancel);
    }
    if config.id == "antigravity" {
        return crate::antigravity::models(config, cancel);
    }
    if config.id == "copilot" {
        return crate::copilot::models(config, cancel);
    }
    if config.id == "openai" {
        return crate::responses::models(
            config,
            names,
            &crate::responses::ModelCatalogOptions::default(),
            cancel,
        );
    }
    let mut request = client()?.get(endpoint(config, "models")?);
    if config.kind == "anthropic" || config.id == "anthropic" {
        request = request
            .header("x-api-key", &config.api_key)
            .header("anthropic-version", "2023-06-01");
    } else if !config.api_key.is_empty() {
        request = request.bearer_auth(&config.api_key);
    }
    let body: Value = checked(request.send().context("Reach provider model catalogue")?)?.json()?;
    let list = body
        .get("data")
        .or_else(|| body.get("models"))
        .and_then(Value::as_array)
        .context("Provider model catalogue has no model list")?;
    Ok(list.clone())
}

/// Content deltas arrive on the caller's worker thread. Async network futures are
/// dropped on cancellation, including stalled headers and stalled response bodies.
pub fn complete(
    config: &ProviderConfig,
    messages: &[Value],
    system: &str,
    on_delta: impl FnMut(String),
    cancel: &AtomicBool,
) -> Result<Value> {
    complete_with_options(
        config,
        messages,
        system,
        &CompletionOptions::default(),
        on_delta,
        cancel,
    )
}

#[derive(Clone, Debug, Default)]
pub struct CompletionOptions {
    /// Opaque chat session identifier, shared across tool turns and side requests.
    pub session: String,
    /// Advertised model protocol metadata; retain it when saving catalogue entries.
    pub route: Option<Value>,
    pub usage: Option<crate::usage::Usage>,
    pub usage_name: Option<String>,
    pub antigravity_context: Option<crate::antigravity::SessionContext>,
    pub antigravity_progress: Option<crate::antigravity::Progress>,
    pub copilot_session: Option<crate::copilot::Turn>,
    pub copilot_side_job: bool,
    pub tools: Vec<Value>,
    pub max_tokens: Option<u32>,
    pub effort: Option<String>,
    pub speed: Option<String>,
    pub ultra_effort: Option<String>,
    pub fast: bool,
    pub vision: Option<bool>,
    pub thinking: Option<String>,
    pub output_limit: Option<u32>,
    /// Resolved input context window, including the app-owned model override.
    pub window: Option<u64>,
    pub served_stale: Option<crate::served_inference::ModelsStale>,
    pub fast_beta: Option<String>,
    pub account: Option<crate::responses::ChatGptCredentials>,
}

pub fn complete_with_options(
    config: &ProviderConfig,
    messages: &[Value],
    system: &str,
    options: &CompletionOptions,
    on_delta: impl FnMut(String),
    cancel: &AtomicBool,
) -> Result<Value> {
    let mut result = complete_inner(config, messages, system, options, on_delta, cancel)?;
    if let Some(usage) = &options.usage
        && let Err(error) = usage.record_response(
            &config.id,
            &config.model,
            options.usage_name.as_deref().unwrap_or(""),
            &result,
        )
    {
        result["nativeUsageError"] = Value::String(error.to_string());
    }
    Ok(result)
}

fn complete_inner(
    config: &ProviderConfig,
    messages: &[Value],
    system: &str,
    options: &CompletionOptions,
    mut on_delta: impl FnMut(String),
    cancel: &AtomicBool,
) -> Result<Value> {
    if config.id == "antigravity" && options.copilot_side_job {
        return crate::antigravity::complete(config, messages, system, options, on_delta, cancel);
    }
    let messages = prepare_messages(messages)?;
    let messages = messages.as_slice();
    if matches!(config.id.as_str(), "opencode" | "opencode-go") {
        return crate::opencode::complete(config, messages, system, options, on_delta, cancel);
    }
    if config.id == "antigravity" {
        return crate::antigravity::complete(config, messages, system, options, on_delta, cancel);
    }
    if config.id == "copilot" {
        return crate::copilot::complete(config, messages, system, options, on_delta, cancel);
    }
    if config.id == "anthropic" {
        return crate::anthropic::complete(
            config,
            messages,
            system,
            &crate::anthropic::AnthropicOptions {
                tools: options.tools.clone(),
                max_tokens: options.max_tokens,
                effort: options.effort.clone().unwrap_or_else(|| "none".into()),
                thinking: options.thinking.clone().unwrap_or_else(|| "none".into()),
                output_limit: options.output_limit,
                fast: options.fast,
                speed: options.speed.clone().unwrap_or_default(),
                fast_beta: options.fast_beta.clone().unwrap_or_default(),
                vision: options.vision.unwrap_or(true),
                ..Default::default()
            },
            |event| {
                if event["type"] == "content"
                    && let Some(delta) = event["delta"].as_str()
                {
                    on_delta(delta.to_owned());
                }
            },
            cancel,
        );
    }
    if matches!(config.id.as_str(), "openai" | "chatgpt") || config.kind == "responses" {
        return crate::responses::complete(
            config,
            messages,
            system,
            &crate::responses::ResponsesOptions {
                tools: options.tools.clone(),
                max_tokens: options.max_tokens,
                output_limit: options.output_limit,
                effort: options.effort.clone().unwrap_or_default(),
                speed: options.speed.clone().unwrap_or_default(),
                ultra_effort: options.ultra_effort.clone(),
                fast: options.fast,
                vision: options.vision.unwrap_or(true),
                account: options.account.clone(),
                session: options.session.clone(),
                ..Default::default()
            },
            |event| {
                if event["type"] == "content"
                    && let Some(delta) = event["delta"].as_str()
                {
                    on_delta(delta.to_owned());
                }
            },
            cancel,
        );
    }
    if uses_served_transport(config) {
        return crate::served_inference::complete(
            config, messages, system, options, on_delta, cancel,
        );
    }
    if cancel.load(Ordering::Acquire) {
        bail!("Request cancelled");
    }
    if config.model.trim().is_empty() {
        bail!("Choose a model before sending");
    }
    let anthropic = config.kind == "anthropic" || config.id == "anthropic";
    let mut history = request_history(messages, anthropic)?;
    let mut body = if anthropic {
        history.retain(|entry| entry.get("role").and_then(Value::as_str) != Some("system"));
        json!({"model":config.model,"messages":history,"system":system,"max_tokens":8192,"stream":true})
    } else {
        if !system.is_empty() {
            history.insert(0, json!({"role":"system","content":system}));
        }
        json!({"model":config.model,"messages":history,"stream":true,"stream_options":{"include_usage":true}})
    };
    if !anthropic && let Some(effort) = &options.effort {
        body["reasoning_effort"] = json!(effort);
    }
    if let Some(max_tokens) = options.max_tokens {
        if max_tokens == 0 {
            bail!("Maximum output tokens must be positive");
        }
        body["max_tokens"] = json!(max_tokens);
    }
    if !options.tools.is_empty() {
        body["tools"] = if anthropic {
            Value::Array(options.tools.iter().map(|tool|{let function=tool.get("function").unwrap_or(tool);json!({"name":function["name"],"description":function["description"],"input_schema":function["parameters"]})}).collect())
        } else {
            json!(options.tools)
        };
    }
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()?;
    runtime.block_on(async {
    let client = reqwest::Client::builder().connect_timeout(Duration::from_secs(15))
        .timeout(Duration::from_secs(300)).redirect(reqwest::redirect::Policy::none()).build()?;
    let mut request = client
        .post(endpoint(
            config,
            if anthropic {
                "messages"
            } else {
                "chat/completions"
            },
        )?)
        .header("Accept", "text/event-stream")
        .json(&body);
    if anthropic {
        request = request
            .header("x-api-key", &config.api_key)
            .header("anthropic-version", "2023-06-01");
    } else if !config.api_key.is_empty() {
        request = request.bearer_auth(&config.api_key);
    }
    let mut response = cancellable(request.send(), cancel).await?.context("Reach model provider")?;
    if !response.status().is_success() {
        let status=response.status().as_u16();
        let mut bytes=Vec::new();
        while bytes.len()<16*1024 {
            let Some(chunk)=cancellable(response.chunk(),cancel).await?? else {break;};
            bytes.extend(chunk.iter().take(16*1024-bytes.len()));
        }
        let body:Value=serde_json::from_slice(&bytes).unwrap_or(Value::Null);
        return Err(http_error(status, &body).into());
    }
    let rates=match config.id.as_str(){
        "openrouter"=>crate::rate_limits::from_headers(response.headers(),crate::rate_limits::Style::OpenAi),
        "deepseek"=>crate::rate_limits::from_headers(response.headers(),crate::rate_limits::Style::DeepSeek),
        _=>None,
    };
    if response
        .headers()
        .get("content-type")
        .and_then(|v| v.to_str().ok())
        .is_some_and(|v| v.contains("application/json"))
    {
        let value: Value = cancellable(response.json(),cancel).await?.context("Read provider reply")?;
        if value.get("error").is_some() {
            return Err(json_error(&value).into());
        }
        if anthropic {
            let mut result=StreamResult::default();
            result.apply(&json!({"type":"message_start","message":{"usage":value["usage"]}}),true)?;
            for(index,block)in value["content"].as_array().context("Anthropic reply has no content blocks")?.iter().enumerate(){
                result.apply(&json!({"type":"content_block_start","index":index,"content_block":block}),true)?;
                if let Some(thinking)=block["thinking"].as_str(){result.reasoning.push_str(thinking);}
            }
            result.apply(&json!({"type":"message_delta","delta":{"stop_reason":value["stop_reason"]}}),true)?;
            let result=result.finish()?;
            on_delta(result["content"].as_str().unwrap_or_default().into());
            return Ok(result);
        }
        let message = value
            .pointer("/choices/0/message")
            .cloned()
            .unwrap_or_else(|| value.clone());
        let content = message.get("content").and_then(Value::as_str).unwrap_or("");
        on_delta(content.to_owned());
        let finish=value.pointer("/choices/0/finish_reason").and_then(Value::as_str).unwrap_or("stop");
        let calls=if matches!(finish,"length"|"content_filter")||message.get("refusal").is_some_and(|v|!v.is_null()) {json!([])} else {message.get("tool_calls").cloned().unwrap_or_else(||json!([]))};
        let mut result=json!({"content":content,"reasoning":message.get("reasoning_content").and_then(Value::as_str).unwrap_or(""),"toolCalls":calls,"finishReason":finish,"usage":value.get("usage").cloned().unwrap_or(Value::Null)});
        if let Some(rates)=rates {result["rateLimits"]=rates;}
        return Ok(result);
    }
    let mut result = StreamResult::default();
    let mut decoder=EventDecoder::default();
    let mut apply=|event:Value| {
        if cancel.load(Ordering::Acquire) {bail!("Request cancelled");}
        if event.get("error").is_some()
            || event.get("type").and_then(Value::as_str) == Some("error")
            || event.get("type").and_then(Value::as_str) == Some("response.failed")
        {
            return Err(stream_error(&event).into());
        }
        let before = result.content.len();
        result.apply(&event, anthropic)?;
        if result.content.len() > before {
            on_delta(result.content[before..].to_owned());
        }
        Ok(())
    };
    while !decoder.finished {
        let chunk=cancellable(response.chunk(),cancel).await?.context("Provider disconnected while streaming")?;
        match chunk {
            Some(chunk)=>decoder.feed(&chunk,&mut apply)?,
            None=> {decoder.finish(&mut apply)?;break;},
        }
    }
    if cancel.load(Ordering::Acquire) {bail!("Request cancelled");}
    if decoder.finished && result.finish_reason.is_none() {result.finish_reason=Some("stop".into());}
    let mut result=result.finish()?;
    if let Some(rates)=rates {result["rateLimits"]=rates;}
    Ok(result)
    })
}

/// Saved Electron attachment cards are only display metadata; their payload
/// already lives in content. Native payloads are materialized from cached bytes,
/// never by reopening a path. Serialized content blocks remain authoritative.
pub(crate) fn prepared_content(message: &Value) -> Result<Value> {
    let content = message
        .get("content")
        .filter(|value| !value.is_null())
        .cloned()
        .unwrap_or_else(|| message.get("text").cloned().unwrap_or(json!("")));
    if message["role"] != "user" || content.is_array() {
        return Ok(content);
    }
    let Some(items) = message["attachments"]
        .as_array()
        .filter(|items| !items.is_empty())
    else {
        return Ok(content);
    };
    if !items.iter().any(|item| item.get("payload").is_some()) {
        return Ok(content);
    }
    if let (Some(saved), Some(written)) = (content.as_str(), message["text"].as_str())
        && saved != written
    {
        return Ok(content);
    }
    let attachments: Vec<crate::attachments::Attachment> =
        serde_json::from_value(message["attachments"].clone())
            .context("Invalid saved attachments")?;
    let text = message["text"]
        .as_str()
        .or_else(|| content.as_str())
        .unwrap_or("");
    Ok(crate::attachments::openai_content(
        text,
        &attachments,
        message["nativeAttachmentAgent"].as_bool().unwrap_or(false),
    ))
}
pub(crate) fn prepared_message(message: &Value) -> Result<Value> {
    let mut prepared = message.clone();
    if message["role"] == "user" {
        prepared["content"] = prepared_content(message)?;
        if let Some(object) = prepared.as_object_mut() {
            object.remove("attachments");
            object.remove("nativeAttachmentAgent");
        }
    }
    Ok(prepared)
}
fn prepare_messages(messages: &[Value]) -> Result<Vec<Value>> {
    messages.iter().map(prepared_message).collect()
}

fn request_history(messages: &[Value], anthropic: bool) -> Result<Vec<Value>> {
    let mut out = Vec::new();
    for message in messages {
        let role = message["role"]
            .as_str()
            .context("Conversation message has no role")?;
        if anthropic && role == "system" {
            continue;
        }
        let mut content = prepared_content(message)?;
        if role == "user" && anthropic {
            content = crate::attachments::anthropic_wire_content(content);
        }
        if role == "user" {
            content = crate::skills::with_instructions(message, content);
        }
        if anthropic {
            if role == "tool" {
                out.push(json!({"role":"user","content":[{"type":"tool_result","tool_use_id":message["tool_call_id"],"content":content}]}));
            } else if role == "assistant"
                && message.pointer("/native/provider").and_then(Value::as_str) == Some("anthropic")
            {
                out.push(json!({"role":role,"content":message["native"]["content"]}));
            } else {
                if role == "assistant"
                    && let Some(calls) = message["tool_calls"].as_array()
                {
                    let mut blocks = if let Some(text) = content.as_str() {
                        if text.is_empty() {
                            Vec::new()
                        } else {
                            vec![json!({"type":"text","text":text})]
                        }
                    } else {
                        content.as_array().cloned().unwrap_or_default()
                    };
                    for call in calls {
                        let function = &call["function"];
                        let input = serde_json::from_str::<Value>(
                            function["arguments"].as_str().unwrap_or("{}"),
                        )
                        .context("Saved tool arguments are not valid JSON")?;
                        blocks.push(json!({"type":"tool_use","id":call["id"],"name":function["name"],"input":input}));
                    }
                    out.push(json!({"role":role,"content":blocks}));
                } else {
                    out.push(json!({"role":role,"content":content}));
                }
            }
        } else {
            let mut entry = json!({"role":role,"content":content});
            for key in [
                "name",
                "tool_call_id",
                "tool_calls",
                "reasoning_content",
                "refusal",
                "function_call",
                "audio",
            ] {
                if let Some(value) = message.get(key) {
                    entry[key] = value.clone();
                }
            }
            out.push(entry);
        }
    }
    Ok(out)
}

pub(crate) async fn cancellable<T>(
    future: impl Future<Output = T>,
    cancel: &AtomicBool,
) -> Result<T> {
    tokio::select! {
        result=future=>Ok(result),
        _=async {
            loop {
                if cancel.load(Ordering::Acquire) {return;}
                tokio::time::sleep(Duration::from_millis(20)).await;
            }
        }=>bail!("Request cancelled"),
    }
}

#[derive(Default)]
struct EventDecoder {
    pending: Vec<u8>,
    data: String,
    finished: bool,
}

impl EventDecoder {
    fn feed(&mut self, chunk: &[u8], apply: &mut impl FnMut(Value) -> Result<()>) -> Result<()> {
        self.pending.extend_from_slice(chunk);
        let mut start = 0;
        while let Some(end) = self.pending[start..].iter().position(|byte| *byte == b'\n') {
            let end = start + end;
            let raw = self.pending[start..end]
                .strip_suffix(b"\r")
                .unwrap_or(&self.pending[start..end]);
            if raw.len() > 4 * 1024 * 1024 {
                bail!("Provider stream event exceeds 4 MiB");
            }
            let line = std::str::from_utf8(raw)
                .context("Invalid UTF-8 in provider stream")?
                .to_owned();
            self.line(&line, apply)?;
            start = end + 1;
            if self.finished {
                break;
            }
        }
        self.pending.drain(..start);
        if self.pending.len() > 4 * 1024 * 1024 {
            bail!("Provider stream event exceeds 4 MiB");
        }
        Ok(())
    }
    fn line(&mut self, line: &str, apply: &mut impl FnMut(Value) -> Result<()>) -> Result<()> {
        if line.is_empty() {
            if self.data == "[DONE]" {
                self.finished = true;
                self.data.clear();
            } else if !self.data.is_empty() {
                let event: Value =
                    serde_json::from_str(&self.data).context("Invalid JSON in provider stream")?;
                self.finished = event["type"] == "message_stop";
                apply(event)?;
                self.data.clear();
            }
        } else if let Some(value) = line.strip_prefix("data:") {
            if !self.data.is_empty() {
                self.data.push('\n');
            }
            self.data.push_str(value.strip_prefix(' ').unwrap_or(value));
            if self.data.len() > 4 * 1024 * 1024 {
                bail!("Provider stream event exceeds 4 MiB");
            }
        }
        Ok(())
    }
    fn finish(&mut self, apply: &mut impl FnMut(Value) -> Result<()>) -> Result<()> {
        if !self.pending.is_empty() {
            let line = String::from_utf8(std::mem::take(&mut self.pending))
                .context("Invalid UTF-8 in final provider event")?;
            self.line(line.trim_end_matches('\r'), apply)?;
        }
        self.line("", apply)
    }
}

#[derive(Default)]
struct StreamResult {
    content: String,
    reasoning: String,
    calls: BTreeMap<usize, Value>,
    finish_reason: Option<String>,
    usage: Value,
    native: BTreeMap<usize, Value>,
    text_blocks: usize,
}

impl StreamResult {
    fn apply(&mut self, event: &Value, anthropic: bool) -> Result<()> {
        if event.get("error").is_some()
            || event.get("type").and_then(Value::as_str) == Some("error")
        {
            bail!(
                "Provider stream error: {}",
                event.get("error").unwrap_or(event)
            );
        }
        if anthropic {
            return self.anthropic(event);
        }
        if let Some(usage) = event.get("usage").filter(|v| !v.is_null()) {
            self.usage = usage.clone();
        }
        let Some(choice) = event.pointer("/choices/0") else {
            return Ok(());
        };
        let delta = choice.get("delta").unwrap_or(&Value::Null);
        if let Some(content) = delta.get("content").and_then(Value::as_str) {
            self.content.push_str(content);
        }
        if let Some(reasoning) = delta
            .get("reasoning_content")
            .or_else(|| delta.get("reasoning"))
            .and_then(Value::as_str)
        {
            self.reasoning.push_str(reasoning);
        }
        if let Some(calls) = delta.get("tool_calls").and_then(Value::as_array) {
            for part in calls {
                let index = part.get("index").and_then(Value::as_u64).unwrap_or(0) as usize;
                let call = self.calls.entry(index).or_insert_with(
                    || json!({"id":"","type":"function","function":{"name":"","arguments":""}}),
                );
                if let Some(id) = part.get("id") {
                    call["id"] = id.clone();
                }
                for field in ["name", "arguments"] {
                    if let Some(value) = part.pointer(&format!("/function/{field}")) {
                        let text = value
                            .as_str()
                            .map(str::to_owned)
                            .unwrap_or_else(|| value.to_string());
                        let mut accumulated =
                            call["function"][field].as_str().unwrap_or("").to_owned();
                        accumulated.push_str(&text);
                        call["function"][field] = json!(accumulated);
                    }
                }
            }
        }
        if let Some(reason) = choice.get("finish_reason").and_then(Value::as_str) {
            self.finish_reason = Some(reason.to_owned());
        }
        Ok(())
    }

    fn anthropic(&mut self, event: &Value) -> Result<()> {
        let index = event.get("index").and_then(Value::as_u64).unwrap_or(0) as usize;
        match event.get("type").and_then(Value::as_str).unwrap_or("") {
            "message_start" => {
                self.usage = event
                    .pointer("/message/usage")
                    .cloned()
                    .unwrap_or(Value::Null);
            }
            "content_block_start" => {
                let block = event.get("content_block").cloned().unwrap_or(Value::Null);
                match block.get("type").and_then(Value::as_str) {
                    Some("text") => {
                        if self.text_blocks > 0 && !self.content.is_empty() {
                            self.content.push_str("\n\n");
                        }
                        self.text_blocks += 1;
                        self.content
                            .push_str(block.get("text").and_then(Value::as_str).unwrap_or(""));
                    }
                    Some("tool_use") => {
                        self.calls.insert(index,json!({"id":block["id"],"type":"function","function":{"name":block["name"],"arguments":""}}));
                    }
                    _ => {}
                }
                self.native.insert(index, block);
            }
            "content_block_delta" => {
                let delta = &event["delta"];
                match delta.get("type").and_then(Value::as_str) {
                    Some("text_delta") => {
                        let text = delta["text"].as_str().unwrap_or("");
                        self.content.push_str(text);
                        if let Some(block) = self.native.get_mut(&index) {
                            let old = block["text"].as_str().unwrap_or("");
                            block["text"] = json!(format!("{old}{text}"));
                        }
                    }
                    Some("thinking_delta") => {
                        let text = delta["thinking"].as_str().unwrap_or("");
                        self.reasoning.push_str(text);
                        if let Some(block) = self.native.get_mut(&index) {
                            let old = block["thinking"].as_str().unwrap_or("");
                            block["thinking"] = json!(format!("{old}{text}"));
                        }
                    }
                    Some("signature_delta") => {
                        if let Some(block) = self.native.get_mut(&index) {
                            let old = block["signature"].as_str().unwrap_or("");
                            block["signature"] = json!(format!(
                                "{old}{}",
                                delta["signature"].as_str().unwrap_or("")
                            ));
                        }
                    }
                    Some("input_json_delta") => {
                        if let Some(call) = self.calls.get_mut(&index) {
                            let old = call["function"]["arguments"].as_str().unwrap_or("");
                            call["function"]["arguments"] = json!(format!(
                                "{old}{}",
                                delta["partial_json"].as_str().unwrap_or("")
                            ));
                        }
                    }
                    _ => {}
                }
            }
            "message_delta" => {
                self.finish_reason = event
                    .pointer("/delta/stop_reason")
                    .and_then(Value::as_str)
                    .map(str::to_owned);
                if let Some(usage) = event.get("usage").and_then(Value::as_object) {
                    if !self.usage.is_object() {
                        self.usage = json!({});
                    }
                    for (key, value) in usage {
                        self.usage[key] = value.clone();
                    }
                }
            }
            _ => {}
        }
        Ok(())
    }

    fn finish(mut self) -> Result<Value> {
        let reason = self
            .finish_reason
            .context("The server disconnected before completing the answer")?;
        let reason = match reason.as_str() {
            "end_turn" | "stop_sequence" => "stop",
            "tool_use" => "tool_calls",
            "max_tokens" => "length",
            _ => &reason,
        };
        if ["length", "refusal"].contains(&reason) {
            self.calls.clear();
            self.native.retain(|_, block| block["type"] != "tool_use");
        } else {
            for (index, call) in &mut self.calls {
                if let Some(block) = self.native.get_mut(index) {
                    let arguments = call["function"]["arguments"].as_str().unwrap_or("");
                    let input = if arguments.is_empty() {
                        block.get("input").cloned().unwrap_or_else(|| json!({}))
                    } else {
                        serde_json::from_str(arguments)
                            .context("Provider returned invalid tool-call JSON")?
                    };
                    call["function"]["arguments"] = json!(input.to_string());
                    block["input"] = input;
                }
            }
        }
        let mut calls: Vec<_> = self
            .calls
            .into_values()
            .filter(|call| {
                call["function"]["name"]
                    .as_str()
                    .is_some_and(|v| !v.is_empty())
            })
            .collect();
        for call in &mut calls {
            if call["id"].as_str().is_none_or(str::is_empty) {
                call["id"] = json!(format!("call_{}", uuid::Uuid::new_v4()));
            }
        }
        if self.usage.get("input_tokens").is_some() {
            let read = self.usage["cache_read_input_tokens"].as_u64().unwrap_or(0);
            let written = self.usage["cache_creation_input_tokens"]
                .as_u64()
                .unwrap_or(0);
            let prompt = self.usage["input_tokens"].as_u64().unwrap_or(0) + read + written;
            let completion = self.usage["output_tokens"].as_u64().unwrap_or(0);
            self.usage = json!({"prompt_tokens":prompt,"completion_tokens":completion,"total_tokens":prompt+completion,"cached_tokens":read,"written_tokens":written});
        }
        let mut result = json!({"content":self.content,"reasoning":self.reasoning,"toolCalls":calls,"finishReason":reason,"usage":self.usage});
        if !self.native.is_empty() {
            result["native"] = json!({"provider":"anthropic","content":self.native.into_values().collect::<Vec<_>>()});
        }
        Ok(result)
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn changing_to_anthropic_preserves_existing_tool_calls_and_results() {
        let messages = vec![
            json!({"role":"assistant","content":"Looking up","tool_calls":[{"id":"call-1","type":"function","function":{"name":"read_file","arguments":"{\"path\":\"a.txt\"}"}}]}),
            json!({"role":"tool","tool_call_id":"call-1","content":"File result"}),
        ];
        let history = super::request_history(&messages, true).unwrap();
        assert_eq!(
            history[0]["content"][1],
            json!({"type":"tool_use","id":"call-1","name":"read_file","input":{"path":"a.txt"}})
        );
        assert_eq!(history[1]["content"][0]["tool_use_id"], "call-1");
        let mut malformed = messages;
        malformed[0]["tool_calls"][0]["function"]["arguments"] = json!("{");
        assert!(super::request_history(&malformed, true).is_err());
    }
    #[test]
    fn attachment_history_uses_the_selected_provider_wire_format() {
        let message = serde_json::json!({"role":"user","text":"Inspect","attachments":[{"name":"image.png","payload":{"type":"image","url":"data:image/png;base64,aGVsbG8="}},{"name":"notes.txt","payload":{"type":"text","text":"File contents","path":"/private/not-a-workspace"}}]});
        let openai = super::request_history(std::slice::from_ref(&message), false).unwrap();
        assert_eq!(openai[0]["content"][1]["type"], "image_url");
        assert!(!openai[0].to_string().contains("/private/not-a-workspace"));
        assert!(
            openai[0]["content"][2]["text"]
                .as_str()
                .unwrap()
                .contains("File contents")
        );
        let anthropic = super::request_history(&[message], true).unwrap();
        assert_eq!(
            anthropic[0]["content"][1]["source"]["media_type"],
            "image/png"
        );
        assert!(anthropic[0].get("attachments").is_none());
    }
    use super::*;

    #[test]
    fn sse_decoder_preserves_multibyte_utf8_split_between_network_chunks() {
        let event = "data: {\"choices\":[{\"delta\":{\"content\":\"火山 🦆\"}}]}\r\n\r\ndata: [DONE]\r\n\r\n";
        let mut decoder = EventDecoder::default();
        let mut events = Vec::new();
        let mut apply = |value| {
            events.push(value);
            Ok(())
        };
        for byte in event.as_bytes() {
            decoder.feed(&[*byte], &mut apply).unwrap();
        }
        assert!(decoder.finished);
        assert_eq!(events[0]["choices"][0]["delta"]["content"], "火山 🦆");
    }
}
