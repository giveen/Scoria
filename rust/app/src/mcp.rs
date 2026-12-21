//! Native MCP client. Imported commands remain inert until explicitly trusted.
#![expect(
    deprecated,
    reason = "Preserve roots and logging support for the reference app's legacy MCP servers"
)]
use anyhow::{Context, Result, bail};
use rmcp::{
    ClientHandler, Peer, RoleClient, ServiceExt,
    model::{ClientConfig, ClientRequest, ListRootsResult},
    service::{NotificationContext, PeerRequestOptions, RequestContext, RunningService},
    transport::{
        StreamableHttpClientTransport, TokioChildProcess,
        streamable_http_client::StreamableHttpClientTransportConfig,
    },
};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::{
    collections::{BTreeMap, HashMap, HashSet, VecDeque},
    path::PathBuf,
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, AtomicU64, Ordering},
    },
    time::Duration,
};
use tokio::{process::Command, runtime::Runtime};
pub mod manager;
pub mod settings;
mod sse;

/// Match the SDK's safe inherited stdio environment before explicit server overrides.
pub fn default_environment_for(
    platform: &str,
    environment: impl IntoIterator<Item = (String, String)>,
) -> BTreeMap<String, String> {
    let keys: &[&str] = if platform == "win32" {
        &[
            "APPDATA",
            "HOMEDRIVE",
            "HOMEPATH",
            "LOCALAPPDATA",
            "PATH",
            "PROCESSOR_ARCHITECTURE",
            "SYSTEMDRIVE",
            "SYSTEMROOT",
            "TEMP",
            "USERNAME",
            "USERPROFILE",
            "PROGRAMFILES",
        ]
    } else {
        &["HOME", "LOGNAME", "PATH", "SHELL", "TERM", "USER"]
    };
    environment
        .into_iter()
        .filter_map(|(key, value)| {
            let key = if platform == "win32" {
                key.to_ascii_uppercase()
            } else {
                key
            };
            (keys.contains(&key.as_str()) && !value.starts_with("()")).then_some((key, value))
        })
        .collect()
}
fn default_environment(
    environment: impl IntoIterator<Item = (String, String)>,
) -> BTreeMap<String, String> {
    default_environment_for(if cfg!(windows) { "win32" } else { "posix" }, environment)
}

fn enabled() -> bool {
    true
}

#[derive(Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct McpConfig {
    pub id: String,
    pub name: String,
    #[serde(default = "enabled")]
    pub enabled: bool,
    /// Set only by a deliberate user connection/import approval action.
    pub trusted: bool,
    pub transport: String,
    pub command: String,
    pub args: Vec<String>,
    pub env: BTreeMap<String, String>,
    pub cwd: String,
    pub url: String,
    pub headers: BTreeMap<String, String>,
    #[serde(rename = "disabledTools", alias = "disabled_tools")]
    pub disabled_tools: Vec<String>,
    pub source: String,
}

impl Default for McpConfig {
    fn default() -> Self {
        Self {
            id: uuid::Uuid::new_v4().to_string(),
            name: "MCP Server".into(),
            enabled: true,
            trusted: false,
            transport: "stdio".into(),
            command: String::new(),
            args: Vec::new(),
            env: BTreeMap::new(),
            cwd: String::new(),
            url: String::new(),
            headers: BTreeMap::new(),
            disabled_tools: Vec::new(),
            source: String::new(),
        }
    }
}

impl std::fmt::Debug for McpConfig {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("McpConfig")
            .field("id", &self.id)
            .field("name", &self.name)
            .field("enabled", &self.enabled)
            .field("trusted", &self.trusted)
            .field("transport", &self.transport)
            .finish_non_exhaustive()
    }
}

#[derive(Clone)]
struct Handler {
    info: ClientConfig,
    roots: Vec<Value>,
    events: Arc<Mutex<VecDeque<Value>>>,
    revision: Arc<AtomicU64>,
    catalogue_revisions: Arc<[AtomicU64; 3]>,
}

impl Handler {
    fn event(&self, event: Value) {
        if let Some(index) = match event["type"].as_str() {
            Some("tools_changed") => Some(0),
            Some("resources_changed") => Some(1),
            Some("prompts_changed") => Some(2),
            _ => None,
        } {
            self.catalogue_revisions[index].fetch_add(1, Ordering::AcqRel);
        }
        self.revision.fetch_add(1, Ordering::AcqRel);
        if let Ok(mut events) = self.events.lock() {
            while events.len() >= 64 {
                events.pop_front();
            }
            events.push_back(event);
        }
    }
}

