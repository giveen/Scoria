use super::*;
use scoria::mcp::{McpClient, McpConfig};

#[derive(Clone)]
pub enum McpCommand {
    Add,
    EditServer(String),
    Transport(String),
    SaveForm,
    CancelEdit,
    Edit,
    Save,
    Connect(String),
    Disconnect(String),
    Remove(String),
    Inspect(String),
    Call(String, String),
    Read(String, String),
    Prompt(String, String),
}

#[derive(Clone)]
struct McpForm {
    id: Option<String>,
    transport: String,
}

#[derive(Default)]
pub(super) struct McpUi {
    configs: Vec<McpConfig>,
    pub(super) clients: BTreeMap<String, Arc<McpClient>>,
    snapshots: BTreeMap<String, Value>,
    editor: bool,
    form: Option<McpForm>,
    form_error: String,
    connecting: BTreeMap<String, (u64, Arc<AtomicBool>)>,
    connection_epoch: u64,
    confirm_remove: Option<String>,
    selected: Option<String>,
    result: Option<Value>,
}
impl McpUi {
    pub(super) fn connection_statuses(&self) -> Vec<Value> {
        self.configs.iter().map(|config| json!({"status": if self.clients.contains_key(&config.id) {"connected"} else {"disconnected"}})).collect()
    }
    fn cancel_connection(&mut self, id: &str) {
        if let Some((_, cancel)) = self.connecting.remove(id) {
            cancel.store(true, Ordering::Release);
        }
    }
    pub(super) fn acp_servers(&self) -> Vec<Value> {
        scoria::antigravity::trusted_mcp_servers(&self.configs)
    }
    pub(super) fn load(store: &Store) -> anyhow::Result<Self> {
        let configs = store
            .read("native-mcp")?
            .map(serde_json::from_value)
            .transpose()?
            .unwrap_or_default();
        Ok(Self {
            configs,
            clients: BTreeMap::new(),
            snapshots: BTreeMap::new(),
            editor: false,
            form: None,
            form_error: String::new(),
            connecting: BTreeMap::new(),
            connection_epoch: 0,
            confirm_remove: None,
            selected: None,
            result: None,
        })
    }
}
impl Drop for McpUi {
    fn drop(&mut self) {
        for (_, cancel) in self.connecting.values() {
            cancel.store(true, Ordering::Release);
        }
    }
}
impl Scoria {
    fn open_mcp_form(&mut self, id: Option<String>, window: &mut Window, cx: &mut Context<Self>) {
        let config = id
            .as_ref()
            .and_then(|id| self.mcp.configs.iter().find(|config| &config.id == id))
            .cloned();
        let fields = [
            (
                "mcp-name",
                config.as_ref().map(|c| c.name.clone()).unwrap_or_default(),
                false,
            ),
            (
                "mcp-command",
                config
                    .as_ref()
                    .map(|c| c.command.clone())
                    .unwrap_or_default(),
                false,
            ),
            (
                "mcp-args",
                config
                    .as_ref()
                    .map(|c| c.args.join(" "))
                    .unwrap_or_default(),
                false,
            ),
            (
                "mcp-cwd",
                config.as_ref().map(|c| c.cwd.clone()).unwrap_or_default(),
                false,
            ),
            (
                "mcp-env",
                config
                    .as_ref()
                    .map(|c| {
                        c.env
                            .iter()
                            .map(|(k, v)| format!("{k}={v}"))
                            .collect::<Vec<_>>()
                            .join("\n")
                    })
                    .unwrap_or_default(),
                true,
            ),
            (
                "mcp-url",
                config.as_ref().map(|c| c.url.clone()).unwrap_or_default(),
                false,
            ),
            (
                "mcp-headers",
                config
                    .as_ref()
                    .map(|c| {
                        c.headers
                            .iter()
                            .map(|(k, v)| format!("{k}: {v}"))
                            .collect::<Vec<_>>()
                            .join("\n")
                    })
                    .unwrap_or_default(),
                true,
            ),
        ];
        for (key, value, multiline) in fields {
            if let Some(input) = self.inputs.get(key) {
                input.update(cx, |input, cx| input.set_text(value, window, cx));
            } else {
                self.make_input(key, &value, multiline, window, cx);
            }
            let placeholder = match key {
                "mcp-name" => "filesystem",
                "mcp-command" => "npx",
                "mcp-args" => "-y @modelcontextprotocol/server-filesystem /path",
                "mcp-cwd" => "/path/to/project",
                "mcp-env" => "API_KEY=...",
                "mcp-url" => "https://example.com/mcp",
                "mcp-headers" => "Authorization: Bearer ...",
                _ => "",
            };
            self.inputs[key].update(cx, |input, cx| {
                input.set_placeholder(placeholder.into(), cx)
            });
        }
        self.mcp.form = Some(McpForm {
            id,
            transport: config
                .map(|c| c.transport)
                .unwrap_or_else(|| "stdio".into()),
        });
        self.mcp.editor = false;
        self.mcp.form_error.clear();
        window.focus(&self.inputs["mcp-name"].read(cx).focus_handle(cx), cx);
    }

