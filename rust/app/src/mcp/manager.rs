//! One profile-owned MCP service shared by main, split and Quick windows.
//! All protocol, persistence and teardown work stays on owned worker threads.
use super::{McpClient, McpConfig};
use crate::store::Store;
use anyhow::{Context, Result, ensure};
use serde_json::{Value, json};
use std::{
    collections::{BTreeMap, BTreeSet},
    path::PathBuf,
    sync::{
        Arc, Mutex, OnceLock, Weak,
        atomic::{AtomicBool, AtomicU64, Ordering},
        mpsc::{self, Receiver, RecvTimeoutError, SyncSender},
    },
    thread::{self, JoinHandle},
    time::Duration,
};
mod actor;
#[cfg(test)]
mod tests;
use actor::{Actor, Row};
fn present(value: Option<&Value>) -> Option<Value> {
    value
        .filter(|value| crate::js_value::truthy(value))
        .cloned()
}

#[derive(Clone)]
pub struct Snapshot {
    pub configs: Arc<Vec<McpConfig>>,
    pub clients: BTreeMap<String, Arc<McpClient>>,
    pub runtimes: BTreeMap<String, Arc<Value>>,
    pub value: Value,
    pub operation_error: String,
}
impl Snapshot {
    fn build(configs: &[McpConfig], rows: &BTreeMap<String, Row>, error: String) -> Self {
        let mut clients = BTreeMap::new();
        let mut servers = vec![];
        let mut tools = vec![];
        let mut resources = vec![];
        let mut prompts = vec![];
        let mut used = BTreeSet::new();
        let mut runtimes = BTreeMap::new();
        for config in configs {
            let mut row = rows.get(&config.id).cloned().unwrap_or_default();
            if row.runtime["status"] == "connected"
                && row.client.as_ref().is_some_and(|client| client.is_closed())
            {
                row.runtime["status"] = json!("disconnected");
                row.runtime["activeTransport"] = json!("");
            }
            let mut server = serde_json::to_value(config).expect("typed MCP config");
            for (key, value) in row.runtime.as_object().expect("typed MCP runtime") {
                server[key] = value.clone();
            }
            let mut inspect = row.runtime.clone();
            inspect["id"] = json!(config.id);
            inspect["name"] = json!(config.name);
            runtimes.insert(config.id.clone(), Arc::new(inspect));
            let connected = config.enabled && config.trusted && server["status"] == "connected";
            if connected {
                if let Some(client) = row.client.filter(|client| !client.is_closed()) {
                    clients.insert(config.id.clone(), client);
                }
                for tool in server["tools"].as_array().into_iter().flatten() {
                    let name = tool["name"].as_str().unwrap_or("");
                    if config
                        .disabled_tools
                        .iter()
                        .any(|disabled| disabled == name)
                    {
                        continue;
                    }
                    let base = super::tool_name(&config.name, name);
                    let mut full = base.clone();
                    let mut n = 2;
                    while used.contains(&full) {
                        full = format!("{base}_{n}");
                        n += 1;
                    }
                    used.insert(full.clone());
                    tools.push(json!({"fullName":full,"serverId":config.id,"serverName":config.name,"name":name,"title":present(tool.get("title")).or_else(||present(tool["annotations"].get("title"))).unwrap_or(json!("")),"description":present(tool.get("description")).unwrap_or(json!("")),"inputSchema":tool.get("inputSchema").filter(|v|v.is_object()||v.is_array()).cloned().unwrap_or(json!({"type":"object","properties":{}})),"annotations":present(tool.get("annotations")).unwrap_or(Value::Null)}));
                }
                for (key, output) in [("resources", &mut resources), ("prompts", &mut prompts)] {
                    for item in server[key].as_array().into_iter().flatten() {
                        let mut value = json!({"serverId":config.id,"serverName":config.name});
                        if let Some(item) = item.as_object() {
                            for (k, v) in item {
                                value[k] = v.clone();
                            }
                        }
                        output.push(value);
                    }
                }
            }
            servers.push(server);
        }
        Self {
            configs: Arc::new(configs.to_vec()),
            clients,
            runtimes,
            value: json!({"servers":servers,"tools":tools,"resources":resources,"prompts":prompts}),
            operation_error: error,
        }
    }
}
struct Shared {
    snapshot: Mutex<Arc<Snapshot>>,
    revision: AtomicU64,
}
struct Workers {
    job: Arc<Job>,
    shared: Arc<Shared>,
    actors: Vec<Weak<Actor>>,
}
impl Workers {
    fn register(&mut self, actor: &Arc<Actor>) {
        self.actors.retain(|actor| actor.strong_count() > 0);
        self.actors.push(Arc::downgrade(actor));
    }
}
impl Drop for Workers {
    fn drop(&mut self) {
        self.job.stop();
        let actors = self
            .actors
            .iter()
            .filter_map(Weak::upgrade)
            .collect::<Vec<_>>();
        for actor in &actors {
            actor.stop();
        }
        for actor in actors {
            actor.join();
        }
        if thread::panicking() {
            let configs = self
                .shared
                .snapshot
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .configs
                .clone();
            publish(
                &self.shared,
                &configs,
                &BTreeMap::new(),
                "MCP service worker stopped unexpectedly",
            );
        }
    }
}
struct Job {
    cancel: Arc<AtomicBool>,
    handle: Mutex<Option<JoinHandle<()>>>,
}
impl Job {
    fn stop(&self) {
        self.cancel.store(true, Ordering::Release);
    }
    fn join(&self) {
        if let Some(handle) = self
            .handle
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .take()
        {
            let _ = handle.join();
        }
    }
}
struct Owner {
    shared: Arc<Shared>,
    sender: SyncSender<Command>,
    job: Arc<Job>,
    started: AtomicBool,
}
impl Drop for Owner {
    fn drop(&mut self) {
        self.job.stop();
        let _ = self.sender.try_send(Command::Stop);
    }
}
#[derive(Clone)]
pub struct Manager(Arc<Owner>);
#[derive(Default)]
struct Registry {
    quitting: bool,
    profiles: BTreeMap<PathBuf, (Weak<Owner>, Weak<Job>)>,
    jobs: Vec<Weak<Job>>,
}
fn registry() -> &'static Mutex<Registry> {
    static REGISTRY: OnceLock<Mutex<Registry>> = OnceLock::new();
    REGISTRY.get_or_init(Mutex::default)
}
enum Command {
    Start,
    Approve(String),
    Save(Box<McpConfig>),
    Enabled(String, bool),
    ToolEnabled(String, String, bool),
    Import(Vec<McpConfig>),
    Disconnect(String),
    Remove(String),
    Refresh(String),
    Stop,
    #[cfg(test)]
    Panic,
}
impl Manager {
    /// Existing native approved configs only. Imported/source records must first remain untrusted.
    pub fn for_profile(store: Store, configs: Vec<McpConfig>, roots: Vec<PathBuf>) -> Result<Self> {
        let profile = crate::tools::physical(store.root())?;
        let mut registry = registry()
            .lock()
            .map_err(|_| anyhow::anyhow!("MCP registry lock poisoned"))?;
        ensure!(
            !registry.quitting,
            "Application is closing; no MCP service was started"
        );
        if let Some(owner) = registry
            .profiles
            .get(&profile)
            .and_then(|(owner, _)| owner.upgrade())
        {
            return Ok(Self(owner));
        }
        let predecessor = registry
            .profiles
            .get(&profile)
            .and_then(|(_, job)| job.upgrade());
        let mut ids = BTreeSet::new();
        for config in &configs {
            ensure!(
                !config.id.trim().is_empty() && ids.insert(config.id.clone()),
                "MCP server identifiers must be nonempty and unique"
            );
        }
        let shared = Arc::new(Shared {
            snapshot: Mutex::new(Arc::new(Snapshot::build(
                &configs,
                &BTreeMap::new(),
                String::new(),
            ))),
            revision: AtomicU64::new(1),
        });
        let job = Arc::new(Job {
            cancel: Arc::new(AtomicBool::new(false)),
            handle: Mutex::new(None),
        });
        let (tx, rx) = mpsc::sync_channel(128);
        let worker_shared = shared.clone();
        let worker_job = job.clone();
        let handle = thread::Builder::new()
            .name("scoria-mcp-profile".into())
            .spawn(move || {
                let configs = if let Some(predecessor) = predecessor {
                    // Reopening the same profile never overlaps its retiring connection.
                    // Waiting/reloading happens here, never on the UI caller.
                    predecessor.join();
                    match store.read("native-mcp").and_then(|value| {
                        value
                            .map(serde_json::from_value)
                            .transpose()
                            .map_err(anyhow::Error::from)
                    }) {
                        Ok(Some(configs)) => configs,
                        Ok(None) => configs,
                        Err(error) => {
                            publish(
                                &worker_shared,
                                &[],
                                &BTreeMap::new(),
                                &format!("MCP configuration could not be reloaded: {error}"),
                            );
                            return;
                        }
                    }
                } else {
                    configs
                };
                run(store, configs, roots, worker_shared, worker_job, rx)
            })
            .context("Start owned MCP service worker")?;
        *job.handle
            .lock()
            .map_err(|_| anyhow::anyhow!("MCP worker lock poisoned"))? = Some(handle);
        let owner = Arc::new(Owner {
            shared,
            sender: tx,
            job: job.clone(),
            started: AtomicBool::new(false),
        });
        registry
            .profiles
            .retain(|_, (owner, job)| owner.strong_count() > 0 || job.strong_count() > 0);
        registry.jobs.retain(|job| job.strong_count() > 0);
        registry
            .profiles
            .insert(profile, (Arc::downgrade(&owner), Arc::downgrade(&job)));
        registry.jobs.push(Arc::downgrade(&job));
        Ok(Self(owner))
    }
    pub fn same_service(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.0, &other.0)
    }
    pub fn revision(&self) -> u64 {
        self.0.shared.revision.load(Ordering::Acquire)
    }
    /// Cheap and nonblocking: callers keep the previous immutable snapshot on contention.
    pub fn try_snapshot(&self) -> Option<Arc<Snapshot>> {
        self.0
            .shared
            .snapshot
            .try_lock()
            .ok()
            .map(|value| value.clone())
    }
    fn send(&self, command: Command) -> Result<()> {
        ensure!(
            !self.0.job.cancel.load(Ordering::Acquire),
            "MCP service is closed"
        );
        self.0
            .sender
            .try_send(command)
            .map_err(|_| anyhow::anyhow!("MCP service is busy or closing"))
    }
    pub fn startup(&self) -> Result<()> {
        if !self.0.started.swap(true, Ordering::AcqRel)
            && let Err(error) = self.send(Command::Start)
        {
            self.0.started.store(false, Ordering::Release);
            return Err(error);
        }
        Ok(())
    }
    fn revoke(&self, id: &str) -> Result<()> {
        let snapshot = self
            .try_snapshot()
            .context("MCP service is updating; try again")?;
        if let Some(client) = snapshot.clients.get(id) {
            client.close_admission();
        }
        Ok(())
    }
    pub fn approve_connect(&self, id: &str) -> Result<()> {
        self.revoke(id)?;
        self.send(Command::Approve(id.into()))
    }
    pub fn save_approved(&self, config: McpConfig) -> Result<()> {
        ensure!(
            !config.id.trim().is_empty(),
            "MCP server identifier is empty"
        );
        let snapshot = self
            .try_snapshot()
            .context("MCP service is updating; try again")?;
        if snapshot
            .configs
            .iter()
            .find(|old| old.id == config.id)
            .is_some_and(|old| changed_connection(old, &config) || !config.enabled)
        {
            self.revoke(&config.id)?;
        }
        self.send(Command::Save(Box::new(config)))
    }
    pub fn import(&self, configs: Vec<McpConfig>) -> Result<()> {
        self.send(Command::Import(configs))
    }
    /// Settings changes never grant trust or replace identity/transport fields.
    pub fn set_enabled(&self, id: &str, enabled: bool) -> Result<()> {
        if !enabled {
            self.revoke(id)?;
        }
        self.send(Command::Enabled(id.into(), enabled))
    }
    pub fn set_tool_enabled(&self, id: &str, name: &str, enabled: bool) -> Result<()> {
        self.send(Command::ToolEnabled(id.into(), name.into(), enabled))
    }
    pub fn disconnect(&self, id: &str) -> Result<()> {
        self.revoke(id)?;
        self.send(Command::Disconnect(id.into()))
    }
    pub fn remove(&self, id: &str) -> Result<()> {
        self.revoke(id)?;
        self.send(Command::Remove(id.into()))
    }
    pub fn refresh(&self, id: &str) -> Result<()> {
        self.send(Command::Refresh(id.into()))
    }
    /// Call on an app worker. UI Drop only signals; it never joins a connection.
    pub fn shutdown(&self) {
        self.0.job.stop();
        let _ = self.0.sender.try_send(Command::Stop);
        self.0.job.join();
    }
}
pub struct Shutdown {
    jobs: Vec<Arc<Job>>,
}
pub fn prepare_shutdown() -> Shutdown {
    let mut registry = registry()
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    registry.quitting = true;
    let jobs = std::mem::take(&mut registry.jobs)
        .into_iter()
        .filter_map(|job| job.upgrade())
        .collect::<Vec<_>>();
    for job in &jobs {
        job.stop();
    }
    Shutdown { jobs }
}
impl Shutdown {
    pub fn finish(self) {
        thread::scope(|scope| {
            for job in self.jobs {
                scope.spawn(move || job.join());
            }
        });
    }
}
fn changed_connection(a: &McpConfig, b: &McpConfig) -> bool {
    a.transport != b.transport
        || a.command != b.command
        || a.args != b.args
        || a.env != b.env
        || a.cwd != b.cwd
        || a.url != b.url
        || a.headers != b.headers
}
fn publish(
    shared: &Shared,
    configs: &[McpConfig],
    actors: &BTreeMap<String, Arc<Actor>>,
    error: &str,
) {
    let rows = actors
        .iter()
        .map(|(id, actor)| (id.clone(), actor.row()))
        .collect();
    let snapshot = Arc::new(Snapshot::build(configs, &rows, error.into()));
    *shared
        .snapshot
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner) = snapshot;
    shared.revision.fetch_add(1, Ordering::AcqRel);
}
fn run(
    store: Store,
    mut configs: Vec<McpConfig>,
    roots: Vec<PathBuf>,
    shared: Arc<Shared>,
    job: Arc<Job>,
    receiver: Receiver<Command>,
) {
    let mut actors: BTreeMap<String, Arc<Actor>> = BTreeMap::new();
    let mut retired: Vec<Arc<Actor>> = Vec::new();
    let mut revisions = BTreeMap::new();
    let mut generation = 0u64;
    let mut error = String::new();
    let mut started = false;
    let mut workers = Workers {
        job: job.clone(),
        shared: shared.clone(),
        actors: vec![],
    };
    while !job.cancel.load(Ordering::Acquire) {
        let command = match receiver.recv_timeout(Duration::from_millis(40)) {
            Ok(command) => Some(command),
            Err(RecvTimeoutError::Timeout) => None,
            Err(RecvTimeoutError::Disconnected) => break,
        };
        if matches!(command, Some(Command::Stop)) {
            break;
        }
        if let Some(command) = command {
            let before = configs.clone();
            let mut reconnect = vec![];
            let mut stops = vec![];
            let mut refreshes = vec![];
            let mut metadata = vec![];
            let mut persist = false;
            error.clear();
            match command {
                Command::Start => {
                    if !started {
                        started = true;
                        reconnect.extend(
                            configs
                                .iter()
                                .filter(|c| c.enabled && c.trusted)
                                .map(|c| c.id.clone()),
                        );
                    }
                }
                Command::Approve(id) => {
                    if let Some(config) = configs.iter_mut().find(|c| c.id == id) {
                        config.trusted = true;
                        config.enabled = true;
                        persist = true;
                        reconnect.push(id);
                    }
                }
                Command::Save(config) => {
                    let mut config = *config;
                    config.trusted = true;
                    let id = config.id.clone();
                    if let Some(existing) = configs.iter_mut().find(|c| c.id == id) {
                        let reconnect_needed = changed_connection(existing, &config)
                            || !existing.enabled
                            || !existing.trusted
                            || !actors.get(&id).is_some_and(|actor| actor.has_client());
                        *existing = config.clone();
                        if reconnect_needed {
                            reconnect.push(id.clone());
                        } else {
                            metadata.push(id.clone());
                        }
                    } else {
                        configs.push(config.clone());
                        reconnect.push(id.clone());
                    }
                    if !config.enabled {
                        stops.push(id);
                    }
                    persist = true;
                }
                Command::Enabled(id, enabled) => {
                    if let Some(config) = configs.iter_mut().find(|c| c.id == id) {
                        config.enabled = enabled;
                        persist = true;
                        if enabled {
                            reconnect.push(id);
                        } else {
                            stops.push(id);
                        }
                    }
                }
                Command::ToolEnabled(id, name, enabled) => {
                    if let Some(config) = configs.iter_mut().find(|c| c.id == id) {
                        if enabled {
                            config.disabled_tools.retain(|old| old != &name);
                        } else if !config.disabled_tools.contains(&name) {
                            config.disabled_tools.push(name);
                        }
                        persist = true;
                        metadata.push(id);
                    }
                }
                Command::Import(imported) => {
                    let mut ids = configs
                        .iter()
                        .map(|c| c.id.clone())
                        .collect::<BTreeSet<_>>();
                    for mut config in imported {
                        config.trusted = false;
                        if config.id.trim().is_empty() || !ids.insert(config.id.clone()) {
                            config.id = uuid::Uuid::new_v4().to_string();
                            ids.insert(config.id.clone());
                        }
                        configs.push(config);
                    }
                    persist = true;
                }
                Command::Disconnect(id) => stops.push(id),
                Command::Remove(id) => {
                    configs.retain(|c| c.id != id);
                    stops.push(id);
                    persist = true;
                }
                Command::Refresh(id) => refreshes.push(id),
                Command::Stop => unreachable!(),
                #[cfg(test)]
                Command::Panic => panic!("owned MCP worker fixture unwind"),
            }
            if persist && let Err(failure) = store.write("native-mcp", &json!(configs)) {
                configs = before;
                reconnect.clear();
                refreshes.clear();
                metadata.clear();
                error = failure.to_string();
            }
            for id in stops {
                generation = generation.wrapping_add(1);
                if !configs.iter().any(|config| config.id == id) {
                    if let Some(actor) = actors.remove(&id) {
                        actor.stop();
                        retired.push(actor);
                    }
                } else if let Some(actor) = actors.get(&id) {
                    actor.replace(generation, None);
                }
            }
            for id in reconnect {
                if actors.get(&id).is_some_and(|actor| actor.finished())
                    && let Some(actor) = actors.remove(&id)
                {
                    actor.join();
                }
                if let Some(config) = configs
                    .iter()
                    .find(|c| c.id == id && c.enabled && c.trusted)
                {
                    generation = generation.wrapping_add(1);
                    match actors.get(&id) {
                        Some(actor) => actor.replace(generation, Some(config.clone())),
                        None => match Actor::start(
                            config.clone(),
                            roots.clone(),
                            generation,
                            job.cancel.clone(),
                        ) {
                            Ok(actor) => {
                                workers.register(&actor);
                                actors.insert(id.clone(), actor);
                            }
                            Err(failure) => error = failure.to_string(),
                        },
                    }
                }
            }
            for id in metadata {
                if let Some(config) = configs.iter().find(|c| c.id == id)
                    && let Some(actor) = actors.get(&id)
                {
                    actor.metadata(config.clone());
                }
            }
            for id in refreshes {
                if actors.get(&id).is_some_and(|actor| actor.finished())
                    && let Some(actor) = actors.remove(&id)
                {
                    actor.join();
                }
                if let Some(config) = configs
                    .iter()
                    .find(|c| c.id == id && c.enabled && c.trusted)
                {
                    if let Some(actor) = actors.get(&id) {
                        if actor.has_client() {
                            actor.refresh();
                        } else {
                            generation = generation.wrapping_add(1);
                            actor.replace(generation, Some(config.clone()));
                        }
                    } else {
                        generation = generation.wrapping_add(1);
                        match Actor::start(
                            config.clone(),
                            roots.clone(),
                            generation,
                            job.cancel.clone(),
                        ) {
                            Ok(actor) => {
                                workers.register(&actor);
                                actors.insert(id, actor);
                            }
                            Err(failure) => error = failure.to_string(),
                        }
                    }
                }
            }
            publish(&shared, &configs, &actors, &error);
        }
        let mut dirty = false;
        for (id, actor) in &actors {
            let revision = actor.revision();
            if revisions.get(id) != Some(&revision) {
                revisions.insert(id.clone(), revision);
                dirty = true;
            }
        }
        if dirty {
            publish(&shared, &configs, &actors, &error);
        }
        retired.retain(|actor| {
            if actor.finished() {
                actor.join();
                false
            } else {
                true
            }
        });
    }
    for actor in actors.values() {
        actor.stop();
    }
    for actor in actors.values() {
        actor.join();
    }
    for actor in retired {
        actor.stop();
        actor.join();
    }
    publish(&shared, &configs, &actors, &error);
}
