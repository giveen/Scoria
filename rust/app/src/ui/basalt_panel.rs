use super::*;
use scoria::basalt::BasaltManager;

#[derive(Clone)]
pub enum BasaltCommand {
    Inspect,
    Config(String),
    PickDir,
    PickConfig,
    Configs,
    Logs,
    Launch,
    Stop,
    Metrics,
    LoadModel(String),
    UnloadModel(String),
    Reserve,
}
#[derive(Default)]
pub(super) struct BasaltUi {
    pub(super) manager: Option<Arc<BasaltManager>>,
    pub(super) info: Value,
    pub(super) response: Value,
    pub(super) telemetry: Value,
    pub(super) painted: Value,
    pub(super) telemetry_time: String,
    pub(super) server: Value,
    last_poll: Option<std::time::Instant>,
    revision: u64,
    pending: std::collections::BTreeSet<String>,
    pub(super) logs_open: bool,
    pub(super) configs_open: bool,
    painted_dir: String,
    pending_address: Option<String>,
}
impl BasaltUi {
    pub(super) fn status_reader(&self) -> Option<Arc<BasaltManager>> {
        self.manager.clone()
    }
    pub(super) fn peer(&self) -> Self {
        Self {
            manager: self.manager.clone(),
            info: self.info.clone(),
            ..Self::default()
        }
    }
    pub(super) fn load(store: &Store) -> anyhow::Result<Self> {
        let manager = Arc::new(BasaltManager::new(store.clone())?);
        let info = manager.status()?;
        Ok(Self {
            manager: Some(manager),
            info,
            ..Self::default()
        })
    }
}
impl Scoria {
    fn basalt_updated_info(&mut self, info: Value, cx: &mut Context<Self>) {
        let previous = self.basalt.info["state"].as_str().unwrap_or("").to_owned();
        let previous_context = self.basalt.info.pointer("/selected/maxContext").cloned();
        let address = info["address"].as_str().unwrap_or("").to_owned();
        let current = self
            .shared_providers
            .lock()
            .ok()
            .and_then(|configs| configs.get("basalt").map(|config| config.base_url.clone()))
            .unwrap_or_default();
        if !address.is_empty() && (current.trim().is_empty() || info["state"] != previous) {
            self.basalt.pending_address = Some(address);
        }
        self.basalt.info = info;
        let config = self.basalt.info["config"].as_str().unwrap_or("").to_owned();
        self.inputs["basalt-config"].update(cx, |input, cx| input.set_external_text(config, cx));
        let dir = self.basalt.info["dir"].as_str().unwrap_or("").to_owned();
        if self.input_text("basalt-dir", cx) == self.basalt.painted_dir {
            self.inputs["basalt-dir"]
                .update(cx, |input, cx| input.set_external_text(dir.clone(), cx));
        }
        self.basalt.painted_dir = dir;
        if previous_context != self.basalt.info.pointer("/selected/maxContext").cloned() {
            let own = self
                .models
                .iter()
                .filter(|model| model["provider"] == "basalt")
                .cloned()
                .collect::<Vec<_>>();
            let rows = self.hand_rows("basalt", &own);
            self.models.retain(|model| model["provider"] != "basalt");
            self.models.extend(rows);
            self.publish_models();
        }
    }
    pub(super) fn start_basalt_updates(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.inputs["basalt-dir"].update(cx, |input, cx| {
            input.set_placeholder("/mnt/storage/Projects/basalt".into(), cx)
        });
        self.inputs["basalt-reserve"]
            .update(cx, |input, cx| input.set_placeholder("auto".into(), cx));
        for (key, name) in [("basalt-dir", "dir"), ("basalt-config", "config")] {
            let value = self.basalt.info[name].as_str().unwrap_or("").to_owned();
            self.inputs[key].update(cx, |input, cx| input.set_external_text(value, cx));
        }
        self.basalt.painted_dir = self.basalt.info["dir"].as_str().unwrap_or("").into();
        let info = self.basalt.info.clone();
        self.basalt_updated_info(info, cx);
        let focus = self.inputs["basalt-dir"].read(cx).focus_handle(cx);
        self.subscriptions
            .push(cx.on_blur(&focus, window, |this, _, cx| {
                if this.input_text("basalt-dir", cx).trim()
                    != this.basalt.info["dir"].as_str().unwrap_or("")
                {
                    this.basalt_command(BasaltCommand::Inspect, cx);
                }
            }));
        cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor()
                    .timer(Duration::from_millis(300))
                    .await;
                let Ok(work) = this.update(cx, |this, cx| {
                    let manager = this.basalt.manager.clone()?;
                    let revision = manager.revision();
                    let changed = revision != this.basalt.revision;
                    this.basalt.revision = revision;
                    let active = this.settings.as_deref() == Some("providers")
                        && this.provider_page.as_deref() == Some("basalt");
                    if active && let Some(address) = this.basalt.pending_address.take() {
                        this.inputs["base_url"]
                            .update(cx, |input, cx| input.set_external_text(address, cx));
                        this.provider_card_changed("base_url", cx);
                    }
                    let address = this
                        .shared_providers
                        .lock()
                        .ok()
                        .and_then(|configs| {
                            configs.get("basalt").map(|config| config.base_url.clone())
                        })
                        .unwrap_or_default();
                    let poll = active
                        && !address.trim().is_empty()
                        && this
                            .basalt
                            .last_poll
                            .is_none_or(|last| last.elapsed() >= Duration::from_secs(2));
                    if poll {
                        this.basalt.last_poll = Some(std::time::Instant::now());
                    }
                    (changed || poll).then_some((manager, changed, poll, address))
                }) else {
                    break;
                };
                let Some((manager, changed, poll, address)) = work else {
                    continue;
                };
                let result = cx
                    .background_executor()
                    .spawn(async move {
                        let info = changed.then(|| manager.status());
                        let telemetry = poll.then(|| {
                            std::thread::scope(|scope| {
                                let metrics = scope.spawn(|| manager.metrics(&address));
                                let status = manager.server_status(&address);
                                (
                                    metrics.join().unwrap_or_else(|_| {
                                        Err(anyhow::anyhow!("Basalt telemetry worker ended"))
                                    }),
                                    status,
                                )
                            })
                        });
                        (info, telemetry, address)
                    })
                    .await;
                let _ = this.update(cx, |this, cx| {
                    if let Some(Ok(info)) = result.0 {
                        this.basalt_updated_info(info, cx);
                    }
                    if let Some((metrics, status)) = result.1
                        && this
                            .shared_providers
                            .lock()
                            .ok()
                            .and_then(|configs| {
                                configs.get("basalt").map(|config| config.base_url.clone())
                            })
                            .as_deref()
                            == Some(result.2.as_str())
                    {
                        this.basalt.telemetry = metrics.unwrap_or(Value::Null);
                        this.basalt.server = status.unwrap_or(Value::Null);
                        let painted = scoria::basalt_card::metrics(&this.basalt.telemetry);
                        if painted["live"] == true {
                            this.basalt.painted = painted;
                            this.basalt.telemetry_time =
                                chrono::Local::now().format("%H:%M:%S").to_string();
                        }
                    }
                    cx.notify();
                });
            }
        })
        .detach();
    }
    pub(super) fn basalt_command(&mut self, command: BasaltCommand, cx: &mut Context<Self>) {
        if self.read_only {
            self.status =
                "This profile is read-only because a data file could not be loaded.".into();
            return;
        }
        match command {
            BasaltCommand::Configs => {
                self.basalt.configs_open = !self.basalt.configs_open;
                cx.notify();
                return;
            }
            BasaltCommand::Logs => {
                self.basalt.logs_open = !self.basalt.logs_open;
                cx.notify();
                return;
            }
            BasaltCommand::Metrics => {
                self.basalt.last_poll = None;
                cx.notify();
                return;
            }
            BasaltCommand::PickDir | BasaltCommand::PickConfig => {
                let directory = matches!(command, BasaltCommand::PickDir);
                let paths = cx.prompt_for_paths(PathPromptOptions {
                    files: !directory,
                    directories: directory,
                    multiple: false,
                    prompt: Some(self.t("settings.basalt.browse").into()),
                });
                cx.spawn(async move |this, cx| match paths.await {
                    Ok(Ok(Some(paths))) => {
                        if let Some(path) = paths.first() {
                            let path = path.to_string_lossy().into_owned();
                            let _ = this.update(cx, |this, cx| {
                                if directory {
                                    this.inputs["basalt-dir"]
                                        .update(cx, |input, cx| input.set_external_text(path, cx));
                                    this.inputs["basalt-config"].update(cx, |input, cx| {
                                        input.set_external_text(String::new(), cx)
                                    });
                                    this.basalt_command(BasaltCommand::Inspect, cx);
                                } else {
                                    if this.input_text("basalt-dir", cx).trim().is_empty() {
                                        let dir = PathBuf::from(&path)
                                            .parent()
                                            .map(|path| path.to_string_lossy().into_owned())
                                            .unwrap_or_default();
                                        this.inputs["basalt-dir"].update(cx, |input, cx| {
                                            input.set_external_text(dir, cx)
                                        });
                                    }
                                    this.basalt_command(BasaltCommand::Config(path), cx);
                                }
                            });
                        }
                    }
                    Ok(Ok(None)) => {}
                    error => {
                        let _ = this.update(cx, |this, cx| {
                            this.status = format!("Could not choose a Basalt path: {error:?}");
                            cx.notify();
                        });
                    }
                })
                .detach();
                return;
            }
            _ => {}
        }
        let operation = match &command {
            BasaltCommand::LoadModel(model) | BasaltCommand::UnloadModel(model) => {
                format!("model:{model}")
            }
            BasaltCommand::Reserve => "vram".into(),
            BasaltCommand::Stop => "stop".into(),
            _ => "engine".into(),
        };
        if self.basalt.pending.contains(&operation) {
            return;
        }
        let Some(manager) = self.basalt.manager.clone() else {
            self.status = "Basalt configuration could not be loaded.".into();
            return;
        };
        let dir = self.input_text("basalt-dir", cx);
        let config = self.input_text("basalt-config", cx);
        let address = self.input_text("base_url", cx);
        let reserve = self.input_text("basalt-reserve", cx);
        let reserve = if !matches!(command, BasaltCommand::Reserve) || reserve.trim().is_empty() {
            None
        } else {
            match scoria::basalt_card::reserve(&reserve) {
                Ok(value) => value,
                Err(error) => {
                    self.basalt.response = json!({"ok":false,"error":error});
                    cx.notify();
                    return;
                }
            }
        };
        self.basalt.pending.insert(operation.clone());
        self.status = "Working…".into();
        let (tx, rx) = mpsc::channel();
        std::thread::spawn(move || {
            let result = (|| -> anyhow::Result<(Value, Value)> {
                let response = match command {
                    BasaltCommand::Inspect => manager.set_paths(Some(&dir), Some(&config))?,
                    BasaltCommand::Config(path) => manager.set_paths(Some(&dir), Some(&path))?,
                    BasaltCommand::Launch => {
                        manager.set_paths(Some(&dir), Some(&config))?;
                        manager.launch()?
                    }
                    BasaltCommand::Stop => manager.stop()?,
                    BasaltCommand::Metrics => manager.metrics(&address)?,
                    BasaltCommand::LoadModel(model) => {
                        manager.load_model(&address, Some(&model))?
                    }
                    BasaltCommand::UnloadModel(model) => {
                        manager.unload_model(&address, Some(&model))?
                    }
                    BasaltCommand::Reserve => manager.set_vram(&address, reserve)?,
                    _ => Value::Null,
                };
                Ok((manager.status()?, response))
            })()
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
                            this.basalt.pending.remove(&operation);
                            match result {
                                Ok((info, response)) => {
                                    this.basalt_updated_info(info, cx);
                                    this.basalt.response = response;
                                    this.basalt.last_poll = None;
                                    this.basalt.configs_open = false;
                                    this.status.clear();
                                }
                                Err(e) => this.status = e,
                            };
                            cx.notify();
                        });
                        break;
                    }
                    Err(mpsc::TryRecvError::Disconnected) => {
                        let _ = this.update(cx, |this, cx| {
                            this.basalt.pending.remove(&operation);
                            this.status = "Basalt operation ended without a result.".into();
                            cx.notify();
                        });
                        break;
                    }
                    Err(mpsc::TryRecvError::Empty) => {}
                }
            }
        })
        .detach();
    }
    pub(super) fn basalt_button(
        &self,
        id: &str,
        text: &str,
        command: BasaltCommand,
        cx: &Context<Self>,
    ) -> AnyElement {
        let p = self.palette();
        let primary = matches!(command, BasaltCommand::Launch);
        let select = matches!(command, BasaltCommand::Configs);
        div()
            .id(SharedString::from(id.to_owned()))
            .focusable()
            .tab_stop(true)
            .role(Role::Button)
            .aria_label(text.to_owned())
            .h(design(34.))
            .px(design(16.))
            .rounded(design(17.))
            .flex()
            .items_center()
            .justify_center()
            .text_size(design(13.5))
            .font_weight(FontWeight::SEMIBOLD)
            .bg(rgb(if primary { p.accent } else { p.raised }))
            .text_color(rgb(if primary { 0x101010 } else { p.text }))
            .cursor_pointer()
            .when(select, |style| style.w_full())
            .on_click(cx.listener(move |this, _, window, cx| {
                this.command(Command::Basalt(command.clone()), window, cx)
            }))
            .child(text.to_owned())
            .into_any_element()
    }
    fn basalt_row(
        &self,
        width: f32,
        label: String,
        hint: AnyElement,
        control: AnyElement,
    ) -> AnyElement {
        div()
            .border_t(design(1.))
            .border_color(rgb(self.palette().border))
            .py(design(18.))
            .flex()
            .gap(design(24.))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .flex_col()
                    .gap(design(4.))
                    .child(self.label(label))
                    .child(hint),
            )
            .child(div().w(design(width)).flex_shrink_0().child(control))
            .into_any_element()
    }
    fn basalt_action(
        &self,
        id: &str,
        key: &str,
        command: BasaltCommand,
        enabled: bool,
        cx: &Context<Self>,
    ) -> AnyElement {
        let text = self.t(&format!("settings.basalt.{key}"));
        if enabled {
            self.basalt_button(id, &text, command, cx)
        } else {
            let p = self.palette();
            let primary = matches!(command, BasaltCommand::Launch);
            div()
                .id(SharedString::from(id.to_owned()))
                .focusable()
                .tab_stop(false)
                .role(Role::Button)
                .aria_label(format!("{text} (unavailable)"))
                .opacity(0.45)
                .h(design(34.))
                .px(design(16.))
                .rounded(design(17.))
                .flex()
                .items_center()
                .justify_center()
                .text_size(design(13.5))
                .font_weight(FontWeight::SEMIBOLD)
                .bg(rgb(if primary { p.accent } else { p.raised }))
                .text_color(rgb(if primary { 0x101010 } else { p.text }))
                .child(text)
                .into_any_element()
        }
    }
    pub(super) fn basalt_settings(&self, cx: &Context<Self>) -> Vec<AnyElement> {
        let p = self.palette();
        let t = |key: &str| self.t(&format!("settings.basalt.{key}"));
        let info = &self.basalt.info;
        let state = info["state"].as_str().unwrap_or("stopped");
        let running = matches!(state, "running" | "starting");
        let enabled = !self.basalt.pending.contains("engine");
        let mut rows = self.provider_card_header("basalt", cx);
        rows.push(
            self.basalt_row(
                360.0,
                t("dir"),
                self.card_hint(t("dir.hint")),
                div()
                    .flex()
                    .gap(design(6.))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .child(self.card_field("basalt-dir", cx)),
                    )
                    .child(self.basalt_action(
                        "basalt-pick-dir",
                        "browse",
                        BasaltCommand::PickDir,
                        enabled,
                        cx,
                    ))
                    .into_any_element(),
            ),
        );
        let configs = info["configs"].as_array();
        let config = info["config"].as_str().unwrap_or("");
        let name = PathBuf::from(config)
            .file_name()
            .map(|name| name.to_string_lossy().into_owned())
            .unwrap_or_else(|| t("noConfigs"));
        let select = if configs.is_some_and(|configs| !configs.is_empty()) {
            self.basalt_button("basalt-config-menu", &name, BasaltCommand::Configs, cx)
        } else {
            let p = self.palette();
            div()
                .h(design(34.))
                .px(design(14.))
                .rounded(design(17.))
                .bg(rgb(p.raised))
                .border(design(1.))
                .border_color(rgb(p.border))
                .flex()
                .items_center()
                .justify_between()
                .text_size(design(13.))
                .text_color(rgb(p.muted))
                .child(t(if config.is_empty() {
                    "noConfigs"
                } else {
                    "customConfig"
                }))
                .child(
                    svg()
                        .path("chevron-down.svg")
                        .size(design(12.))
                        .text_color(rgb(p.muted)),
                )
                .into_any_element()
        };
        let mut choose = div()
            .flex()
            .flex_col()
            .gap(design(6.))
            .child(
                div()
                    .flex()
                    .gap(design(6.))
                    .child(div().flex_1().min_w_0().child(select))
                    .child(self.basalt_action(
                        "basalt-pick-config",
                        "browse",
                        BasaltCommand::PickConfig,
                        enabled,
                        cx,
                    )),
            )
            .child(self.card_hint(config.into()));
        if self.basalt.configs_open {
            for (i, item) in configs.into_iter().flatten().enumerate() {
                if let Some(file) = item["file"].as_str() {
                    choose = choose.child(self.basalt_button(
                        &format!("basalt-config-{i}"),
                        &format!(
                            "{} ({})",
                            item["name"].as_str().unwrap_or(file),
                            item["port"]
                        ),
                        BasaltCommand::Config(file.into()),
                        cx,
                    ));
                }
            }
        }
        rows.push(self.basalt_row(
            360.0,
            t("config"),
            self.card_hint(t("config.hint")),
            choose.into_any_element(),
        ));
        let mut server = div().flex().flex_col().gap(design(7.)).child(
            div()
                .flex()
                .items_center()
                .gap(design(8.))
                .child(if running {
                    self.basalt_action(
                        "basalt-stop",
                        "stop",
                        BasaltCommand::Stop,
                        !self.basalt.pending.contains("stop"),
                        cx,
                    )
                } else {
                    self.basalt_action(
                        "basalt-launch",
                        "launch",
                        BasaltCommand::Launch,
                        enabled && info["hasBinary"] == true && !config.is_empty(),
                        cx,
                    )
                })
                .child(self.card_hint(t(&format!("state.{state}")))),
        );
        let error = info["error"].as_str().unwrap_or("");
        let message = if !error.is_empty() {
            error.into()
        } else if running {
            t("runningAt").replace("{address}", info["address"].as_str().unwrap_or(""))
        } else {
            String::new()
        };
        server = server.child(self.card_hint(message));
        if let Some(logs) = info["logs"].as_array().filter(|logs| !logs.is_empty()) {
            let p = self.palette();
            server = server.child(
                div()
                    .id("basalt-logs")
                    .role(Role::Button)
                    .h(design(34.))
                    .px(design(14.))
                    .rounded(design(17.))
                    .bg(rgb(p.raised))
                    .flex()
                    .items_center()
                    .gap(design(6.))
                    .text_size(design(13.5))
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(rgb(p.text))
                    .cursor_pointer()
                    .child(
                        svg()
                            .path(if self.basalt.logs_open {
                                "chevron-down.svg"
                            } else {
                                "chevron-right.svg"
                            })
                            .size(design(12.))
                            .text_color(rgb(p.muted)),
                    )
                    .child(t("logs"))
                    .on_click(cx.listener(|this, _, window, cx| {
                        this.command(Command::Basalt(BasaltCommand::Logs), window, cx)
                    })),
            );
            if self.basalt.logs_open {
                server = server.child(
                    div().text_size(design(11.)).font_family("monospace").child(
                        logs.iter()
                            .filter_map(Value::as_str)
                            .collect::<Vec<_>>()
                            .join("\n"),
                    ),
                );
            }
        }
        rows.push(self.basalt_row(
            160.0,
            t("server"),
            self.card_hint(t("server.hint")),
            server.into_any_element(),
        ));
        rows.push(
            self.basalt_row(
                260.0,
                t("address"),
                self.card_hint(t("address.hint")),
                div()
                    .flex()
                    .flex_col()
                    .gap(design(6.))
                    .child(self.card_field("base_url", cx))
                    .child(self.card_hint(self.provider_card_status("basalt")))
                    .into_any_element(),
            ),
        );
        for (field, key) in [
            ("provider_model", "models"),
            ("provider_context", "context"),
        ] {
            rows.push(self.card_row(
                t(key),
                self.card_hint(t(&format!("{key}.hint"))),
                self.card_field(field, cx),
            ));
        }
        let address = self
            .providers
            .get("basalt")
            .map(|config| config.base_url.as_str())
            .unwrap_or("");
        let mut telemetry = div().flex().flex_col().gap(design(9.)).child(
            div()
                .flex()
                .items_center()
                .gap(design(6.))
                .child(div().size(design(7.)).rounded_full().bg(rgb(
                    if self.basalt.telemetry["ok"] == true {
                        0x69b991
                    } else {
                        p.muted
                    },
                )))
                .child(self.card_hint(if self.basalt.telemetry["ok"] == true {
                    t("telemetry.live").replace("{time}", &self.basalt.telemetry_time)
                } else if address.trim().is_empty() {
                    t("telemetry.idle")
                } else {
                    t("telemetry.unavailable")
                }))
                .child(self.basalt_action(
                    "basalt-refresh",
                    "telemetry.refresh",
                    BasaltCommand::Metrics,
                    true,
                    cx,
                )),
        );
        if self.basalt.painted["live"] == true {
            for group in [
                [("tps", "throughput"), ("req", "requests")],
                [("cache", "cache"), ("tokens", "tokens")],
                [("gpu", "gpu"), ("ram", "ram")],
            ] {
                telemetry = telemetry.child(div().flex().gap(design(7.)).children(group.map(
                    |(key, label)| {
                        let mut card = div()
                            .flex_1()
                            .min_w_0()
                            .rounded(design(9.))
                            .border(design(1.))
                            .border_color(rgb(p.border))
                            .p(design(8.))
                            .flex()
                            .flex_col()
                            .gap(design(4.))
                            .child(self.card_hint(t(&format!("telemetry.{label}"))))
                            .child(
                                div().text_size(design(14.)).child(
                                    self.basalt.painted["values"][key]
                                        .as_str()
                                        .unwrap_or("—")
                                        .to_owned(),
                                ),
                            );
                        if matches!(key, "gpu" | "ram") {
                            let bar = format!("{key}-bar");
                            let width = self.basalt.painted["bars"][&bar]
                                .as_str()
                                .unwrap_or("0%")
                                .trim_end_matches('%')
                                .parse::<f32>()
                                .unwrap_or(0.)
                                .clamp(0., 100.);
                            card = card.child(
                                div().h(design(3.)).rounded_full().bg(rgb(p.border)).child(
                                    div().h_full().w(relative(width / 100.)).bg(rgb(p.accent)),
                                ),
                            );
                        }
                        let sub = format!("{key}-sub");
                        card.child(
                            self.card_hint(
                                self.basalt.painted["sub"][&sub]
                                    .as_str()
                                    .unwrap_or("")
                                    .into(),
                            ),
                        )
                        .into_any_element()
                    },
                )));
            }
        }
        rows.push(self.basalt_row(
            320.0,
            t("telemetry"),
            self.card_hint(t("telemetry.hint")),
            telemetry.into_any_element(),
        ));
        let models = scoria::basalt_card::models(&self.basalt.server);
        if !models.is_empty() {
            let mut controls = div().flex().flex_col().gap(design(9.));
            for (i, model) in models.iter().enumerate() {
                let id = model["id"].as_str().unwrap_or("");
                let loaded = model["loaded"] == true;
                controls = controls.child(
                    div()
                        .flex()
                        .items_center()
                        .gap(design(6.))
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .text_size(design(13.))
                                .child(id.to_owned()),
                        )
                        .child(self.card_hint(model["state"].as_str().unwrap_or("").into()))
                        .child(self.basalt_action(
                            &format!("basalt-model-{i}"),
                            if loaded { "unload" } else { "load" },
                            if loaded {
                                BasaltCommand::UnloadModel(id.into())
                            } else {
                                BasaltCommand::LoadModel(id.into())
                            },
                            !self.basalt.pending.contains(&format!("model:{id}"))
                                && model["disabled"] != true,
                            cx,
                        )),
                );
            }
            controls = controls.child(self.card_hint(t("vram"))).child(
                div()
                    .flex()
                    .gap(design(6.))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .child(self.card_field("basalt-reserve", cx)),
                    )
                    .child(self.basalt_action(
                        "basalt-vram",
                        "vram.apply",
                        BasaltCommand::Reserve,
                        !self.basalt.pending.contains("vram"),
                        cx,
                    )),
            );
            rows.push(self.basalt_row(
                320.0,
                t("modelsCtrl"),
                self.card_hint(t("modelsCtrl.hint")),
                controls.into_any_element(),
            ));
        }
        let response = &self.basalt.response;
        let status = if response["ok"] == false {
            response["error"].as_str().unwrap_or("")
        } else {
            response
                .pointer("/data/status")
                .and_then(Value::as_str)
                .unwrap_or("")
        };
        if !status.is_empty() {
            rows.push(
                div()
                    .id("basalt-operation-status")
                    .role(Role::Status)
                    .text_size(design(12.))
                    .child(status.to_owned())
                    .into_any_element(),
            );
        }
        rows
    }
}
