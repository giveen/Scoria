//! Read-only account figures from the same vendor endpoints as Electron.
//! No inference, CLI credential-file access, or balance inferred from local spend.
use crate::{anthropic, providers::ProviderConfig};
use anyhow::{Context, Result, bail};
use serde_json::{Value, json};
use std::{
    future::Future,
    sync::atomic::{AtomicBool, Ordering},
    time::Duration,
};

#[derive(Clone, Debug)]
pub struct AccountOptions {
    /// Explicit endpoint override for an owned deployment or fixture.
    pub api_url: Option<String>,
    /// OpenAI's 30-day costs-window clock; the reused Anthropic adapter owns its clock.
    pub now: Option<chrono::DateTime<chrono::Utc>>,
    /// Total deadline per request in this module; Anthropic retains its adapter deadlines.
    pub timeout: Duration,
}
impl Default for AccountOptions {
    fn default() -> Self {
        Self {
            api_url: None,
            now: None,
            timeout: Duration::from_secs(30),
        }
    }
}
#[derive(Debug)]
pub struct AccountError {
    pub status: u16,
    pub code: String,
    pub message: String,
}
impl std::fmt::Display for AccountError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.message)
    }
}
impl std::error::Error for AccountError {}

pub fn account(config: &ProviderConfig, cancel: &AtomicBool) -> Result<Option<Value>> {
    account_with_options(config, &AccountOptions::default(), cancel)
}
pub fn account_with_options(
    config: &ProviderConfig,
    options: &AccountOptions,
    cancel: &AtomicBool,
) -> Result<Option<Value>> {
    if cancel.load(Ordering::Acquire) {
        bail!("Request cancelled");
    }
    if config.api_key.is_empty()
        || !matches!(
            config.id.as_str(),
            "openai" | "anthropic" | "deepseek" | "openrouter" | "opencode-go" | "copilot"
        )
    {
        return Ok(None);
    }
    if config.id == "anthropic" {
        let mut config = config.clone();
        config.base_url = options
            .api_url
            .clone()
            .unwrap_or_else(|| "https://api.anthropic.com".into());
        return anthropic::account(&config, cancel).map(|value| value.map(normalize_numbers));
    }
    let default = match config.id.as_str() {
        "openai" => "https://api.openai.com/v1",
        "deepseek" => "https://api.deepseek.com",
        "openrouter" => "https://openrouter.ai/api/v1",
        "opencode-go" => "https://opencode.ai",
        "copilot" => "https://api.github.com",
        _ => unreachable!(),
    };
    let base = options.api_url.as_deref().unwrap_or(default);
    let mut url = reqwest::Url::parse(base).context("Account endpoint is not a valid URL")?;
    if !matches!(url.scheme(), "http" | "https")
        || url.host_str().is_none()
        || !url.username().is_empty()
        || url.password().is_some()
        || url.query().is_some()
        || url.fragment().is_some()
    {
        bail!("Account endpoint must be HTTP(S) without embedded credentials, query or fragment");
    }
    url.set_path(url.path().trim_end_matches('/').to_owned().as_str());
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()?;
    let result=runtime.block_on(async {
        let client=reqwest::Client::builder().connect_timeout(options.timeout.min(Duration::from_secs(15))).redirect(reqwest::redirect::Policy::none()).build()?;
        let http=Http{client,base:url.to_string().trim_end_matches('/').into(),key:&config.api_key,timeout:options.timeout,cancel};
        match config.id.as_str(){
            "openai"=>{
                let grants=http.optional("/dashboard/billing/credit_grants",Auth::Bearer).await?;
                if let Some(grants)=grants && finite(&grants["total_available"]).is_some(){return Ok(Some(json!({"available":finite(&grants["total_available"]),"granted":finite(&grants["total_granted"]),"used":finite(&grants["total_used"])})));}
                let now=options.now.unwrap_or_else(chrono::Utc::now).timestamp();
                let path=format!("/organization/costs?start_time={}&end_time={now}",now-30*86400);
                let costs=http.optional(&path,Auth::Bearer).await?;
                let spent=costs.as_ref().and_then(|costs|costs["data"].as_array()).into_iter().flatten().filter_map(|row|finite(&row["amount"]["value"])).sum::<f64>();
                Ok((spent>0.).then(||json!({"spent30":spent})))
            },
            "deepseek"=>{
                if !config.api_key.bytes().all(|byte|(0x21..=0x7e).contains(&byte)){return Err(AccountError{status:401,code:String::new(),message:"DeepSeek API key is invalid".into()}.into());}
                let(status,body)=http.get("/user/balance",Auth::Bearer).await?;
                if !(200..300).contains(&status){return Err(http.problem(status,&body,"DeepSeek").into());}
                if body.is_null() || truthy(&body["balance_infos"]) && !body["balance_infos"].is_array() {bail!("DeepSeek returned an invalid balance response");}
                Ok(Some(deepseek_balance(&body)))
            },
            "openrouter"=>{
                let(status,body)=http.get("/key",Auth::Router).await?;
                if !(200..300).contains(&status){return Err(http.problem(status,&body,"OpenRouter").into());}
                if body.is_null() {bail!("OpenRouter returned an invalid account response");}
                let data=&body["data"];
                Ok(Some(json!({"free":data["is_free_tier"]==true,"left":finite(&data["limit_remaining"]),"spent":finite(&data["usage"])})))
            },
            "opencode-go"=>{
                for path in ["/inference/go/v1/usage","/zen/go/v1/usage"]{
                    match http.get(path,Auth::Go).await {
                        Ok((404,_))=>continue,
                        Ok((status,body)) if (200..300).contains(&status)=>return Ok(opencode_usage(&body)),
                        Err(error) if cancel.load(Ordering::Acquire)=>return Err(error),
                        _=>return Ok(None),
                    }
                }
                Ok(None)
            },
            "copilot"=>{
                let Some(token)=http.optional("/copilot_internal/v2/token",Auth::Github(&config.api_key)).await?.and_then(|body|body.get("token").cloned()).filter(truthy)else{return Ok(None)};
                let token=js_string(&token);
                let Some(body)=http.optional("/copilot_internal/user",Auth::Github(&token)).await? else{return Ok(None)};
                let snap=body.pointer("/quota_snapshots/premium_interactions").filter(|value|truthy(value)).or_else(||body.get("premium_interactions")).unwrap_or(&Value::Null);
                let total=["entitlement","limit_allowance","allowed","limit"].into_iter().find_map(|key|finite(&snap[key]));let remaining=finite(&snap["remaining"]);
                let used=finite(&snap["used"]).or_else(||Some(total?-remaining?));
                Ok((used.is_some()||remaining.is_some()).then(||json!({"premium":{"used":used,"total":total,"remaining":remaining}})))
            },
            _=>Ok(None),
        }
    })?;
    Ok(result.map(normalize_numbers))
}
enum Auth<'a> {
    Bearer,
    Router,
    Go,
    Github(&'a str),
}
struct Http<'a> {
    client: reqwest::Client,
    base: String,
    key: &'a str,
    timeout: Duration,
    cancel: &'a AtomicBool,
}
impl Http<'_> {
    async fn get(&self, path: &str, auth: Auth<'_>) -> Result<(u16, Value)> {
        let mut request = self.client.get(format!("{}{path}", self.base));
        match auth {
            Auth::Github(token) => {
                request = request
                    .header("Authorization", format!("token {token}"))
                    .header("Editor-Version", "vscode/1.96.2")
                    .header("Accept", "application/json")
            }
            Auth::Bearer => request = request.bearer_auth(self.key),
            Auth::Router => {
                request = request
                    .bearer_auth(self.key)
                    .header("HTTP-Referer", "https://github.com/giveen/Scoria")
                    .header("X-Title", "Scoria")
            }
            Auth::Go => {
                request = request
                    .bearer_auth(self.key)
                    .header("User-Agent", opencode_user_agent())
            }
        }
        let deadline = tokio::time::Instant::now() + self.timeout;
        let mut response = wait(request.send(), deadline, self.cancel)
            .await?
            .map_err(|_| anyhow::anyhow!("Account service could not be reached"))?;
        let status = response.status().as_u16();
        let mut bytes = Vec::new();
        while let Some(chunk) = wait(response.chunk(), deadline, self.cancel)
            .await?
            .map_err(|_| anyhow::anyhow!("Account response could not be read"))?
        {
            if bytes.len() + chunk.len() > 16 * 1024 * 1024 {
                bail!("Account response exceeds the 16 MiB limit");
            }
            bytes.extend_from_slice(&chunk);
        }
        Ok((
            status,
            serde_json::from_slice(&bytes).unwrap_or(Value::Null),
        ))
    }
    async fn optional(&self, path: &str, auth: Auth<'_>) -> Result<Option<Value>> {
        match self.get(path, auth).await {
            Ok((status, body)) if (200..300).contains(&status) => Ok(Some(body)),
            Err(error) if self.cancel.load(Ordering::Acquire) => Err(error),
            _ => Ok(None),
        }
    }
    fn problem(&self, status: u16, body: &Value, label: &str) -> AccountError {
        let mut message = body
            .pointer("/error/message")
            .or_else(|| body.get("message"))
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_owned();
        if label == "OpenRouter"
            && message
                .to_ascii_lowercase()
                .contains("provider returned error")
            && let Some(raw) = body
                .pointer("/error/metadata/raw")
                .and_then(Value::as_str)
                .filter(|raw| !raw.is_empty())
        {
            message = cut(raw, 300);
        }
        if message.is_empty() {
            message = format!("{label} returned error {status}");
        }
        message = message.replace(self.key, "[redacted]");
        let code = body
            .pointer("/error/type")
            .filter(|value| truthy(value))
            .or_else(|| body.pointer("/error/code"))
            .filter(|value| truthy(value))
            .map(js_string)
            .unwrap_or_default()
            .replace(self.key, "[redacted]");
        AccountError {
            status,
            code,
            message,
        }
    }
}
pub(crate) fn opencode_user_agent() -> String {
    let platform = if cfg!(windows) {
        "win32"
    } else if cfg!(target_os = "macos") {
        "darwin"
    } else {
        std::env::consts::OS
    };
    let arch = match std::env::consts::ARCH {
        "x86_64" => "x64",
        "x86" => "ia32",
        "aarch64" => "arm64",
        other => other,
    };
    format!(
        "OpenGhost/{} ({platform} {}; {arch})",
        env!("CARGO_PKG_VERSION"),
        os_release()
    )
}
#[cfg(unix)]
fn os_release() -> String {
    let mut name = std::mem::MaybeUninit::<nix::libc::utsname>::zeroed();
    // SAFETY: uname initializes the correctly sized writable utsname on success.
    if unsafe { nix::libc::uname(name.as_mut_ptr()) } != 0 {
        return String::new();
    }
    // SAFETY: successful uname initialized the structure and NUL-terminated release.
    let name = unsafe { name.assume_init() };
    unsafe { std::ffi::CStr::from_ptr(name.release.as_ptr()) }
        .to_string_lossy()
        .into_owned()
}
#[cfg(windows)]
fn os_release() -> String {
    #[repr(C)]
    struct Version {
        size: u32,
        major: u32,
        minor: u32,
        build: u32,
        platform: u32,
        service: [u16; 128],
    }
    #[link(name = "ntdll")]
    unsafe extern "system" {
        fn RtlGetVersion(version: *mut Version) -> i32;
    }
    let mut version = Version {
        size: std::mem::size_of::<Version>() as u32,
        major: 0,
        minor: 0,
        build: 0,
        platform: 0,
        service: [0; 128],
    };
    // SAFETY: the size-tagged OSVERSIONINFOW buffer is valid for the native API.
    if unsafe { RtlGetVersion(&mut version) } == 0 {
        format!("{}.{}.{}", version.major, version.minor, version.build)
    } else {
        String::new()
    }
}
#[cfg(not(any(unix, windows)))]
fn os_release() -> String {
    String::new()
}
async fn wait<T>(
    future: impl Future<Output = T>,
    deadline: tokio::time::Instant,
    cancel: &AtomicBool,
) -> Result<T> {
    if cancel.load(Ordering::Acquire) {
        bail!("Request cancelled");
    }
    tokio::select! {result=tokio::time::timeout_at(deadline,future)=>result.map_err(|_|anyhow::anyhow!("Account request timed out")),_=async{loop{if cancel.load(Ordering::Acquire){return;}tokio::time::sleep(Duration::from_millis(20)).await;}}=>Err(anyhow::anyhow!("Request cancelled"))}
}
fn finite(value: &Value) -> Option<f64> {
    value.as_f64().filter(|n| n.is_finite())
}
fn truthy(value: &Value) -> bool {
    match value {
        Value::Null => false,
        Value::Bool(v) => *v,
        Value::Number(n) => n.as_f64().is_some_and(|n| n != 0.),
        Value::String(s) => !s.is_empty(),
        _ => true,
    }
}
fn trim(text: &str) -> &str {
    text.trim_matches(|c: char| (c.is_whitespace() && c != '\u{85}') || c == '\u{feff}')
}
fn cut(text: &str, size: usize) -> String {
    String::from_utf16_lossy(&text.encode_utf16().take(size).collect::<Vec<_>>())
}
fn js_string(value: &Value) -> String {
    match value {
        Value::Null => "null".into(),
        Value::String(s) => s.clone(),
        Value::Array(items) => items
            .iter()
            .map(|item| {
                if item.is_null() {
                    String::new()
                } else {
                    js_string(item)
                }
            })
            .collect::<Vec<_>>()
            .join(","),
        Value::Object(_) => "[object Object]".into(),
        _ => value.to_string(),
    }
}
fn number(value: &Value) -> Option<f64> {
    match value {
        Value::Null => Some(0.),
        Value::Bool(v) => Some(if *v { 1. } else { 0. }),
        Value::Number(_) => value.as_f64(),
        Value::String(s) => {
            let s = trim(s);
            if s.is_empty() {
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
                if let Some(digits) = s.strip_prefix(prefix) {
                    if digits.is_empty() {
                        return None;
                    }
                    return digits.chars().try_fold(0., |value, c| {
                        Some(value * f64::from(radix) + f64::from(c.to_digit(radix)?))
                    });
                }
            }
            if matches!(s, "Infinity" | "+Infinity") {
                return Some(f64::INFINITY);
            }
            if s == "-Infinity" {
                return Some(f64::NEG_INFINITY);
            }
            if s.to_ascii_lowercase().contains("inf") {
                return None;
            }
            s.parse().ok().filter(|n: &f64| !n.is_nan())
        }
        Value::Array(_) => number(&json!(js_string(value))),
        _ => None,
    }
}
pub fn deepseek_balance(body: &Value) -> Value {
    normalize_numbers(json!(
        body["balance_infos"]
            .as_array()
            .into_iter()
            .flatten()
            .filter(|item| truthy(&item["currency"]))
            .map(|item| {
                let total = number(&item["total_balance"])
                    .filter(|n| *n != 0.)
                    .unwrap_or(0.);
                json!({"currency":item["currency"],"total":total})
            })
            .collect::<Vec<_>>()
    ))
}
pub fn opencode_usage(raw: &Value) -> Option<Value> {
    if !raw.is_object() && !raw.is_array() {
        return None;
    }
    let mut src = raw.as_object().cloned().unwrap_or_default();
    if let Some(nested) = [&raw["data"], &raw["usage"]]
        .into_iter()
        .find_map(Value::as_object)
    {
        src.extend(nested.clone());
    }
    let pick = |keys: &[&str]| {
        keys.iter().find_map(|key| {
            let value = src.get(*key)?;
            if value.is_number() {
                finite(value)
            } else {
                value
                    .as_str()
                    .filter(|s| !trim(s).is_empty())
                    .and_then(|_| number(value))
                    .filter(|n| n.is_finite())
            }
        })
    };
    let plan = src
        .get("plan")
        .and_then(Value::as_str)
        .filter(|p| !trim(p).is_empty())
        .map(|p| cut(p, 40));
    let used = pick(&["used", "usage", "spent", "consumed"]);
    let limit = pick(&["limit", "quota", "total", "allowance"]);
    let remaining = pick(&["remaining", "left", "balance", "credits"]);
    (plan.is_some() || used.is_some() || limit.is_some() || remaining.is_some()).then(|| {
        normalize_numbers(json!({"plan":plan,"used":used,"limit":limit,"remaining":remaining}))
    })
}
fn normalize_numbers(value: Value) -> Value {
    match value {
        Value::Number(ref number) => {
            if let Some(n) = number.as_f64().filter(|n| n.fract() == 0.) {
                if n >= 0. && n < u64::MAX as f64 {
                    return json!(n as u64);
                }
                if n >= i64::MIN as f64 && n < i64::MAX as f64 {
                    return json!(n as i64);
                }
            }
            value
        }
        Value::Array(items) => Value::Array(items.into_iter().map(normalize_numbers).collect()),
        Value::Object(object) => Value::Object(
            object
                .into_iter()
                .map(|(key, value)| (key, normalize_numbers(value)))
                .collect(),
        ),
        _ => value,
    }
}