    pub(super) fn mcp_command(
        &mut self,
        command: McpCommand,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.read_only
            && matches!(
                &command,
                McpCommand::Save
                    | McpCommand::SaveForm
                    | McpCommand::Connect(_)
                    | McpCommand::Remove(_)
            )
        {
            self.status =
                "This profile is read-only because a data file could not be loaded.".into();
            return;
        }
        let request_kind = match &command {
            McpCommand::Read(_, _) => "read",
            McpCommand::Prompt(_, _) => "prompt",
            _ => "tool",
        };
        match command {
            McpCommand::Add => self.open_mcp_form(None, window, cx),
            McpCommand::EditServer(id) => self.open_mcp_form(Some(id), window, cx),
            McpCommand::Transport(transport) => {
                if let Some(form) = &mut self.mcp.form
                    && matches!(transport.as_str(), "stdio" | "auto" | "http" | "sse")
                {
                    form.transport = transport;
                    self.mcp.form_error.clear();
                }
            }
            McpCommand::CancelEdit => {
                self.mcp.form = None;
                self.mcp.editor = false;
                self.mcp.form_error.clear();
                self.focus_main(window, cx);
            }
            McpCommand::SaveForm => {
                let Some(form) = self.mcp.form.clone() else {
                    return;
                };
                let mut raw = form
                    .id
                    .as_ref()
                    .and_then(|id| self.mcp.configs.iter().find(|config| &config.id == id))
                    .and_then(|config| serde_json::to_value(config).ok())
                    .unwrap_or_else(|| json!({}));
                for (field, key) in [
                    ("name", "mcp-name"),
                    ("command", "mcp-command"),
                    ("args", "mcp-args"),
                    ("cwd", "mcp-cwd"),
                    ("url", "mcp-url"),
                ] {
                    raw[field] = json!(self.input_text(key, cx));
                }
                raw["transport"] = json!(form.transport);
                raw["enabled"] = json!(true);
                raw["env"] = json!(scoria::mcp_config::parse_map_lines(
                    &self.input_text("mcp-env", cx),
                    '='
                ));
                raw["headers"] = json!(scoria::mcp_config::parse_map_lines(
                    &self.input_text("mcp-headers", cx),
                    ':'
                ));
                let config = scoria::mcp_config::normalize(&raw, form.id.as_deref());
                if config.transport == "stdio" && config.command.is_empty() {
                    self.mcp.form_error = self.t("settings.mcp.needCommand");
                    cx.notify();
                    return;
                }
                if config.transport != "stdio" && config.url.is_empty() {
                    self.mcp.form_error = self.t("settings.mcp.needUrl");
                    cx.notify();
                    return;
                }
                let mut configs = self.mcp.configs.clone();
                if let Some(index) = configs.iter().position(|item| item.id == config.id) {
                    configs[index] = config.clone();
                } else {
                    configs.push(config.clone());
                }
                match self.store.write("native-mcp", &json!(configs)) {
                    Ok(()) => {
                        self.mcp.cancel_connection(&config.id);
                        self.mcp.snapshots.remove(&config.id);
                        self.mcp.configs = configs;
                        self.mcp.form = None;
                        self.mcp.form_error.clear();
                        self.focus_main(window, cx);
                        self.mcp_command(McpCommand::Connect(config.id), window, cx);
                    }
                    Err(error) => self.mcp.form_error = error.to_string(),
                }
            }
            McpCommand::Edit => {
                self.mcp.form = None;
                self.mcp.form_error.clear();
                self.mcp.editor = true;
                self.inputs["mcp-json"].update(cx,|i,cx|{
                    i.set_text("",window,cx);
                    i.set_placeholder("{\"mcpServers\": {\"my-server\": {\"command\": \"npx\", \"args\": [\"-y\", \"...\"]}}}".into(),cx);
                });
            }
            McpCommand::Save => {
                let result = (|| -> anyhow::Result<Vec<McpConfig>> {
                    let mut configs = self.mcp.configs.clone();
                    let entries =
                        scoria::mcp_config::parse_import_json(&self.input_text("mcp-json", cx))?;
                    if entries.is_empty() {
                        anyhow::bail!(self.t("settings.mcp.importEmpty"));
                    }
                    for entry in entries {
                        configs.push(scoria::mcp_config::normalize(&entry, None));
                    }
                    self.store
                        .write("native-mcp", &serde_json::to_value(&configs)?)?;
                    Ok(configs)
                })();
                match result {
                    Ok(configs) => {
                        self.mcp.configs = configs;
                        self.mcp.editor = false;
                        self.status =
                            "Servers added. Connect a server to trust and start it.".into();
                    }
                    Err(e) => self.status = e.to_string(),
                }
            }
            McpCommand::Connect(id) => {
                let Some(config) = self.mcp.configs.iter_mut().find(|c| c.id == id) else {
                    return;
                };
                config.trusted = true;
                config.enabled = true;
                let config = config.clone();
                if let Err(e) = self.store.write(
                    "native-mcp",
                    &serde_json::to_value(&self.mcp.configs).unwrap_or_default(),
                ) {
                    self.status = e.to_string();
                    return;
                }
                self.status = format!("Connecting to {}…", config.name);
                self.mcp.selected = Some(id.clone());
                self.mcp.result = None;
                self.mcp.cancel_connection(&id);
                self.mcp.connection_epoch = self.mcp.connection_epoch.wrapping_add(1);
                let epoch = self.mcp.connection_epoch;
                let cancelled = Arc::new(AtomicBool::new(false));
                self.mcp
                    .connecting
                    .insert(id.clone(), (epoch, cancelled.clone()));
                let (tx, rx) = mpsc::channel();
                let previous = self.mcp.clients.remove(&id);
                std::thread::spawn(move || {
                    if let Some(previous) = previous {
                        let _ = previous.disconnect();
                    }
                    let result = McpClient::connect_cancellable(config, vec![], &cancelled)
                        .and_then(|client| {
                            let mut snapshot = client.snapshot()?;
                            let cancel = &*cancelled;
                            if snapshot["capabilities"]["tools"].is_object() {
                                snapshot["tools"] = serde_json::to_value(client.tools(cancel)?)?;
                            }
                            if snapshot["capabilities"]["resources"].is_object() {
                                snapshot["resources"] =
                                    serde_json::to_value(client.resources(cancel)?)?;
                                snapshot["resourceTemplates"] =
                                    serde_json::to_value(client.resource_templates(cancel)?)?;
                            }
                            if snapshot["capabilities"]["prompts"].is_object() {
                                snapshot["prompts"] =
                                    serde_json::to_value(client.prompts(cancel)?)?;
                            }
                            Ok((Arc::new(client), snapshot))
                        })
                        .map_err(|e| e.to_string());
                    let _ = tx.send(result);
                });
                cx.spawn(async move |this, cx| {
                    loop {
                        cx.background_executor()
                            .timer(Duration::from_millis(40))
                            .await;
                        match rx.try_recv() {
                            Ok(result) => {
                                let _ = this.update(cx, |this, cx| {
                                    let current = this
                                        .mcp
                                        .connecting
                                        .get(&id)
                                        .is_some_and(|(at, _)| *at == epoch)
                                        && this.mcp.configs.iter().any(|config| {
                                            config.id == id && config.enabled && config.trusted
                                        });
                                    if !current {
                                        if let Ok((client, _)) = result {
                                            std::thread::spawn(move || {
                                                let _ = client.disconnect();
                                            });
                                        }
                                        return;
                                    }
                                    this.mcp.connecting.remove(&id);
                                    match result {
                                        Ok((client, snapshot)) => {
                                            this.mcp.clients.insert(id.clone(), client);
                                            this.mcp.snapshots.insert(id.clone(), snapshot);
                                            this.status = "Connected".into();
                                        }
                                        Err(e) => this.status = e,
                                    };
                                    cx.notify();
                                });
                                break;
                            }
                            Err(mpsc::TryRecvError::Disconnected) => break,
                            Err(mpsc::TryRecvError::Empty) => {}
                        }
                    }
                })
                .detach();
            }
            McpCommand::Disconnect(id) => {
                self.status.clear();
                self.mcp.cancel_connection(&id);
                if let Some(client) = self.mcp.clients.remove(&id) {
                    std::thread::spawn(move || {
                        let _ = client.disconnect();
                    });
                }
                self.mcp.snapshots.remove(&id);
                if self.mcp.selected.as_ref() == Some(&id) {
                    self.mcp.result = None;
                }
            }
            McpCommand::Remove(id) => {
                if self.mcp.confirm_remove.as_ref() != Some(&id) {
                    self.mcp.confirm_remove = Some(id);
                    cx.notify();
                    return;
                }
                let mut configs = self.mcp.configs.clone();
                configs.retain(|config| config.id != id);
                if let Err(error) = self.store.write("native-mcp", &json!(configs)) {
                    self.status = error.to_string();
                    self.mcp.confirm_remove = None;
                    cx.notify();
                    return;
                }
                self.mcp.configs = configs;
                self.mcp.confirm_remove = None;
                self.status.clear();
                self.mcp.cancel_connection(&id);
                if let Some(client) = self.mcp.clients.remove(&id) {
                    std::thread::spawn(move || {
                        let _ = client.disconnect();
                    });
                }
                if self.mcp.selected.as_ref() == Some(&id) {
                    self.mcp.selected = None;
                    self.mcp.result = None;
                }
            }
            McpCommand::Inspect(id) => {
                if self.mcp.selected.as_ref() != Some(&id) {
                    self.mcp.result = None;
                }
                self.mcp.selected = Some(id);
            }
            McpCommand::Call(id, name)
            | McpCommand::Read(id, name)
            | McpCommand::Prompt(id, name) => {
                let Some(client) = self.mcp.clients.get(&id).cloned() else {
                    return;
                };
                let input = self.input_text("mcp-arguments", cx);
                let args = if input.trim().is_empty() {
                    json!({})
                } else {
                    match serde_json::from_str(&input) {
                        Ok(value) => value,
                        Err(e) => {
                            self.status = e.to_string();
                            return;
                        }
                    }
                };
                self.status = "Requesting server…".into();
                let owner = client.clone();
                let (tx, rx) = mpsc::channel();
                std::thread::spawn(move || {
                    let cancel = AtomicBool::new(false);
                    let result = match request_kind {
                        "read" => client.read_resource(&name, &cancel),
                        "prompt" => client.get_prompt(&name, args, &cancel),
                        _ => client.call_tool(&name, args, &cancel),
                    }
                    .map_err(|e| e.to_string());
                    let _ = tx.send(result);
                });
                cx.spawn(async move |this, cx| {
                    loop {
                        cx.background_executor()
                            .timer(Duration::from_millis(40))
                            .await;
                        match rx.try_recv() {
                            Ok(result) => {
                                let _ = this.update(cx, |this, cx| {
                                    if this.mcp.selected.as_ref() != Some(&id)
                                        || !this
                                            .mcp
                                            .clients
                                            .get(&id)
                                            .is_some_and(|client| Arc::ptr_eq(client, &owner))
                                    {
                                        return;
                                    }
                                    match result {
                                        Ok(value) => {
                                            this.mcp.result = Some(value);
                                            this.status.clear();
                                        }
                                        Err(e) => this.status = e,
                                    };
                                    cx.notify();
                                });
                                break;
                            }
                            Err(mpsc::TryRecvError::Disconnected) => break,
                            Err(mpsc::TryRecvError::Empty) => {}
                        }
                    }
                })
                .detach();
            }
        }
        cx.notify();
    }
    pub(super) fn mcp_settings(&self, cx: &Context<Self>) -> Vec<AnyElement> {
        let mut rows = vec![
            self.hint(self.t("settings.mcp.lead")),
            div()
                .flex()
                .gap(design(8.))
                .child(self.button(
                    "mcp-add",
                    self.t("settings.mcp.add"),
                    Command::Mcp(McpCommand::Add),
                    cx,
                ))
                .child(self.button(
                    "mcp-import",
                    self.t("settings.mcp.import"),
                    Command::Mcp(McpCommand::Edit),
                    cx,
                ))
                .into_any_element(),
        ];
        if let Some(form) = &self.mcp.form {
            let mut fields = vec![
                self.label(self.t(if form.id.is_some() {
                    "settings.mcp.editTitle"
                } else {
                    "settings.mcp.addTitle"
                })),
                self.label(self.t("settings.mcp.name")),
                self.field("mcp-name", 38.),
                self.label(self.t("settings.mcp.transport")),
                div()
                    .flex()
                    .gap(design(6.))
                    .children(
                        [
                            ("stdio", "Stdio"),
                            ("auto", "Streamable HTTP"),
                            ("sse", "SSE"),
                        ]
                        .into_iter()
                        .map(|(transport, label)| {
                            let active = form.transport == transport
                                || (transport == "auto" && form.transport == "http");
                            self.button(
                                format!("mcp-transport-{transport}"),
                                if active {
                                    format!("● {label}")
                                } else {
                                    label.into()
                                },
                                Command::Mcp(McpCommand::Transport(transport.into())),
                                cx,
                            )
                        }),
                    )
                    .into_any_element(),
            ];
            if form.transport == "stdio" {
                for (key, label, height) in [
                    ("mcp-command", "settings.mcp.command", 38.),
                    ("mcp-args", "settings.mcp.args", 38.),
                    ("mcp-cwd", "settings.mcp.cwd", 38.),
                    ("mcp-env", "settings.mcp.env", 76.),
                ] {
                    fields.push(self.label(self.t(label)));
                    fields.push(self.field(key, height));
                }
            } else {
                fields.push(self.label(self.t("settings.mcp.url")));
                fields.push(self.field("mcp-url", 38.));
                fields.push(self.label(self.t("settings.mcp.headers")));
                fields.push(self.field("mcp-headers", 76.));
                if form.transport == "sse" {
                    fields.push(self.hint("Legacy SSE transport is not implemented yet."));
                }
            }
            if !self.mcp.form_error.is_empty() {
                fields.push(
                    div()
                        .text_color(rgb(0xff6b74))
                        .child(self.mcp.form_error.clone())
                        .into_any_element(),
                );
            }
            fields.push(
                div()
                    .flex()
                    .gap(design(8.))
                    .child(self.button(
                        "mcp-save-form",
                        self.t("settings.mcp.save"),
                        Command::Mcp(McpCommand::SaveForm),
                        cx,
                    ))
                    .child(self.button(
                        "mcp-cancel-form",
                        self.t("settings.mcp.cancel"),
                        Command::Mcp(McpCommand::CancelEdit),
                        cx,
                    ))
                    .into_any_element(),
            );
            rows.push(self.block(fields));
        }
        if self.mcp.editor {
            rows.push(self.block(vec![
                self.label(self.t("settings.mcp.importTitle")),
                self.hint(self.t("settings.mcp.importHint")),
                self.field("mcp-json", 160.),
                self.button(
                    "mcp-save",
                    self.t("settings.mcp.importRun"),
                    Command::Mcp(McpCommand::Save),
                    cx,
                ),
                self.button(
                    "mcp-cancel-import",
                    self.t("settings.mcp.cancel"),
                    Command::Mcp(McpCommand::CancelEdit),
                    cx,
                ),
            ]));
        }
        for config in &self.mcp.configs {
            let connected = self.mcp.clients.contains_key(&config.id);
            rows.push(self.block(vec![
                    self.label(config.name.clone()),
                    self.hint(if config.transport == "stdio" {
                        format!("{} {}", config.command, config.args.join(" "))
                    } else {
                        config.url.clone()
                    }),
                    div()
                        .flex()
                        .gap(design(6.))
                        .child(self.button(
                            format!("mcp-edit-{}", config.id),
                            self.t("settings.mcp.edit"),
                            Command::Mcp(McpCommand::EditServer(config.id.clone())),
                            cx,
                        ))
                        .child(self.button(
                            format!("mcp-connect-{}", config.id),
                            if connected {
                                "Disconnect"
                            } else {
                                "Trust and connect"
                            },
                            Command::Mcp(if connected {
                                McpCommand::Disconnect(config.id.clone())
                            } else {
                                McpCommand::Connect(config.id.clone())
                            }),
                            cx,
                        ))
                        .child(self.button(
                            format!("mcp-inspect-{}", config.id),
                            "Inspect",
                            Command::Mcp(McpCommand::Inspect(config.id.clone())),
                            cx,
                        ))
                        .child(self.button(
                            format!("mcp-remove-{}", config.id),
                            self.t(if self.mcp.confirm_remove.as_ref() == Some(&config.id) {
                                "settings.mcp.removeYes"
                            } else {
                                "settings.mcp.remove"
                            }),
                            Command::Mcp(McpCommand::Remove(config.id.clone())),
                            cx,
                        ))
                        .into_any_element(),
                ]));
        }
        if self.mcp.configs.is_empty() {
            rows.push(self.block(vec![self.hint(self.t("settings.mcp.empty"))]));
        }
        if let Some(id) = &self.mcp.selected
            && let Some(snapshot) = self.mcp.snapshots.get(id)
        {
            rows.push(self.label("Tool arguments · JSON"));
            rows.push(self.field("mcp-arguments", 100.));
            for tool in snapshot["tools"].as_array().into_iter().flatten() {
                if let Some(name) = tool["name"].as_str() {
                    rows.push(self.block(vec![
                        self.label(name.to_owned()),
                        self.hint(tool["description"].as_str().unwrap_or("").to_owned()),
                        self.button(
                            format!("mcp-tool-{name}"),
                            "Run tool",
                            Command::Mcp(McpCommand::Call(id.clone(), name.into())),
                            cx,
                        ),
                    ]));
                }
            }
            for resource in snapshot["resources"].as_array().into_iter().flatten() {
                if let Some(uri) = resource["uri"].as_str() {
                    rows.push(self.button(
                        format!("mcp-resource-{uri}"),
                        format!("Preview {uri}"),
                        Command::Mcp(McpCommand::Read(id.clone(), uri.into())),
                        cx,
                    ));
                }
            }
            for prompt in snapshot["prompts"].as_array().into_iter().flatten() {
                if let Some(name) = prompt["name"].as_str() {
                    rows.push(self.button(
                        format!("mcp-prompt-{name}"),
                        format!("Prompt: {name}"),
                        Command::Mcp(McpCommand::Prompt(id.clone(), name.into())),
                        cx,
                    ));
                }
            }
            rows.push(self.hint(serde_json::to_string_pretty(snapshot).unwrap_or_default()));
        }
        if let Some(result) = &self.mcp.result {
            let text = serde_json::to_string_pretty(result).unwrap_or_default();
            rows.push(self.block(vec![
                self.label("Result"),
                self.hint(text.clone()),
                self.button("mcp-copy-result", "Copy result", Command::Copy(text), cx),
            ]));
        }
        rows
    }
}
