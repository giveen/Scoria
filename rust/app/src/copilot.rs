//! The installed official Copilot CLI owns authentication. This module speaks its
//! Content-Length JSON-RPC protocol; it never exchanges or reads CLI account tokens.
use anyhow::{Context, Result, bail};
use serde_json::{Value, json};
use std::{
    collections::BTreeMap,
    io::{BufRead, BufReader, Read, Write},
    path::{Path, PathBuf},
    process::{Child, Command, Stdio},
    sync::{
        Arc, LazyLock, Mutex, Weak,
        atomic::{AtomicBool, Ordering},
        mpsc,
    },
    time::{Duration, Instant},
};

const RPC_TIMEOUT: Duration = Duration::from_secs(30);
const MAX_FRAME: usize = 32 * 1024 * 1024;
const LEVELS: [&str; 7] = ["none", "minimal", "low", "medium", "high", "xhigh", "max"];
type OwnedChild = Arc<Mutex<Child>>;
static CHILDREN: LazyLock<Mutex<BTreeMap<u32, Weak<Mutex<Child>>>>> =
    LazyLock::new(|| Mutex::new(BTreeMap::new()));
static SHUTTING_DOWN: AtomicBool = AtomicBool::new(false);
mod session;
pub use session::{Turn, complete, format_messages};

/// Called by the application quit hook: workers may still be awaiting a reply or
/// a native approval, so reaping cannot depend on a later provider callback.
pub fn shutdown() {
    SHUTTING_DOWN.store(true, Ordering::Release);
    let children = {
        let mut children = CHILDREN
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        std::mem::take(&mut *children)
            .into_values()
            .filter_map(|child| child.upgrade())
            .collect::<Vec<_>>()
    };
    for child in children {
        let mut child = child
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let _ = child.kill();
        let _ = child.wait();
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

#[derive(Debug)]
struct RpcError {
    code: i64,
    message: String,
}
impl std::fmt::Display for RpcError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.message)
    }
}
impl std::error::Error for RpcError {}

