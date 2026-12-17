//! The official Copilot CLI owns account authentication; no raw account tokens are read.
use crate::cli_rpc::{Connection, Framing, RpcError};
use anyhow::{Context, Result, bail};
use serde_json::{Value, json};
use std::{
    collections::BTreeMap,
    path::{Path, PathBuf},
    sync::{
        Arc, LazyLock, Mutex, Weak,
        atomic::{AtomicBool, AtomicU64, Ordering},
        mpsc,
    },
    time::{Duration, Instant},
};
const RPC_TIMEOUT: Duration = Duration::from_secs(30);
const LEVELS: [&str; 7] = ["none", "minimal", "low", "medium", "high", "xhigh", "max"];
mod auth;
mod session;
pub use session::{Turn, complete, format_messages};
static ACCOUNT_GENERATION: AtomicU64 = AtomicU64::new(0);
struct CancelOwner {
    generation: u64,
    id: String,
    cancel: Weak<AtomicBool>,
}
static ACCOUNT_TURNS: LazyLock<Mutex<Vec<CancelOwner>>> = LazyLock::new(Mutex::default);
#[derive(Default)]
struct RuntimeRegistry {
    signature: Option<String>,
    children: Vec<(u64, crate::cli_rpc::StopHandle)>,
}
static ACCOUNT_RUNTIMES: LazyLock<Mutex<RuntimeRegistry>> = LazyLock::new(Mutex::default);
fn account_generation() -> u64 {
    ACCOUNT_GENERATION.load(Ordering::Acquire)
}
fn register_turn(generation: u64, id: &str, cancel: &Arc<AtomicBool>) {
    let mut owners = ACCOUNT_TURNS
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    owners.retain(|owner| owner.cancel.strong_count() > 0);
    owners.push(CancelOwner {
        generation,
        id: id.into(),
        cancel: Arc::downgrade(cancel),
    });
    if generation != account_generation() {
        cancel.store(true, Ordering::Release);
    }
}
/// Source Copilot.stop is reconnectable and leaves the official CLI sign-in and
/// pasted token alone. This operation must run off the UI thread.
pub fn disconnect() {
    prepare_disconnect().finish();
}
pub struct Disconnect {
    through: u64,
}
/// Invalidate owned turns promptly; process stop/reap runs in `finish` on a worker.
pub fn prepare_disconnect() -> Disconnect {
    let through = ACCOUNT_GENERATION.fetch_add(1, Ordering::AcqRel);
    cancel_through(through, None);
    Disconnect { through }
}
fn cancel_through(through: u64, except: Option<&str>) {
    let owners = {
        let mut owners = ACCOUNT_TURNS
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let all = std::mem::take(&mut *owners);
        let (old, new): (Vec<_>, Vec<_>) = all
            .into_iter()
            .map(|mut owner| {
                if except == Some(owner.id.as_str()) {
                    owner.generation = through.wrapping_add(1);
                }
                owner
            })
            .partition(|owner| owner.generation <= through);
        *owners = new;
        old
    };
    for owner in owners {
        if let Some(cancel) = owner.cancel.upgrade() {
            cancel.store(true, Ordering::Release);
        }
    }
}
impl Disconnect {
    pub fn finish(self) {
        let through = self.through;
        let handles = {
            let mut runtimes = ACCOUNT_RUNTIMES
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            let all = std::mem::take(&mut runtimes.children);
            let (old, new): (Vec<_>, Vec<_>) = all
                .into_iter()
                .partition(|(generation, _)| *generation <= through);
            runtimes.children = new;
            if runtimes.children.is_empty() {
                runtimes.signature = None;
            }
            old
        };
        for (_, handle) in handles {
            handle.stop();
        }
        session::release_through(through);
    }
}
pub fn shutdown() {
    crate::cli_rpc::shutdown();
}
pub struct Runtime(Connection);
impl std::ops::Deref for Runtime {
    type Target = Connection;
    fn deref(&self) -> &Connection {
        &self.0
    }
}
impl std::ops::DerefMut for Runtime {
    fn deref_mut(&mut self) -> &mut Connection {
        &mut self.0
    }
}
impl Runtime {
    pub fn start(path: &Path, key: &str, cancel: &AtomicBool) -> Result<Self> {
        Self::start_generation(path, key, cancel, None)
    }
    fn start_generation(
        path: &Path,
        key: &str,
        cancel: &AtomicBool,
        expected: Option<&Turn>,
    ) -> Result<Self> {
        let mut generation = expected.map_or_else(account_generation, Turn::generation);
        let mut args = vec!["--headless", "--no-auto-update", "--stdio"];
        let mut env = Vec::new();
        if !key.is_empty() {
            args.extend([
                "--auth-token-env",
                "COPILOT_SDK_AUTH_TOKEN",
                "--no-auto-login",
            ]);
            env.push(("COPILOT_SDK_AUTH_TOKEN", key));
        }
        let mut runtimes = ACCOUNT_RUNTIMES
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if generation != account_generation() {
            bail!("Copilot account was disconnected");
        }
        runtimes.children.retain(|(_, handle)| handle.live());
        if runtimes.children.is_empty() {
            runtimes.signature = None;
        }
        let signature = auth::signature(path, key);
        let bound_changed = expected
            .and_then(Turn::signature)
            .is_some_and(|old| old != signature);
        if bound_changed
            || runtimes
                .signature
                .as_ref()
                .is_some_and(|old| old != &signature)
        {
            // Original acquire stops its warm SDK when CLI path or token digest
            // changes. This admission lock also excludes a racing new spawn.
            let through = generation;
            generation = through.wrapping_add(1);
            ACCOUNT_GENERATION
                .compare_exchange(through, generation, Ordering::AcqRel, Ordering::Acquire)
                .map_err(|_| anyhow::anyhow!("Copilot account was disconnected"))?;
            let fresh = expected.filter(|turn| !turn.bound());
            if let Some(turn) = fresh {
                turn.adopt_generation(generation);
            }
            let except = fresh.map(Turn::identity);
            cancel_through(through, except);
            for (_, handle) in std::mem::take(&mut runtimes.children) {
                handle.stop();
            }
            session::release_through_except(through, except);
            runtimes.signature = None;
            if expected.is_some() && fresh.is_none() {
                bail!("Copilot account credentials changed; start a new turn");
            }
        }
        if let Some(turn) = expected {
            turn.bind(&signature);
        }
        if generation != account_generation() || cancel.load(Ordering::Acquire) {
            bail!("Copilot account was disconnected or request cancelled");
        }
        let mut runtime = Self(Connection::spawn(
            path,
            &args,
            &env,
            key,
            Framing::ContentLength,
            cancel,
        )?);
        runtimes.signature = Some(signature);
        runtimes.children.push((generation, runtime.stop_handle()));
        drop(runtimes);
        if let Err(error)=runtime.request("connect",json!({"clientInfo":{"applicationName":"Scoria","applicationVersion":env!("CARGO_PKG_VERSION")},"supportedTaskKinds":["agent","client","shell"]}),cancel){
            if error.downcast_ref::<RpcError>().is_some_and(|error|error.code == -32601)||error.to_string().to_lowercase().contains("method not found")||error.to_string().to_lowercase().contains("unhandled method connect"){runtime.request("ping",json!({"message":"openghost"}),cancel)?;}else{return Err(error);}
        }
        Ok(runtime)
    }
}
pub fn candidates(
    custom: &str,
    env: &BTreeMap<String, String>,
    platform: &str,
    home: &Path,
) -> Vec<PathBuf> {
    let mut paths = Vec::new();
    let mut push = |path: PathBuf| {
        if !path.as_os_str().is_empty() && !paths.contains(&path) {
            paths.push(path);
        }
    };
    for path in [
        custom.trim(),
        env.get("COPILOT_CLI_PATH").map_or("", |p| p.trim()),
    ] {
        if !path.is_empty() {
            push(path.into());
        }
    }
    let names: &[&str] = if platform == "win32" {
        &["copilot.exe", "copilot.cmd", "copilot.bat", "copilot"]
    } else {
        &["copilot"]
    };
    for directory in env
        .get("PATH")
        .or_else(|| env.get("Path"))
        .map_or("", String::as_str)
        .split(if platform == "win32" { ';' } else { ':' })
        .filter(|p| !p.is_empty())
    {
        for name in names {
            push(Path::new(directory).join(name));
        }
    }
    if platform == "win32" {
        let local = env
            .get("LOCALAPPDATA")
            .map(PathBuf::from)
            .unwrap_or_else(|| home.join("AppData/Local"));
        let roaming = env
            .get("APPDATA")
            .map(PathBuf::from)
            .unwrap_or_else(|| home.join("AppData/Roaming"));
        push(local.join("Microsoft/WinGet/Links/copilot.exe"));
        push(roaming.join("npm/copilot.cmd"));
        push(home.join(".local/bin/copilot.exe"));
        push(home.join(".copilot/bin/copilot.exe"));
        push(
            env.get("ProgramFiles")
                .or_else(|| env.get("PROGRAMFILES"))
                .map(PathBuf::from)
                .unwrap_or_else(|| "C:\\Program Files".into())
                .join("GitHub Copilot CLI/copilot.exe"),
        );
    } else {
        if platform == "darwin" {
            push("/opt/homebrew/bin/copilot".into());
        }
        push("/usr/local/bin/copilot".into());
        if platform != "darwin" {
            push("/usr/bin/copilot".into());
        }
        push(home.join(".local/bin/copilot"));
        push(home.join(".npm-global/bin/copilot"));
    }
    paths
}