impl ClientHandler for Handler {
    fn get_info(&self) -> ClientConfig {
        self.info.clone()
    }
    async fn list_roots(
        &self,
        _context: RequestContext<RoleClient>,
    ) -> std::result::Result<ListRootsResult, rmcp::ErrorData> {
        serde_json::from_value(json!({"roots":self.roots}))
            .map_err(|error| rmcp::ErrorData::internal_error(error.to_string(), None))
    }
    async fn on_tool_list_changed(&self, _context: NotificationContext<RoleClient>) {
        self.event(json!({"type":"tools_changed"}));
    }
    async fn on_resource_list_changed(&self, _context: NotificationContext<RoleClient>) {
        self.event(json!({"type":"resources_changed"}));
    }
    async fn on_prompt_list_changed(&self, _context: NotificationContext<RoleClient>) {
        self.event(json!({"type":"prompts_changed"}));
    }
    async fn on_logging_message(
        &self,
        params: rmcp::model::LoggingMessageNotificationParam,
        _context: NotificationContext<RoleClient>,
    ) {
        self.event(json!({"type":"log","data":params}));
    }
}

/// Share through `Arc<McpClient>`; calls may run concurrently on worker threads.
/// The runtime continues receiving server notifications between blocking calls.
pub struct McpClient {
    runtime: Mutex<Option<Runtime>>,
    teardown: Mutex<()>,
    closed: AtomicBool,
    owner_cancel: std::sync::OnceLock<Arc<AtomicBool>>,
    disabled: Mutex<HashSet<String>>,
    label: Mutex<String>,
    service: Mutex<Option<RunningService<RoleClient, Handler>>>,
    peer: Peer<RoleClient>,
    config: McpConfig,
    active_transport: String,
    events: Arc<Mutex<VecDeque<Value>>>,
    revision: Arc<AtomicU64>,
    catalogue_revisions: Arc<[AtomicU64; 3]>,
}