/// One owned CLI. Dropping a cancelled, failed or finished probe always reaps it.
pub struct Runtime {
    child: OwnedChild,
    pid: u32,
    input: mpsc::SyncSender<Vec<u8>>,
    replies: mpsc::Receiver<Result<Value, String>>,
    next: u64,
    pub cli_path: PathBuf,
    secret: String,
}
impl Runtime {
    pub fn start(path: &Path, key: &str, cancel: &AtomicBool) -> Result<Self> {
        if cancel.load(Ordering::Acquire) || SHUTTING_DOWN.load(Ordering::Acquire) {
            bail!("Request cancelled");
        }
        // Serialize process creation with the quit observer so a child cannot be
        // spawned in the gap between its shutdown snapshot and application exit.
        let mut children = CHILDREN
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if SHUTTING_DOWN.load(Ordering::Acquire) {
            bail!("Request cancelled");
        }
        let mut command = Command::new(path);
        command
            .args(["--headless", "--no-auto-update", "--stdio"])
            .env_remove("NODE_DEBUG")
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        if !key.is_empty() {
            command
                .args([
                    "--auth-token-env",
                    "COPILOT_SDK_AUTH_TOKEN",
                    "--no-auto-login",
                ])
                .env("COPILOT_SDK_AUTH_TOKEN", key);
        }
        let mut child = command
            .spawn()
            .context("Start the official GitHub Copilot CLI")?;
        let Some(mut input) = child.stdin.take() else {
            let _ = child.kill();
            let _ = child.wait();
            bail!("Copilot CLI has no input");
        };
        let Some(output) = child.stdout.take() else {
            let _ = child.kill();
            let _ = child.wait();
            bail!("Copilot CLI has no output");
        };
        if let Some(mut stderr) = child.stderr.take() {
            // Drain without retaining credential-bearing diagnostics or blocking the child.
            std::thread::spawn(move || {
                let _ = std::io::copy(&mut stderr, &mut std::io::sink());
            });
        }
        let pid = child.id();
        let child = Arc::new(Mutex::new(child));
        if SHUTTING_DOWN.load(Ordering::Acquire) {
            let mut child = child
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            let _ = child.kill();
            let _ = child.wait();
            bail!("Request cancelled");
        }
        children.insert(pid, Arc::downgrade(&child));
        drop(children);
        let (tx, replies) = mpsc::sync_channel(16);
        let (outbound, writes) = mpsc::sync_channel::<Vec<u8>>(16);
        let failures = tx.clone();
        std::thread::spawn(move || {
            while let Ok(bytes) = writes.recv() {
                if input.write_all(&bytes).and_then(|_| input.flush()).is_err() {
                    let _ = failures.send(Err("Copilot CLI input disconnected".into()));
                    break;
                }
            }
        });
        std::thread::spawn(move || {
            let mut output = BufReader::new(output);
            loop {
                let frame = read_frame(&mut output).map_err(|error| error.to_string());
                let done = frame.is_err();
                if tx.send(frame).is_err() || done {
                    break;
                }
            }
        });
        let mut runtime = Self {
            child,
            pid,
            input: outbound,
            replies,
            next: 1,
            cli_path: path.into(),
            secret: key.into(),
        };
        if let Err(error) = runtime.request("connect", json!({"clientInfo":{"applicationName":"Scoria","applicationVersion":env!("CARGO_PKG_VERSION")},"supportedTaskKinds":["agent","client","shell"]}), cancel) {
            if error.downcast_ref::<RpcError>().is_some_and(|error| error.code == -32601)
                || error.to_string().to_lowercase().contains("method not found")
                || error.to_string().to_lowercase().contains("unhandled method connect") {
                runtime.request("ping", json!({"message":"openghost"}), cancel)?;
            } else { return Err(error); }
        }
        Ok(runtime)
    }
    fn write(&mut self, message: &Value) -> Result<()> {
        let bytes = serde_json::to_vec(message)?;
        if bytes.len() > MAX_FRAME {
            bail!("Copilot request exceeds the size limit");
        }
        let mut frame = format!("Content-Length: {}\r\n\r\n", bytes.len()).into_bytes();
        frame.extend(bytes);
        self.input
            .try_send(frame)
            .map_err(|_| anyhow::anyhow!("Copilot CLI input queue is blocked or closed"))?;
        Ok(())
    }
    pub fn request(&mut self, method: &str, params: Value, cancel: &AtomicBool) -> Result<Value> {
        self.request_timeout(method, params, cancel, RPC_TIMEOUT)
    }
    pub fn request_timeout(
        &mut self,
        method: &str,
        params: Value,
        cancel: &AtomicBool,
        timeout: Duration,
    ) -> Result<Value> {
        let id = self.next;
        self.next = self
            .next
            .checked_add(1)
            .context("Copilot request identifier limit reached")?;
        if cancel.load(Ordering::Acquire) {
            bail!("Request cancelled");
        }
        self.write(&json!({"jsonrpc":"2.0","id":id,"method":method,"params":params}))?;
        let deadline = Instant::now() + timeout;
        loop {
            if cancel.load(Ordering::Acquire) {
                bail!("Request cancelled");
            }
            if Instant::now() >= deadline {
                bail!("Copilot CLI request timed out ({method})");
            }
            match self.replies.recv_timeout(Duration::from_millis(25)) {
                Ok(Ok(reply)) if reply["id"] == id && reply.get("method").is_none() => {
                    if let Some(error) = reply.get("error") {
                        let message = error["message"].as_str().unwrap_or("Copilot CLI RPC error");
                        let message = if self.secret.is_empty() {
                            message.into()
                        } else {
                            message.replace(&self.secret, "[redacted]")
                        };
                        return Err(RpcError {
                            code: error["code"].as_i64().unwrap_or_default(),
                            message,
                        }
                        .into());
                    }
                    return Ok(reply["result"].clone());
                }
                Ok(Ok(reply)) if reply.get("method").is_some() && reply.get("id").is_some() => {
                    self.write(&json!({"jsonrpc":"2.0","id":reply["id"],"error":{"code":-32601,"message":format!("Method not found: {}",reply["method"].as_str().unwrap_or(""))}}))?;
                }
                Ok(Ok(_)) | Err(mpsc::RecvTimeoutError::Timeout) => {}
                Ok(Err(message)) => bail!("Copilot CLI disconnected: {message}"),
                Err(mpsc::RecvTimeoutError::Disconnected) => bail!("Copilot CLI disconnected"),
            }
        }
    }
}
impl Drop for Runtime {
    fn drop(&mut self) {
        let mut child = self
            .child
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let (closed, _) = mpsc::sync_channel(1);
        drop(std::mem::replace(&mut self.input, closed));
        // Let queued cancellation/detach messages flush and EOF end the owned CLI.
        // This transport lives on provider workers, never the GPUI event thread.
        let until = Instant::now() + Duration::from_millis(200);
        let mut exited = false;
        while Instant::now() < until {
            if matches!(child.try_wait(), Ok(Some(_))) {
                exited = true;
                break;
            }
            std::thread::sleep(Duration::from_millis(5));
        }
        // Only this child is owned; never kill by executable name or touch an interactive CLI.
        if !exited {
            let _ = child.kill();
            let _ = child.wait();
        }
        CHILDREN
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .remove(&self.pid);
    }
}

fn read_frame(reader: &mut impl BufRead) -> Result<Value> {
    let mut length = None;
    let mut header_size = 0;
    loop {
        let mut line = Vec::new();
        // Bound before allocating a line: a malicious or broken CLI cannot stream an unbounded header.
        let count = reader.take(8193).read_until(b'\n', &mut line)?;
        if count == 0 {
            bail!("End of stream");
        }
        header_size += count;
        if header_size > 8192 {
            bail!("Copilot frame header is too large");
        }
        if line == b"\r\n" || line == b"\n" {
            break;
        }
        let line = std::str::from_utf8(&line).context("Copilot frame header is not text")?;
        if let Some((name, value)) = line.split_once(':')
            && name.eq_ignore_ascii_case("content-length")
        {
            let parsed: usize = value
                .trim()
                .parse()
                .context("Invalid Copilot Content-Length")?;
            if length.replace(parsed).is_some() {
                bail!("Duplicate Copilot Content-Length");
            }
        }
    }
    let length = length.context("Copilot frame has no Content-Length")?;
    if length > MAX_FRAME {
        bail!("Copilot frame exceeds the size limit");
    }
    let mut body = vec![0; length];
    reader.read_exact(&mut body)?;
    serde_json::from_slice(&body).context("Invalid Copilot frame JSON")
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
    let path = find_cli(&config.base_url).context("GitHub Copilot CLI was not found.")?;
    let mut runtime = Runtime::start(&path, &config.api_key, cancel)?;
    let auth = runtime.request("auth.getStatus", json!({}), cancel)?;
    if auth["isAuthenticated"] != true {
        bail!(
            "{}",
            redacted(
                auth["statusMessage"]
                    .as_str()
                    .filter(|s| !s.is_empty())
                    .unwrap_or(if config.api_key.is_empty() {
                        "GitHub Copilot CLI is not signed in."
                    } else {
                        "GitHub token was not accepted by GitHub Copilot."
                    }),
                &config.api_key
            )
        );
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