pub fn find_cli(custom: &str) -> Option<PathBuf> {
    if crate::cli_rpc::fixture_cli_only() {
        return crate::cli_rpc::fixture_cli_path(Path::new(custom.trim())).ok();
    }
    let env: BTreeMap<_, _> = std::env::vars().collect();
    let home = env
        .get(if cfg!(windows) { "USERPROFILE" } else { "HOME" })
        .map(PathBuf::from)
        .unwrap_or_default();
    let platform = if cfg!(windows) {
        "win32"
    } else if cfg!(target_os = "macos") {
        "darwin"
    } else {
        "linux"
    };
    candidates(custom, &env, platform, &home)
        .into_iter()
        .find(|path| executable(path))
}

fn executable(path: &Path) -> bool {
    let Ok(metadata) = std::fs::metadata(path) else {
        return false;
    };
    if !metadata.is_file() {
        return false;
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        metadata.permissions().mode() & 0o111 != 0
    }
    #[cfg(not(unix))]
    {
        true
    }
}

pub fn status(config: &crate::providers::ProviderConfig, cancel: &AtomicBool) -> Result<Value> {
    configured_key(config)?;
    let Some(path) = find_cli(&config.base_url) else {
        return Ok(
            json!({"connected":false,"installed":false,"cliPath":"","login":"","authType":"","code":"copilot_cli_missing"}),
        );
    };
    let mut runtime = Runtime::start(&path, &config.api_key, cancel)?;
    let auth = runtime.request("auth.getStatus", json!({}), cancel)?;
    if auth["isAuthenticated"] == true {
        Ok(
            json!({"connected":true,"installed":true,"cliPath":path,"login":auth["login"].as_str().unwrap_or(""),"authType":auth["authType"].as_str().unwrap_or(""),"host":auth["host"].as_str().unwrap_or("")}),
        )
    } else {
        Ok(
            json!({"connected":false,"installed":true,"cliPath":path,"login":"","authType":"","code":if config.api_key.is_empty(){"copilot_not_logged_in"}else{"invalid_token"},"message":redacted(auth["statusMessage"].as_str().unwrap_or(""), &config.api_key)}),
        )
    }
}

