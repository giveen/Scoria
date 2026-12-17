use super::*;
use scoria::mcp::{McpClient, McpConfig};

#[derive(Clone)]
pub enum McpCommand {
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

#[derive(Default)]
pub(super) struct McpUi {
    configs: Vec<McpConfig>,
    pub(super) clients: BTreeMap<String, Arc<McpClient>>,
    snapshots: BTreeMap<String, Value>,
    editor: bool,
    selected: Option<String>,
    result: Option<Value>,
}
impl McpUi {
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
            ..Self::default()
        })
    }
}
impl Scoria {
    pub(super) fn mcp_command(
        &mut self,
        command: McpCommand,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.read_only
            && matches!(
                &command,
                McpCommand::Save | McpCommand::Connect(_) | McpCommand::Remove(_)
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
            McpCommand::Edit => {
                self.mcp.editor = true;
                self.inputs["mcp-json"].update(cx,|i,cx|i.set_text("{\n  \"mcpServers\": {\n    \"my-server\": {\n      \"command\": \"\",\n      \"args\": []\n    }\n  }\n}",window,cx));
            }
            McpCommand::Save => {
                let result = (|| -> anyhow::Result<Vec<McpConfig>> {
                    let value: Value = serde_json::from_str(&self.input_text("mcp-json", cx))?;
                    let mut configs = self.mcp.configs.clone();
                    if let Some(servers) = value["mcpServers"].as_object() {
                        for (name, raw) in servers {
                            let mut config: McpConfig = serde_json::from_value(raw.clone())?;
                            config.name = name.clone();
                            config.trusted = false;
                            if !config.url.is_empty() {
                                config.transport = "http".into();
                            }
                            configs.push(config);
                        }
                    } else {
                        let mut config: McpConfig = serde_json::from_value(value)?;
                        config.trusted = false;
                        configs.push(config);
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
                let (tx, rx) = mpsc::channel();
                std::thread::spawn(move || {
                    let result = McpClient::connect(config, vec![])
                        .and_then(|client| {
                            let mut snapshot = client.snapshot()?;
                            let cancel = AtomicBool::new(false);
                            if snapshot["capabilities"]["tools"].is_object() {
                                snapshot["tools"] = serde_json::to_value(client.tools(&cancel)?)?;
                            }
                            if snapshot["capabilities"]["resources"].is_object() {
                                snapshot["resources"] =
                                    serde_json::to_value(client.resources(&cancel)?)?;
                                snapshot["resourceTemplates"] =
                                    serde_json::to_value(client.resource_templates(&cancel)?)?;
                            }
                            if snapshot["capabilities"]["prompts"].is_object() {
                                snapshot["prompts"] =
                                    serde_json::to_value(client.prompts(&cancel)?)?;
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
                                    match result {
                                        Ok((client, snapshot)) => {
                                            this.mcp.clients.insert(id.clone(), client);
                                            this.mcp.snapshots.insert(id.clone(), snapshot);
                                            this.mcp.selected = Some(id);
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
                if let Some(client) = self.mcp.clients.remove(&id) {
                    std::thread::spawn(move || {
                        let _ = client.disconnect();
                    });
                }
                self.mcp.snapshots.remove(&id);
            }
            McpCommand::Remove(id) => {
                if let Some(client) = self.mcp.clients.remove(&id) {
                    std::thread::spawn(move || {
                        let _ = client.disconnect();
                    });
                }
                self.mcp.configs.retain(|c| c.id != id);
                if let Err(e) = self.store.write(
                    "native-mcp",
                    &serde_json::to_value(&self.mcp.configs).unwrap_or_default(),
                ) {
                    self.status = e.to_string();
                }
            }
            McpCommand::Inspect(id) => self.mcp.selected = Some(id),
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
            self.button(
                "mcp-add",
                "Add or import server",
                Command::Mcp(McpCommand::Edit),
                cx,
            ),
        ];
        if self.mcp.editor {
            rows.push(self.block(vec![
                self.label("Server configuration · JSON"),
                self.field("mcp-json", 280.),
                self.button(
                    "mcp-save",
                    "Save configuration",
                    Command::Mcp(McpCommand::Save),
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
                        .gap(px(6.))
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
                            "Remove",
                            Command::Mcp(McpCommand::Remove(config.id.clone())),
                            cx,
                        ))
                        .into_any_element(),
                ]));
        }
        if self.mcp.configs.is_empty() {
            rows.push(self.block(vec![self.hint("No servers yet. Add a stdio command or a Streamable HTTP URL. Servers start only when you connect them.")]));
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