impl McpClient {
    pub fn connect(config: McpConfig, roots: Vec<PathBuf>) -> Result<Self> {
        Self::connect_cancellable(config, roots, &AtomicBool::new(false))
    }
    pub fn connect_cancellable(
        config: McpConfig,
        roots: Vec<PathBuf>,
        cancel: &AtomicBool,
    ) -> Result<Self> {
        if cancel.load(Ordering::Acquire) {
            bail!("MCP connection cancelled");
        }
        if !config.enabled {
            bail!("MCP server is disabled");
        }
        if !config.trusted {
            bail!("Approve this MCP server before connecting or running its command");
        }
        if config.id.trim().is_empty() {
            bail!("MCP server identifier is empty");
        }
        let events = Arc::new(Mutex::new(VecDeque::new()));
        let revision = Arc::new(AtomicU64::new(0));
        let catalogue_revisions = Arc::new(std::array::from_fn(|_| AtomicU64::new(0)));
        let roots=roots.iter().map(|root| {
            let root=std::fs::canonicalize(root).context("MCP root folder does not exist")?;
            let uri=reqwest::Url::from_file_path(&root).map_err(|_|anyhow::anyhow!("MCP root is not an absolute path"))?;
                Ok(json!({"uri":uri.to_string(),"name":root.file_name().map(|v|v.to_string_lossy().into_owned()).unwrap_or_default()}))
        }).collect::<Result<Vec<_>>>()?;
        let info: ClientConfig = serde_json::from_value(
            json!({"protocolVersion":"2025-06-18","capabilities":{"roots":{"listChanged":true}},"clientInfo":{"name":"Scoria","version":env!("CARGO_PKG_VERSION")}}),
        )?;
        let handler = Handler {
            info,
            roots,
            events: events.clone(),
            revision: revision.clone(),
            catalogue_revisions: catalogue_revisions.clone(),
        };
        let runtime = tokio::runtime::Builder::new_multi_thread()
            .worker_threads(2)
            .enable_all()
            .build()?;
        let mut active_transport = config.transport.clone();
        let service=runtime.block_on(async {
            let connection=async {
                match config.transport.as_str() {
                    "stdio"=> {
                        if config.command.trim().is_empty() { bail!("MCP server command is empty"); }
                        let mut command=Command::new(&config.command);
                        let inherited=std::env::vars_os().filter_map(|(key,value)|Some((key.into_string().ok()?,value.into_string().ok()?)));
                        command.args(&config.args).env_clear().envs(default_environment(inherited)).envs(&config.env).kill_on_drop(true);
                        if !config.cwd.is_empty() { command.current_dir(&config.cwd); }
                        let (transport,stderr)=TokioChildProcess::builder(command).stderr(std::process::Stdio::piped()).max_line_length(16*1024*1024).spawn().context("Start MCP server process")?;
                        if let Some(stderr)=stderr {
                            let handler=handler.clone();
                            tokio::spawn(async move {
                                use tokio::io::AsyncReadExt;
                                let mut stderr=stderr;
                                let mut bytes=[0;4096];
                                while let Ok(n)=stderr.read(&mut bytes).await {
                                    if n==0 {break;}
                                    for line in String::from_utf8_lossy(&bytes[..n]).split('\n').map(|line|line.trim_end_matches('\r')).filter(|line|!line.is_empty()) {
                                        handler.event(json!({"type":"stderr","text":line}));
                                    }
                                }
                            });
                        }
                        Ok(handler.serve(transport).await?)
                    },
                    "http"|"auto"=> {
                        let url=reqwest::Url::parse(&config.url).context("MCP server address is invalid")?;
                        if !["http","https"].contains(&url.scheme()) || !url.username().is_empty() || url.password().is_some() { bail!("MCP server address must be HTTP(S) without embedded credentials"); }
                        let mut headers=HashMap::new();
                        for (name,value) in &config.headers {
                            headers.insert(name.parse::<reqwest::header::HeaderName>().context("Invalid MCP header name")?,value.parse::<reqwest::header::HeaderValue>().context("Invalid MCP header value")?);
                        }
                        let transport=StreamableHttpClientTransport::from_config(StreamableHttpClientTransportConfig::with_uri(config.url.clone()).custom_headers(headers.clone()));
                        let http=tokio::time::timeout(Duration::from_secs(20),handler.clone().serve(transport)).await;
                        match http {
                            Ok(Ok(service)) => { active_transport = "http".into(); Ok(service) },
                            result if config.transport == "auto" => {
                                drop(result);
                                let transport=sse::Sse::connect(url,headers.into_iter().collect()).await?;
                                active_transport = "sse".into();
                                Ok(handler.serve(transport).await?)
                            },
                            Ok(Err(error)) => Err(error.into()),
                            Err(_) => bail!("MCP connection timed out"),
                        }
                    },
                    "sse"=> {
                        let url=reqwest::Url::parse(&config.url).context("MCP server address is invalid")?;
                        if !["http","https"].contains(&url.scheme()) || !url.username().is_empty() || url.password().is_some() { bail!("MCP server address must be HTTP(S) without embedded credentials"); }
                        let mut headers=reqwest::header::HeaderMap::new();
                        for (name,value) in &config.headers { headers.insert(name.parse::<reqwest::header::HeaderName>().context("Invalid MCP header name")?,value.parse::<reqwest::header::HeaderValue>().context("Invalid MCP header value")?); }
                        let transport=sse::Sse::connect(url,headers).await?;
                        Ok(handler.serve(transport).await?)
                    },
                    other=>bail!("Unsupported MCP transport {other}"),
                }
            };
            tokio::pin!(connection);
            let deadline=tokio::time::sleep(Duration::from_secs(if config.transport == "auto" {40} else {20}));
            tokio::pin!(deadline);
            let mut tick=tokio::time::interval(Duration::from_millis(25));
            loop {
                tokio::select! {
                    biased;
                    _=tick.tick()=>if cancel.load(Ordering::Acquire){bail!("MCP connection cancelled");},
                    result=&mut connection=>return result,
                    _=&mut deadline=>bail!("MCP connection timed out"),
                }
            }
        })?;
        let peer = service.peer().clone();
        let disabled = config.disabled_tools.iter().cloned().collect();
        let label = config.name.clone();
        Ok(Self {
            runtime: Mutex::new(Some(runtime)),
            teardown: Mutex::new(()),
            closed: AtomicBool::new(false),
            owner_cancel: std::sync::OnceLock::new(),
            disabled: Mutex::new(disabled),
            label: Mutex::new(label),
            service: Mutex::new(Some(service)),
            peer,
            config,
            active_transport,
            events,
            revision,
            catalogue_revisions,
        })
    }