pub fn models(
    config: &crate::providers::ProviderConfig,
    cancel: &AtomicBool,
) -> Result<Vec<Value>> {
    configured_key(config)?;
    let path =
        find_cli(&config.base_url).ok_or_else(|| crate::provider_catalog::CatalogueError {
            status: 0,
            code: "copilot_cli_missing".into(),
            message: "GitHub Copilot CLI was not found.".into(),
        })?;
    let mut runtime = Runtime::start(&path, &config.api_key, cancel)?;
    let auth = runtime.request("auth.getStatus", json!({}), cancel)?;
    if auth["isAuthenticated"] != true {
        return Err(crate::provider_catalog::CatalogueError {
            status: 401,
            code: if config.api_key.is_empty() {
                "copilot_not_logged_in"
            } else {
                "invalid_token"
            }
            .into(),
            message: redacted(
                auth["statusMessage"]
                    .as_str()
                    .filter(|s| !s.is_empty())
                    .unwrap_or(if config.api_key.is_empty() {
                        "GitHub Copilot CLI is not signed in."
                    } else {
                        "GitHub token was not accepted by GitHub Copilot."
                    }),
                &config.api_key,
            ),
        }
        .into());
    }
    let reply = runtime.request("models.list", json!({}), cancel)?;
    let list = reply
        .as_array()
        .or_else(|| reply["models"].as_array())
        .context("GitHub Copilot returned no list of models")?;
    Ok(described(list))
}

