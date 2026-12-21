use super::*;
#[derive(Clone)]
pub(super) struct Row {
    pub runtime: Value,
    pub client: Option<Arc<McpClient>>,
}
impl Default for Row {
    fn default() -> Self {
        Self {
            runtime: json!({"status":"disconnected","activeTransport":"","error":"","stderr":[],"serverInfo":null,"capabilities":null,"tools":[],"resources":[],"resourceTemplates":[],"prompts":[]}),
            client: None,
        }
    }
}
struct Desired {
    generation: u64,
    config: Option<McpConfig>,
    pending: bool,
    refresh: bool,
    cancel: Arc<AtomicBool>,
}
pub(super) struct Actor {
    desired: Mutex<Desired>,
    row: Mutex<Row>,
    revision: AtomicU64,
    stopping: AtomicBool,
    parent: Arc<AtomicBool>,
    handle: Mutex<Option<JoinHandle<()>>>,
}
impl Actor {
    pub(super) fn start(
        config: McpConfig,
        roots: Vec<PathBuf>,
        generation: u64,
        parent: Arc<AtomicBool>,
    ) -> Result<Arc<Self>> {
        let actor = Arc::new(Self {
            desired: Mutex::new(Desired {
                generation,
                config: Some(config),
                pending: true,
                refresh: false,
                cancel: Arc::new(AtomicBool::new(false)),
            }),
            row: Mutex::new(Row::default()),
            revision: AtomicU64::new(1),
            stopping: AtomicBool::new(false),
            parent,
            handle: Mutex::new(None),
        });
        let worker = actor.clone();
        let handle = thread::Builder::new()
            .name("scoria-mcp-server".into())
            .spawn(move || worker.run(roots))
            .context("Start owned MCP connection worker")?;
        *actor
            .handle
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner) = Some(handle);
        Ok(actor)
    }
    pub(super) fn row(&self) -> Row {
        self.row
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .clone()
    }
    pub(super) fn has_client(&self) -> bool {
        self.row().client.is_some_and(|client| !client.is_closed())
    }
    pub(super) fn revision(&self) -> u64 {
        self.revision.load(Ordering::Acquire)
    }
    fn publish(&self, generation: u64, row: Row) {
        let desired = self
            .desired
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if desired.generation == generation && !self.stopped() {
            *self
                .row
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner) = row;
            self.revision.fetch_add(1, Ordering::AcqRel);
        }
    }
    pub(super) fn replace(&self, generation: u64, config: Option<McpConfig>) {
        let mut desired = self
            .desired
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        desired.cancel.store(true, Ordering::Release);
        desired.generation = generation;
        desired.config = config;
        desired.pending = true;
        desired.refresh = false;
        if let Some(client) = self
            .row
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .client
            .as_ref()
        {
            client.close_admission();
        }
    }
    pub(super) fn metadata(&self, config: McpConfig) {
        if let Some(client) = self.row().client {
            let _ = client.set_metadata(&config.name, &config.disabled_tools);
        }
        self.desired
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .config = Some(config);
    }
    pub(super) fn refresh(&self) {
        self.desired
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .refresh = true;
    }
    fn stopped(&self) -> bool {
        self.stopping.load(Ordering::Acquire) || self.parent.load(Ordering::Acquire)
    }
    pub(super) fn stop(&self) {
        self.stopping.store(true, Ordering::Release);
        let desired = self
            .desired
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        desired.cancel.store(true, Ordering::Release);
        if let Some(client) = self.row().client {
            client.close_admission();
        }
    }
    pub(super) fn join(&self) {
        if let Some(handle) = self
            .handle
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .take()
        {
            let _ = handle.join();
        }
        let client = self
            .row
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .client
            .take();
        if let Some(client) = client {
            client.close_admission();
            let _ = client.disconnect();
        }
    }
    pub(super) fn finished(&self) -> bool {
        self.handle
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .as_ref()
            .is_none_or(JoinHandle::is_finished)
    }
    fn current(&self, generation: u64) -> bool {
        !self.stopped()
            && self
                .desired
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .generation
                == generation
    }
    fn run(&self, roots: Vec<PathBuf>) {
        let mut client: Option<Arc<McpClient>> = None;
        let mut row = Row::default();
        let mut generation = 0;
        let mut cancel = Arc::new(AtomicBool::new(false));
        let mut revisions = [0; 3];
        while !self.stopped() {
            let pending = {
                let mut desired = self
                    .desired
                    .lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner);
                if desired.pending {
                    desired.pending = false;
                    desired.cancel = Arc::new(AtomicBool::new(false));
                    Some((
                        desired.generation,
                        desired.config.clone(),
                        desired.cancel.clone(),
                    ))
                } else {
                    None
                }
            };
            if let Some((next, config, next_cancel)) = pending {
                if let Some(old) = client.take() {
                    old.close_admission();
                    let _ = old.disconnect();
                }
                generation = next;
                cancel = next_cancel;
                if let Some(config) = config.filter(|c| c.enabled && c.trusted) {
                    row = Row::default();
                    row.runtime["status"] = json!("connecting");
                    self.publish(generation, row.clone());
                    match McpClient::connect_cancellable(config, roots.clone(), &cancel) {
                        Ok(connected) => {
                            let connected = Arc::new(connected);
                            if !self.current(generation) {
                                let _ = connected.disconnect();
                                continue;
                            }
                            if let Err(error) = connected.bind_owner_cancel(self.parent.clone()) {
                                let _ = connected.disconnect();
                                row.runtime["status"] = json!("error");
                                row.runtime["error"] = json!(error.to_string());
                                self.publish(generation, row.clone());
                                continue;
                            }
                            let config = self
                                .desired
                                .lock()
                                .unwrap_or_else(std::sync::PoisonError::into_inner)
                                .config
                                .clone();
                            if let Some(config) = config {
                                let _ =
                                    connected.set_metadata(&config.name, &config.disabled_tools);
                            }
                            match connected.snapshot() {
                                Ok(snapshot) => {
                                    for key in
                                        ["status", "activeTransport", "serverInfo", "capabilities"]
                                    {
                                        row.runtime[key] = snapshot[key].clone();
                                    }
                                }
                                Err(error) => {
                                    row.runtime["error"] =
                                        json!(super::super::settings::failure_text(&error))
                                }
                            }
                            row.client = Some(connected.clone());
                            revisions = connected.catalogue_revisions();
                            refresh(&connected, &cancel, &mut row, [true; 3]);
                            client = Some(connected);
                            self.publish(generation, row.clone());
                        }
                        Err(error) => {
                            if self.current(generation) {
                                row.runtime["status"] = json!("error");
                                row.runtime["error"] =
                                    json!(super::super::settings::failure_text(&error));
                                self.publish(generation, row.clone());
                            }
                        }
                    }
                } else {
                    row.client = None;
                    row.runtime["status"] = json!("disconnected");
                    row.runtime["activeTransport"] = json!("");
                    row.runtime["error"] = json!("");
                    for key in ["tools", "resources", "resourceTemplates", "prompts"] {
                        row.runtime[key] = json!([]);
                    }
                    self.publish(generation, row.clone());
                }
            }
            if let Some(active) = client.as_ref() {
                if active.is_closed() {
                    let _ = active.disconnect();
                    client = None;
                    row.client = None;
                    row.runtime["status"] = json!("disconnected");
                    row.runtime["activeTransport"] = json!("");
                    self.publish(generation, row.clone());
                } else {
                    let force = {
                        let mut desired = self
                            .desired
                            .lock()
                            .unwrap_or_else(std::sync::PoisonError::into_inner);
                        std::mem::take(&mut desired.refresh)
                    };
                    let next = active.catalogue_revisions();
                    let scopes =
                        std::array::from_fn(|index| force || next[index] != revisions[index]);
                    let events = active.events().unwrap_or_default();
                    let mut dirty = !events.is_empty();
                    if scopes.iter().any(|changed| *changed) {
                        refresh(active, &cancel, &mut row, scopes);
                        revisions = next;
                        dirty = true;
                    }
                    for event in events {
                        if event["type"] == "stderr" {
                            let lines = row.runtime["stderr"].as_array_mut().expect("typed stderr");
                            lines.push(event["text"].clone());
                            if lines.len() > 24 {
                                lines.drain(..lines.len() - 24);
                            }
                        }
                    }
                    if dirty {
                        self.publish(generation, row.clone());
                    }
                }
            }
            thread::sleep(Duration::from_millis(25));
        }
        if let Some(client) = client {
            client.close_admission();
            let _ = client.disconnect();
        }
        row.client = None;
        row.runtime["status"] = json!("disconnected");
        row.runtime["activeTransport"] = json!("");
        for key in ["tools", "resources", "resourceTemplates", "prompts"] {
            row.runtime[key] = json!([]);
        }
        *self
            .row
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner) = row;
        self.revision.fetch_add(1, Ordering::AcqRel);
    }
}
fn refresh(client: &McpClient, cancel: &AtomicBool, row: &mut Row, scopes: [bool; 3]) {
    let caps = row.runtime["capabilities"].clone();
    let mut failure = None;
    for (scope, key) in [
        (0, "tools"),
        (1, "resources"),
        (1, "resourceTemplates"),
        (2, "prompts"),
    ] {
        if !scopes[scope]
            || caps
                .get(if key == "resourceTemplates" {
                    "resources"
                } else {
                    key
                })
                .is_none()
        {
            continue;
        }
        let result = match key {
            "tools" => client.all_tools(cancel),
            "resources" => client.resources(cancel),
            "resourceTemplates" => client.resource_templates(cancel),
            _ => client.prompts(cancel),
        };
        match result {
            Ok(items) => row.runtime[key] = json!(items),
            Err(error) => {
                row.runtime[key] = json!([]);
                if failure.is_none() {
                    failure = Some(super::super::settings::failure_text(&error));
                }
            }
        }
    }
    if let Some(error) = failure {
        row.runtime["error"] = json!(error);
    }
}