    fn runtime(&self) -> Result<tokio::runtime::Handle> {
        self.runtime
            .lock()
            .map_err(|_| anyhow::anyhow!("MCP runtime lock poisoned"))?
            .as_ref()
            .map(|runtime| runtime.handle().clone())
            .context("MCP client is closed")
    }

    fn request(&self, method: &str, params: Value, cancel: &AtomicBool) -> Result<Value> {
        if cancel.load(Ordering::Acquire) || self.is_closed() {
            bail!("MCP request cancelled");
        }
        let request: ClientRequest =
            serde_json::from_value(json!({"method":method,"params":params}))
                .context("Invalid MCP request parameters")?;
        self.runtime()?.block_on(async {
            let mut request=self.peer.send_cancellable_request(request,PeerRequestOptions::with_timeout(Duration::from_secs(120))).await?;
            let deadline=tokio::time::Instant::now()+Duration::from_secs(120);
            let mut tick=tokio::time::interval(Duration::from_millis(25));
            loop {
                tokio::select! {
                    response=&mut request.rx=> return Ok(serde_json::to_value(response.context("MCP connection closed")??)?),
                    _=tick.tick()=> {
                        let cancelled=cancel.load(Ordering::Acquire) || self.is_closed();
                        if cancelled || tokio::time::Instant::now()>=deadline {
                            let reason=if cancelled {"MCP request cancelled"} else {"MCP request timed out"};
                            let _=tokio::time::timeout(Duration::from_secs(1),request.cancel(Some(reason.into()))).await;
                            bail!("{reason}");
                        }
                    }
                }
            }
        })
    }

    fn list(&self, method: &str, field: &str, cancel: &AtomicBool) -> Result<Vec<Value>> {
        let mut params = json!({});
        let mut all = Vec::new();
        let mut cursors = HashSet::new();
        for _ in 0..100 {
            let result = self.request(method, params, cancel)?;
            let items = result
                .get(field)
                .and_then(Value::as_array)
                .context("MCP list reply has no item list")?;
            all.extend(items.iter().cloned());
            match result.get("nextCursor").and_then(Value::as_str) {
                Some(cursor) if !cursor.is_empty() => {
                    if !cursors.insert(cursor.to_owned()) {
                        bail!("MCP server repeated a pagination cursor");
                    }
                    params = json!({"cursor":cursor});
                }
                _ => return Ok(all),
            }
        }
        bail!("MCP server exceeded the 100-page discovery limit")
    }

