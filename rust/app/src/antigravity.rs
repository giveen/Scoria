//! Official `agy acp` harness integration; authentication and tools stay inside
//! the user's installed CLI. Scoria never reads its OAuth credential files.
use crate::{
    cli_rpc::{Connection, RpcError},
    providers::ProviderConfig,
};
use anyhow::{Result, bail};
use serde_json::{Value, json};
use std::{
    collections::BTreeMap,
    path::{Path, PathBuf},
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    time::{Duration, Instant},
};
pub mod helpers;
mod images;
mod protocol;
mod session;
pub use session::complete;

#[derive(Clone, Default)]
pub struct SessionContext {
    pub key: String,
    pub cwd: PathBuf,
    pub mode: String,
    pub temporary: bool,
    pub saved: Value,
    pub mcp_servers: Vec<Value>,
    pub additional_directories: Vec<PathBuf>,
}
impl std::fmt::Debug for SessionContext {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("SessionContext")
            .field("mode", &self.mode)
            .field("temporary", &self.temporary)
            .field("mcp_servers", &self.mcp_servers.len())
            .field("additional_directories", &self.additional_directories.len())
            .finish_non_exhaustive()
    }
}
#[derive(Clone)]
pub struct Progress(pub Arc<dyn Fn(Value) + Send + Sync>);
pub fn trusted_mcp_servers(configs: &[crate::mcp::McpConfig]) -> Vec<Value> {
    // ACP offers a server wholesale and cannot honor per-tool disabled lists.
    configs.iter().filter(|server|server.enabled && server.trusted && server.disabled_tools.is_empty())
        .filter_map(|server| {
            if server.transport == "stdio" && !server.command.is_empty() {
                Some(json!({"name":server.name,"command":server.command,"args":server.args,"env":server.env}))
            } else if matches!(server.transport.as_str(),"http"|"streamable-http") && !server.url.is_empty() {
                Some(json!({"name":server.name,"url":server.url,"headers":server.headers}))
            } else {None}
        }).collect()
}
impl std::fmt::Debug for Progress {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Antigravity progress callback")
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
        helpers::trim(custom),
        env.get("ANTIGRAVITY_CLI_PATH")
            .map_or("", |path| helpers::trim(path)),
    ] {
        if !path.is_empty() {
            push(path.into());
        }
    }
    let names: &[&str] = if platform == "win32" {
        &["agy.exe", "agy.cmd", "agy.bat", "agy"]
    } else {
        &["agy"]
    };
    for dir in env
        .get("PATH")
        .filter(|path| !path.is_empty())
        .or_else(|| env.get("Path"))
        .map_or("", String::as_str)
        .split(if platform == "win32" { ';' } else { ':' })
        .filter(|dir| !dir.is_empty())
    {
        for name in names {
            push(Path::new(dir).join(name));
        }
    }
    if platform == "win32" {
        push(
            env.get("LOCALAPPDATA")
                .map(PathBuf::from)
                .unwrap_or_else(|| home.join("AppData/Local"))
                .join("agy/agy.exe"),
        );
        push(home.join(".local/bin/agy.exe"));
    } else {
        if platform == "darwin" {
            push("/opt/homebrew/bin/agy".into());
        }
        push("/usr/local/bin/agy".into());
        if platform != "darwin" {
            push("/usr/bin/agy".into());
        }
        push(home.join(".local/bin/agy"));
    }
    paths
}
pub fn find_cli(custom: &str) -> Option<PathBuf> {
    if crate::cli_rpc::fixture_cli_only() {
        return crate::cli_rpc::fixture_cli_path(Path::new(custom.trim())).ok();
    }
    let env = std::env::vars().collect::<BTreeMap<_, _>>();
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
        .find(|path| {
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
        })
}