pub fn described(list: &[Value]) -> Vec<Value> {
    list.iter()
        .filter(|model| {
            model["id"].as_str().is_some_and(|id| !id.is_empty())
                && model["policy"]["state"] != "disabled"
        })
        .map(describe)
        .collect()
}
pub fn describe(model: &Value) -> Value {
    let id = model["id"].as_str().unwrap_or("");
    let lower = id.to_lowercase();
    let provider = model["provider"]["id"]
        .as_str()
        .filter(|s| !s.is_empty())
        .or_else(|| model["provider"]["name"].as_str())
        .unwrap_or("")
        .to_lowercase();
    let group = if provider.contains("anthropic") || lower.starts_with("claude") {
        "Anthropic"
    } else if provider.contains("openai")
        || lower.starts_with("gpt-")
        || lower.starts_with("codex")
        || ["o1", "o3", "o4"]
            .iter()
            .any(|prefix| lower.starts_with(prefix))
    {
        "OpenAI"
    } else if provider.contains("google") || lower.starts_with("gemini") {
        "Google"
    } else if provider.contains("xai") || lower.starts_with("grok") {
        "xAI"
    } else if provider.contains("deepseek") || lower.starts_with("deepseek") {
        "DeepSeek"
    } else if provider.contains("github") || lower.starts_with("raptor") {
        "GitHub"
    } else {
        "GitHub Copilot"
    };
    let raw: Vec<_> = model["supportedReasoningEfforts"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(Value::as_str)
        .filter(|s| !s.is_empty())
        .collect();
    let mut efforts = Vec::new();
    if model["capabilities"]["supports"]["reasoningEffort"] == true && !raw.is_empty() {
        efforts.extend(LEVELS.into_iter().filter(|level| raw.contains(level)));
        efforts.extend(raw.into_iter().filter(|level| !LEVELS.contains(level)));
    }
    let thinking = if efforts.is_empty() {
        efforts.push("none");
        "none"
    } else {
        "levels"
    };
    let wanted = model["defaultReasoningEffort"].as_str().unwrap_or("");
    let default = if efforts.contains(&wanted) {
        wanted
    } else if efforts.contains(&"medium") {
        "medium"
    } else if efforts.contains(&"high") {
        "high"
    } else {
        efforts.last().copied().unwrap_or("none")
    };
    let limits = &model["capabilities"]["limits"];
    let number = |v: &Value| {
        v.as_f64()
            .or_else(|| v.as_str().and_then(|s| s.parse().ok()))
            .or_else(|| v.as_bool().map(|value| if value { 1. } else { 0. }))
            .filter(|n| n.is_finite() && *n != 0.)
    };
    let js_number = |number: f64| {
        if number.fract() == 0. && number >= i64::MIN as f64 && number < i64::MAX as f64 {
            json!(number as i64)
        } else {
            json!(number)
        }
    };
    json!({"id":format!("copilot:{id}"),"provider":"copilot","api":id,"name":model["name"].as_str().filter(|s| !s.is_empty()).unwrap_or(id),"group":group,"context":js_number(number(&limits["max_prompt_tokens"]).or_else(|| number(&limits["max_context_window_tokens"])).unwrap_or(128000.)),"output":js_number(number(&limits["max_output_tokens"]).unwrap_or(0.)),"vision":model["capabilities"]["supports"]["vision"]==true,"tools":true,"efforts":efforts,"defaultEffort":default,"thinking":thinking})
}

fn redacted(message: &str, key: &str) -> String {
    if key.is_empty() {
        message.into()
    } else {
        message.replace(key, "[redacted]")
    }
}

pub(super) fn configured_key(config: &crate::providers::ProviderConfig) -> Result<&str> {
    if config.kind == "copilot-token" && config.api_key.trim().is_empty() {
        bail!(
            "The saved GitHub token is unavailable. Unlock the operating system credential store or enter the token again; the CLI account was not used instead."
        );
    }
    Ok(&config.api_key)
}