    pub fn tools(&self, cancel: &AtomicBool) -> Result<Vec<Value>> {
        let mut tools = self.list("tools/list", "tools", cancel)?;
        let disabled = self
            .disabled
            .lock()
            .map_err(|_| anyhow::anyhow!("MCP tool admission lock poisoned"))?;
        tools.retain(|tool| {
            !disabled
                .iter()
                .any(|name| tool["name"].as_str() == Some(name.as_str()))
        });
        Ok(tools)
    }
    pub fn all_tools(&self, cancel: &AtomicBool) -> Result<Vec<Value>> {
        self.list("tools/list", "tools", cancel)
    }
    pub fn set_disabled_tools(&self, names: &[String]) -> Result<()> {
        *self
            .disabled
            .lock()
            .map_err(|_| anyhow::anyhow!("MCP tool admission lock poisoned"))? =
            names.iter().cloned().collect();
        Ok(())
    }
    pub fn set_metadata(&self, name: &str, disabled: &[String]) -> Result<()> {
        *self
            .label
            .lock()
            .map_err(|_| anyhow::anyhow!("MCP label lock poisoned"))? = name.into();
        self.set_disabled_tools(disabled)
    }
    pub fn resources(&self, cancel: &AtomicBool) -> Result<Vec<Value>> {
        self.list("resources/list", "resources", cancel)
    }
    pub fn resource_templates(&self, cancel: &AtomicBool) -> Result<Vec<Value>> {
        self.list("resources/templates/list", "resourceTemplates", cancel)
    }
    pub fn prompts(&self, cancel: &AtomicBool) -> Result<Vec<Value>> {
        self.list("prompts/list", "prompts", cancel)
    }
    pub fn call_tool(&self, name: &str, args: Value, cancel: &AtomicBool) -> Result<Value> {
        if name.is_empty()
            || self
                .disabled
                .lock()
                .map_err(|_| anyhow::anyhow!("MCP tool admission lock poisoned"))?
                .contains(name)
        {
            bail!("MCP tool is disabled or has no name");
        }
        if !args.is_object() {
            bail!("MCP tool arguments must be an object");
        }
        self.request("tools/call", json!({"name":name,"arguments":args}), cancel)
    }
    pub fn read_resource(&self, uri: &str, cancel: &AtomicBool) -> Result<Value> {
        self.request("resources/read", json!({"uri":uri}), cancel)
    }
    pub fn get_prompt(&self, name: &str, args: Value, cancel: &AtomicBool) -> Result<Value> {
        self.request("prompts/get", json!({"name":name,"arguments":args}), cancel)
    }
    pub fn revision(&self) -> u64 {
        self.revision.load(Ordering::Acquire)
    }
    pub fn catalogue_revisions(&self) -> [u64; 3] {
        std::array::from_fn(|index| self.catalogue_revisions[index].load(Ordering::Acquire))
    }
    /// Revoke admission before scheduling potentially slow off-UI teardown.
    pub fn close_admission(&self) {
        self.closed.store(true, Ordering::Release);
    }
    pub fn is_closed(&self) -> bool {
        self.closed.load(Ordering::Acquire)
            || self
                .owner_cancel
                .get()
                .is_some_and(|cancel| cancel.load(Ordering::Acquire))
            || self.peer.is_transport_closed()
    }
    pub fn bind_owner_cancel(&self, cancel: Arc<AtomicBool>) -> Result<()> {
        if let Some(owner) = self.owner_cancel.get() {
            if !Arc::ptr_eq(owner, &cancel) {
                bail!("MCP client already belongs to another service");
            }
        } else if self.owner_cancel.set(cancel).is_err() {
            bail!("MCP client owner changed concurrently");
        }
        Ok(())
    }
    pub fn events(&self) -> Result<Vec<Value>> {
        Ok(self
            .events
            .lock()
            .map_err(|_| anyhow::anyhow!("MCP events lock poisoned"))?
            .drain(..)
            .collect())
    }
    pub fn snapshot(&self) -> Result<Value> {
        let info = self.peer.peer_info();
        let name = self
            .label
            .lock()
            .map_err(|_| anyhow::anyhow!("MCP label lock poisoned"))?
            .clone();
        Ok(
            json!({"id":self.config.id,"name":name,"status":if self.is_closed() {"disconnected"} else {"connected"},"activeTransport":if self.is_closed(){""}else{&self.active_transport},"serverInfo":info.as_ref().map(|value|&value.server_info),"capabilities":info.as_ref().map(|value|&value.capabilities),"revision":self.revision()}),
        )
    }
    pub fn disconnect(&self) -> Result<()> {
        self.close_admission();
        let _teardown = self
            .teardown
            .lock()
            .map_err(|_| anyhow::anyhow!("MCP teardown lock poisoned"))?;
        let service = self
            .service
            .lock()
            .map_err(|_| anyhow::anyhow!("MCP service lock poisoned"))?
            .take();
        let result = if let Some(mut service) = service {
            self.runtime()?
                .block_on(async { service.close_with_timeout(Duration::from_secs(4)).await })
                .map(|_| ())
                .map_err(anyhow::Error::from)
        } else {
            Ok(())
        };
        if let Some(runtime) = self
            .runtime
            .lock()
            .map_err(|_| anyhow::anyhow!("MCP runtime lock poisoned"))?
            .take()
        {
            runtime.shutdown_timeout(Duration::from_secs(1));
        }
        result
    }
}

impl Drop for McpClient {
    fn drop(&mut self) {
        let _ = self.disconnect();
    }
}

pub fn tool_name(server: &str, tool: &str) -> String {
    fn slug(value: &str) -> String {
        let mut out = String::new();
        let mut separator = false;
        for c in value.trim().chars() {
            if c.is_ascii_alphanumeric() || c == '_' || c == '-' {
                out.push(c);
                separator = false;
            } else if !separator {
                out.push('_');
                separator = true;
            }
        }
        let out = out.trim_matches('_');
        if out.is_empty() {
            "server".into()
        } else {
            out.into()
        }
    }
    format!("mcp__{}__{}", slug(server), slug(tool))
}