struct Runtime {
    rpc: Arc<protocol::Client>,
    agent: Value,
    active: Option<String>,
    subscription: Option<protocol::Subscription>,
    secret: String,
    commands: Vec<Value>,
    size: u64,
    used: u64,
}
impl Runtime {
    fn start(config: &ProviderConfig, cancel: &AtomicBool) -> Result<Self> {
        let rpc = protocol::Client::acquire(config, cancel)?;
        let agent = rpc.agent(cancel)?;
        Ok(Self {
            rpc,
            agent,
            active: None,
            subscription: None,
            secret: config.api_key.clone(),
            commands: Vec::new(),
            size: 0,
            used: 0,
        })
    }
    fn handle(&mut self, message: Value, progress: &mut impl FnMut(Value)) -> Result<()> {
        if message["method"] != "session/update"
            || !self
                .active
                .as_deref()
                .is_some_and(|id| message["params"]["sessionId"] == id)
        {
            return Ok(());
        }
        let update = &message["params"]["update"];
        match update["sessionUpdate"].as_str().unwrap_or("") {
            "available_commands_update" => {
                self.commands = helpers::commands(update);
                if !self.commands.is_empty() {
                    progress(json!({"type":"commands","commands":self.commands}));
                }
            }
            "usage_update" => {
                if let Some(size) = positive_round(&update["size"]) {
                    self.size = size;
                }
                if let Some(used) = positive_round(&update["used"]) {
                    self.used = used;
                }
            }
            "agent_message_chunk" => {
                let text = helpers::chunk_text(update);
                if !text.is_empty() {
                    progress(json!({"type":"content","delta":text}));
                }
                progress(
                    json!({"type":"images","images":helpers::image_blocks(&update["content"])}),
                );
            }
            "agent_thought_chunk" => {
                let text = helpers::chunk_text(update);
                if !text.is_empty() {
                    progress(json!({"type":"reasoning","delta":text}));
                }
            }
            kind if kind.starts_with("tool_call") || kind == "plan" => {
                let name = helpers::or_empty(&update["name"]);
                let title = helpers::or_empty(&update["title"]);
                let mut event = json!({"type":"activity","calling":true,"update":update});
                if !name.is_empty() || !title.is_empty() {
                    event["tool"] = json!({"name":helpers::cut(&name,80),"title":helpers::cut(&title,160),"kind":helpers::cut(&helpers::or_empty(&update["kind"]),40),"status":helpers::cut(&helpers::or_empty(&update["status"]),40)});
                }
                progress(event);
            }
            _ => {}
        }
        Ok(())
    }
    fn activate(&mut self, id: &str, cancel: &AtomicBool) -> Result<()> {
        self.subscription = Some(self.rpc.subscribe(id, cancel)?);
        self.active = Some(id.into());
        Ok(())
    }
    fn call(
        &mut self,
        method: &str,
        params: Value,
        timeout: Option<Duration>,
        cancel: &AtomicBool,
        progress: &mut impl FnMut(Value),
    ) -> Result<Value> {
        let rpc = self.rpc.clone();
        let secret = self.secret.clone();
        let mut subscription = self.subscription.take();
        let result = rpc.call(
            method,
            params,
            protocol::Call {
                timeout,
                cancel,
                secret: &secret,
            },
            subscription.as_mut(),
            |message| self.handle(message, progress),
        );
        self.subscription = subscription;
        result
    }
    fn peek(&mut self, id: &str, cancel: &AtomicBool) -> Result<()> {
        self.activate(id, cancel)?;
        self.commands.clear();
        self.size = 0;
        let until = Instant::now() + Duration::from_millis(450);
        while Instant::now() < until {
            if cancel.load(Ordering::Acquire) {
                self.subscription = None;
                self.active = None;
                bail!("Request cancelled");
            }
            if let Some(mut subscription) = self.subscription.take() {
                let result = subscription.drain(&mut |message| self.handle(message, &mut |_| {}));
                self.subscription = Some(subscription);
                result?;
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        self.subscription = None;
        self.active = None;
        Ok(())
    }
    fn close(&mut self, id: &str) {
        self.subscription = None;
        self.active = None;
        let _ = self.call(
            "session/close",
            json!({"sessionId":id}),
            Some(Duration::from_secs(3)),
            &AtomicBool::new(false),
            &mut |_| {},
        );
        self.subscription = None;
        self.active = None;
    }
}
pub fn stop() {
    protocol::stop();
}
pub fn disconnect() {
    protocol::disconnect();
}
fn positive_round(value: &Value) -> Option<u64> {
    value
        .as_f64()
        .filter(|value| value.is_finite() && *value > 0.)
        .map(|value| value.round() as u64)
}
fn auth_error(error: &anyhow::Error) -> bool {
    error
        .downcast_ref::<RpcError>()
        .is_some_and(|error| error.code == -32000)
        || error
            .downcast_ref::<protocol::Failure>()
            .is_some_and(|error| error.code == Some(-32000))
        || error
            .to_string()
            .to_ascii_lowercase()
            .contains("authenticat")
}
fn home() -> PathBuf {
    std::env::var_os(if cfg!(windows) { "USERPROFILE" } else { "HOME" })
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("."))
}
pub fn status(config: &ProviderConfig, cancel: &AtomicBool) -> Result<Value> {
    let Some(path) = find_cli(&config.base_url) else {
        return Ok(
            json!({"connected":false,"installed":false,"cliPath":"","code":"antigravity_cli_missing"}),
        );
    };
    let mut runtime = Runtime::start(config, cancel)?;
    let reply = runtime.call(
        "session/new",
        json!({"cwd":home(),"mcpServers":[]}),
        Some(Duration::from_secs(30)),
        cancel,
        &mut |_| {},
    );
    match reply {
        Ok(reply) => {
            let id = reply["sessionId"].as_str().unwrap_or("");
            if !id.is_empty() {
                let seen = runtime.peek(id, cancel);
                runtime.close(id);
                seen?;
            }
            let tier = &reply["_meta"]["antigravity"]["tier"];
            Ok(
                json!({"connected":true,"installed":true,"cliPath":path,"tier":if tier["name"].as_str().is_some_and(|name|!name.is_empty()){json!({"name":tier["name"],"id":tier["id"].as_str().unwrap_or(""),"upgradeUri":tier["upgradeUri"].as_str().unwrap_or("")})}else{Value::Null},"commands":runtime.commands}),
            )
        }
        Err(error) if auth_error(&error) => Ok(
            json!({"connected":false,"installed":true,"cliPath":path,"code":"antigravity_not_logged_in"}),
        ),
        Err(error) => Err(error),
    }
}
pub fn login(
    config: &ProviderConfig,
    method: &str,
    key: &str,
    cancel: &AtomicBool,
) -> Result<Value> {
    let method = if [
        "gemini-api-key",
        "oauth-personal",
        "oauth-business",
        "agent-platform",
    ]
    .contains(&method)
    {
        method
    } else {
        "gemini-api-key"
    };
    if method == "gemini-api-key" && key.trim().is_empty() {
        return Ok(
            json!({"connected":false,"code":"antigravity_no_key","message":"An API key is needed."}),
        );
    }
    let mut private = config.clone();
    private.api_key = String::from_utf16_lossy(&key.encode_utf16().take(512).collect::<Vec<_>>());
    let mut runtime = Runtime::start(&private, cancel)?;
    let mut params = json!({"methodId":method});
    if !key.is_empty() {
        params["_meta"] = json!({"apiKey":private.api_key});
    }
    match runtime.call(
        "authenticate",
        params,
        Some(Duration::from_secs(30)),
        cancel,
        &mut |_| {},
    ) {
        Err(error) if auth_error(&error) => {
            return Ok(
                json!({"connected":false,"code":"antigravity_auth_failed","message":error.to_string()}),
            );
        }
        Err(error) => return Err(error),
        Ok(_) => {}
    }
    let reply = runtime.call(
        "session/new",
        json!({"cwd":home(),"mcpServers":[]}),
        Some(Duration::from_secs(30)),
        cancel,
        &mut |_| {},
    );
    match reply {
        Ok(reply) => {
            let id = reply["sessionId"].as_str().unwrap_or("");
            if !id.is_empty() {
                let seen = runtime.peek(id, cancel);
                runtime.close(id);
                seen?;
            }
            Ok(
                json!({"connected":true,"authenticated":true,"installed":true,"cliPath":runtime.rpc.cli_path,"commands":runtime.commands,"tier":reply["_meta"]["antigravity"]["tier"]}),
            )
        }
        Err(error) if auth_error(&error) => Ok(
            json!({"connected":false,"authenticated":false,"installed":true,"code":"antigravity_not_logged_in"}),
        ),
        Err(error) => Err(error),
    }
}
pub fn account(config: &ProviderConfig, cancel: &AtomicBool) -> Result<Option<Value>> {
    let Some(path) = find_cli(&config.base_url) else {
        return Ok(None);
    };
    let output = match Connection::capture(
        &path,
        &["usage"],
        cancel,
        Duration::from_secs(15),
        65536,
        true,
    ) {
        Ok(output) => output,
        Err(error) if cancel.load(Ordering::Acquire) => return Err(error),
        Err(_) => return Ok(None),
    };
    let limits = helpers::parse_usage(&output);
    Ok((!limits.is_empty()).then(|| json!({"limits":limits})))
}
pub fn models(config: &ProviderConfig, cancel: &AtomicBool) -> Result<Vec<Value>> {
    let mut runtime = Runtime::start(config, cancel)?;
    let reply = runtime
        .call(
            "session/new",
            json!({"cwd":home(),"mcpServers":[]}),
            Some(Duration::from_secs(30)),
            cancel,
            &mut |_| {},
        )
        .map_err(|error| {
            if auth_error(&error) {
                anyhow::anyhow!(
                    "Antigravity CLI is not signed in. Run agy in your terminal once to sign in."
                )
            } else {
                error
            }
        })?;
    let id = reply["sessionId"].as_str().unwrap_or("");
    if !id.is_empty() {
        let seen = runtime.peek(id, cancel);
        runtime.close(id);
        seen?;
    }
    let offered = helpers::offered_models(&reply, runtime.size as f64);
    if !offered.is_empty() {
        return Ok(offered);
    }
    let output = Connection::capture(
        &runtime.rpc.cli_path,
        &["models"],
        cancel,
        Duration::from_secs(15),
        1024 * 1024,
        false,
    )?;
    let listed = helpers::listed_models(&output);
    if listed.is_empty() {
        bail!("Antigravity CLI returned no list of models");
    }
    Ok(listed)
}

// Persistent chat-session streaming is implemented below this account/probe layer.
