//! OpenCode catalogue and four advertised inference protocols (desktop/opencode.js).
mod helpers;
mod state;
use crate::providers::{CompletionOptions, ProviderConfig};
use anyhow::{Context, Result, bail};
use reqwest::{Client, Response, header::HeaderMap};
use serde_json::{Value, json};
use std::{
    collections::{HashMap, HashSet},
    future::Future,
    sync::{
        Mutex, OnceLock,
        atomic::{AtomicBool, Ordering},
    },
    time::Duration,
};

const ORIGIN: &str = "https://opencode.ai";
#[derive(Clone, Debug)]
pub struct Options {
    pub origin: Option<String>,
    pub timeout: Duration,
}
impl Default for Options {
    fn default() -> Self {
        Self {
            origin: None,
            timeout: Duration::from_secs(300),
        }
    }
}
#[derive(Default)]
struct Cache {
    routes: HashMap<String, Value>,
    reasoning: HashSet<String>,
    stream: HashSet<String>,
    thinking: HashSet<String>,
}
static CACHE: OnceLock<Mutex<Cache>> = OnceLock::new();
fn cache() -> Result<std::sync::MutexGuard<'static, Cache>> {
    CACHE
        .get_or_init(Default::default)
        .lock()
        .map_err(|_| anyhow::anyhow!("OpenCode compatibility lock poisoned"))
}
fn valid_base(base: &str) -> Result<String> {
    let url = reqwest::Url::parse(base).context("Invalid OpenCode address")?;
    if !matches!(url.scheme(), "http" | "https")
        || url.host_str().is_none()
        || !url.username().is_empty()
        || url.password().is_some()
        || url.query().is_some()
        || url.fragment().is_some()
    {
        bail!("OpenCode address must be HTTP(S) without credentials, query or fragment");
    }
    Ok(base.trim_end_matches('/').into())
}
fn origin(config: &ProviderConfig, options: &Options) -> Result<String> {
    if let Some(base) = &options.origin {
        return valid_base(base);
    }
    let base = config.base_url.trim();
    if base.is_empty() {
        return Ok(ORIGIN.into());
    }
    let base = valid_base(base)?;
    let url = reqwest::Url::parse(&base)?;
    // Older native releases stored Zen endpoints; source uses one service origin.
    if matches!(
        url.path(),
        "" | "/" | "/zen/v1" | "/zen/go/v1" | "/inference/v1" | "/inference/go/v1"
    ) {
        return Ok(url.origin().ascii_serialization());
    }
    Ok(base)
}
fn key(origin: &str, config: &ProviderConfig) -> String {
    format!("{origin}:{}:{}", config.id, config.model)
}
fn named() -> Result<HeaderMap> {
    let mut headers = HeaderMap::new();
    headers.insert(
        "user-agent",
        crate::accounts::opencode_user_agent()
            .parse()
            .context("Invalid native OpenCode user-agent")?,
    );
    Ok(headers)
}
async fn wait<T>(
    future: impl Future<Output = T>,
    timeout: Duration,
    cancel: &AtomicBool,
) -> Result<T> {
    tokio::pin!(future);
    let deadline = tokio::time::sleep(timeout);
    tokio::pin!(deadline);
    loop {
        if cancel.load(Ordering::Acquire) {
            bail!("Request cancelled");
        }
        tokio::select! {value=&mut future=>return Ok(value),_=&mut deadline=>bail!("OpenCode request timed out"),_=tokio::time::sleep(Duration::from_millis(20))=>{}}
    }
}
fn runtime() -> Result<tokio::runtime::Runtime> {
    Ok(tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()?)
}
fn client() -> Result<Client> {
    Ok(Client::builder()
        .connect_timeout(Duration::from_secs(15))
        .redirect(reqwest::redirect::Policy::none())
        .build()?)
}
async fn bytes(mut response: Response, timeout: Duration, cancel: &AtomicBool) -> Result<Vec<u8>> {
    let mut bytes = Vec::new();
    while let Some(chunk) = wait(response.chunk(), timeout, cancel).await?? {
        if bytes.len() + chunk.len() > 16 * 1024 * 1024 {
            bail!("OpenCode response exceeds 16 MiB");
        }
        bytes.extend_from_slice(&chunk);
    }
    Ok(bytes)
}
fn problem(status: u16, body: &Value, credential: &str) -> String {
    let message = [
        body.pointer("/error/message"),
        body.get("message"),
        body.get("_tag")
            .filter(|v| v.as_str() != Some("Unauthorized")),
    ]
    .into_iter()
    .flatten()
    .find_map(|value| value.as_str().filter(|s| !s.is_empty()))
    .map(str::to_owned)
    .unwrap_or_else(|| format!("OpenCode returned error {status}"));
    if credential.is_empty() {
        message
    } else {
        message.replace(credential, "[redacted]")
    }
}
async fn catalogue(
    client: &Client,
    config: &ProviderConfig,
    origin: &str,
    options: &Options,
    cancel: &AtomicBool,
) -> Result<Vec<Value>> {
    let path = if config.id == "opencode-go" {
        "/inference/go/v1/models"
    } else {
        "/inference/v1/models"
    };
    let response = wait(
        client
            .get(format!("{origin}{path}"))
            .headers(named()?)
            .send(),
        options.timeout,
        cancel,
    )
    .await??;
    let status = response.status();
    let body: Value = serde_json::from_slice(&bytes(response, options.timeout, cancel).await?)
        .context("OpenCode catalogue is not JSON")?;
    if !status.is_success() {
        bail!(
            "HTTP {}: {}",
            status.as_u16(),
            problem(status.as_u16(), &body, &config.api_key)
        );
    }
    let list = body["data"]
        .as_array()
        .context("OpenCode sent no list of models")?;
    let models = helpers::described(&config.id, &json!(list));
    let mut cache = cache()?;
    for model in &models {
        let mut model_config = config.clone();
        model_config.model = model["api"].as_str().unwrap_or("").into();
        cache
            .routes
            .insert(key(origin, &model_config), model["route"].clone());
    }
    Ok(models)
}
pub fn models(config: &ProviderConfig, cancel: &AtomicBool) -> Result<Vec<Value>> {
    models_with_options(config, &Options::default(), cancel)
}
pub fn models_with_options(
    config: &ProviderConfig,
    options: &Options,
    cancel: &AtomicBool,
) -> Result<Vec<Value>> {
    if config.api_key.is_empty() {
        bail!("OpenCode API key is missing");
    }
    let origin = origin(config, options)?;
    runtime()?.block_on(async {
        let client = client()?;
        let checks = if config.id == "opencode-go" {
            vec![
                "/inference/go/v1/usage",
                "/zen/go/v1/usage",
                "/console/api/v1/models",
            ]
        } else {
            vec!["/console/api/v1/models"]
        };
        for (index, path) in checks.iter().enumerate() {
            let response = wait(
                client
                    .get(format!("{origin}{path}"))
                    .headers(named()?)
                    .bearer_auth(&config.api_key)
                    .send(),
                options.timeout.min(Duration::from_secs(30)),
                cancel,
            )
            .await??;
            let status = response.status();
            if status.is_success() {
                break;
            }
            if status.as_u16() == 404 && index + 1 < checks.len() {
                continue;
            }
            let body = serde_json::from_slice(&bytes(response, options.timeout, cancel).await?)
                .unwrap_or(Value::Null);
            bail!(
                "HTTP {}: {}",
                status.as_u16(),
                problem(status.as_u16(), &body, &config.api_key)
            );
        }
        catalogue(&client, config, &origin, options, cancel).await
    })
}
fn fallback(config: &ProviderConfig, origin: &str) -> Value {
    let base = format!(
        "{origin}/inference{}",
        if config.id == "opencode-go" {
            "/go"
        } else {
            ""
        }
    );
    let model = config.model.to_ascii_lowercase();
    if model.starts_with("claude-") {
        json!({"kind":"messages","baseUrl":format!("{base}/anthropic/v1")})
    } else if model.starts_with("gemini-") {
        json!({"kind":"generate-content","baseUrl":format!("{base}/google/v1beta")})
    } else if model.starts_with("gpt-")
        || model.starts_with("grok-")
        || (model.starts_with('o') && model.as_bytes().get(1).is_some_and(u8::is_ascii_digit))
    {
        json!({"kind":"responses","baseUrl":format!("{base}/openai/v1")})
    } else {
        json!({"kind":"chat-completions","baseUrl":format!("{base}/openai/v1"),"reasoningField":"reasoning_content"})
    }
}
fn resolve(
    config: &ProviderConfig,
    completion: &CompletionOptions,
    origin: &str,
    options: &Options,
    cancel: &AtomicBool,
) -> Result<Value> {
    if let Some(route) = completion
        .route
        .as_ref()
        .filter(|route| helpers::truthy(&route["kind"]) && helpers::truthy(&route["baseUrl"]))
    {
        return Ok(route.clone());
    }
    if let Some(route) = cache()?.routes.get(&key(origin, config)) {
        return Ok(route.clone());
    }
    // The source ignores catalogue failures here, but cancellation must not start inference.
    let _ =
        runtime()?.block_on(async { catalogue(&client()?, config, origin, options, cancel).await });
    if cancel.load(Ordering::Acquire) {
        bail!("Request cancelled");
    }
    Ok(cache()?
        .routes
        .get(&key(origin, config))
        .cloned()
        .unwrap_or_else(|| fallback(config, origin)))
}
pub fn complete(
    config: &ProviderConfig,
    messages: &[Value],
    system: &str,
    completion: &CompletionOptions,
    on_delta: impl FnMut(String),
    cancel: &AtomicBool,
) -> Result<Value> {
    complete_with_options(
        config,
        messages,
        system,
        completion,
        &Options::default(),
        on_delta,
        cancel,
    )
}
pub fn complete_with_options(
    config: &ProviderConfig,
    messages: &[Value],
    system: &str,
    completion: &CompletionOptions,
    options: &Options,
    mut on_delta: impl FnMut(String),
    cancel: &AtomicBool,
) -> Result<Value> {
    if cancel.load(Ordering::Acquire) {
        bail!("Request cancelled");
    }
    if config.api_key.is_empty() {
        bail!("OpenCode API key is missing");
    }
    if config.model.is_empty() {
        bail!("Choose an OpenCode model");
    }
    let origin = origin(config, options)?;
    let route = resolve(config, completion, &origin, options, cancel)?;
    let base = valid_base(
        route["baseUrl"]
            .as_str()
            .context("OpenCode route has no base URL")?,
    )?;
    let session = helpers::session_id(
        &config.id,
        &config.model,
        messages,
        Some(&completion.session),
    );
    let mut headers = named()?;
    headers.insert(
        "x-opencode-session",
        session.parse().context("Invalid OpenCode session header")?,
    );
    let mut routed = config.clone();
    routed.base_url = base.clone();
    let event = |event: Value, on_delta: &mut dyn FnMut(String)| {
        if event["type"] == "content"
            && let Some(delta) = event["delta"].as_str()
        {
            on_delta(delta.into());
        }
    };
    match route["kind"].as_str().unwrap_or("") {
        "messages" => {
            return crate::anthropic::complete(
                &routed,
                messages,
                system,
                &crate::anthropic::AnthropicOptions {
                    tools: completion.tools.clone(),
                    max_tokens: completion.max_tokens,
                    output_limit: completion.output_limit,
                    thinking: completion.thinking.clone().unwrap_or_else(|| "none".into()),
                    effort: completion.effort.clone().unwrap_or_else(|| "none".into()),
                    fast: completion.fast,
                    speed: completion.speed.clone().unwrap_or_default(),
                    fast_beta: completion.fast_beta.clone().unwrap_or_default(),
                    vision: completion.vision.unwrap_or(true),
                    allow_fallbacks: false,
                    extra_headers: headers,
                    timeout: options.timeout,
                    ..Default::default()
                },
                |value| event(value, &mut on_delta),
                cancel,
            );
        }
        "responses" => {
            return crate::responses::complete(
                &routed,
                messages,
                system,
                &crate::responses::ResponsesOptions {
                    tools: completion.tools.clone(),
                    max_tokens: completion.max_tokens,
                    output_limit: completion.output_limit,
                    effort: completion.effort.clone().unwrap_or_default(),
                    ultra_effort: completion.ultra_effort.clone(),
                    fast: completion.fast,
                    speed: completion.speed.clone().unwrap_or_default(),
                    session,
                    vision: completion.vision.unwrap_or(true),
                    extra_headers: headers,
                    begin_timeout: Some(options.timeout),
                    quiet_timeout: Some(options.timeout),
                    ..Default::default()
                },
                |value| event(value, &mut on_delta),
                cancel,
            );
        }
        "generate-content" | "chat-completions" => {}
        _ => bail!("Unsupported OpenCode inference protocol"),
    }
    let mut history = messages.to_vec();
    if !system.is_empty() {
        history.insert(0, json!({"role":"system","content":system}));
    }
    let request = json!({"provider":config.id,"model":config.model,"messages":history,"tools":completion.tools,"maxTokens":completion.max_tokens,"output":completion.output_limit,"thinking":completion.thinking,"effort":completion.effort,"vision":completion.vision.unwrap_or(true)});
    let gemini = route["kind"] == "generate-content";
    let cache_key = key(&origin, config);
    let (mut reasoning, mut stream, mut thinking) = {
        let cache = cache()?;
        (
            !cache.reasoning.contains(&cache_key),
            !cache.stream.contains(&cache_key),
            !cache.thinking.contains(&cache_key),
        )
    };
    runtime()?.block_on(async {
        let client = client()?;
        let url = if gemini {
            let encoded = percent_encoding::utf8_percent_encode(
                &config.model,
                percent_encoding::NON_ALPHANUMERIC,
            )
            .to_string()
            .replace("%2D", "-")
            .replace("%5F", "_")
            .replace("%2E", ".")
            .replace("%21", "!")
            .replace("%7E", "~")
            .replace("%2A", "*")
            .replace("%27", "'")
            .replace("%28", "(")
            .replace("%29", ")");
            format!("{base}/models/{encoded}:streamGenerateContent?alt=sse")
        } else {
            format!("{base}/chat/completions")
        };
        let mut dropped = "";
        let mut response = loop {
            let body = if gemini {
                helpers::gemini_body(&request, thinking)
            } else {
                helpers::chat_body(&request, &route, reasoning, stream)
            };
            let mut req = client
                .post(&url)
                .headers(headers.clone())
                .header("accept", "text/event-stream")
                .json(&body);
            req = if gemini {
                req.header("x-goog-api-key", &config.api_key)
            } else {
                req.bearer_auth(&config.api_key)
            };
            let response = wait(req.send(), options.timeout, cancel).await??;
            let status = response.status();
            if status.is_success() {
                break response;
            }
            let body_error: Value =
                serde_json::from_slice(&bytes(response, options.timeout, cancel).await?)
                    .unwrap_or(Value::Null);
            let message = problem(status.as_u16(), &body_error, &config.api_key);
            let lower = message.to_lowercase();
            if status.as_u16() == 400 {
                if gemini
                    && body.pointer("/generationConfig/thinkingConfig").is_some()
                    && lower.contains("think")
                {
                    thinking = false;
                    dropped = "thinking";
                    continue;
                }
                if !gemini
                    && body.get("stream_options").is_some()
                    && (lower.contains("stream_options") || lower.contains("include_usage"))
                {
                    stream = false;
                    dropped = "stream";
                    continue;
                }
                if !gemini
                    && body.get("reasoning_effort").is_some()
                    && ["reason", "effort", "think"]
                        .iter()
                        .any(|word| lower.contains(word))
                {
                    reasoning = false;
                    dropped = "reasoning";
                    continue;
                }
            }
            bail!("HTTP {}: {message}", status.as_u16());
        };
        if !dropped.is_empty() {
            let mut cache = cache()?;
            match dropped {
                "thinking" => {
                    cache.thinking.insert(cache_key);
                }
                "stream" => {
                    cache.stream.insert(cache_key);
                }
                "reasoning" => {
                    cache.reasoning.insert(cache_key);
                }
                _ => {}
            }
        }
        let mut state = state::State::new(
            &config.id,
            &config.model,
            route["reasoningField"]
                .as_str()
                .filter(|s| !s.is_empty())
                .unwrap_or("reasoning_content"),
            gemini,
        );
        let mut lines = state::Lines::default();
        let mut received = 0usize;
        'read: loop {
            let chunk = match wait(response.chunk(), options.timeout, cancel).await? {
                Ok(chunk) => chunk,
                Err(error) => {
                    if state.has_finish() {
                        break;
                    }
                    return Err(error.into());
                }
            };
            let eof = chunk.is_none();
            let chunk = chunk.as_deref().unwrap_or(&[]);
            received = received
                .checked_add(chunk.len())
                .context("OpenCode answer size overflow")?;
            if received > 256 * 1024 * 1024 {
                bail!("OpenCode answer exceeds 256 MiB");
            }
            for event in lines.push(chunk, eof)? {
                if !state.apply(event, &mut on_delta).map_err(|error| {
                    anyhow::anyhow!(
                        "{}",
                        error.to_string().replace(&config.api_key, "[redacted]")
                    )
                })? {
                    break 'read;
                }
            }
            if eof {
                break;
            }
        }
        state.finish()
    })
}
