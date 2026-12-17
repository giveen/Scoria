use super::*;
use scoria::basalt::BasaltManager;

#[derive(Clone)]
pub enum BasaltCommand {
    Inspect,
    Config(String),
    Launch,
    Stop,
    Status,
    Metrics,
    Load,
    Unload,
    Reserve,
}
#[derive(Default)]
pub(super) struct BasaltUi {
    manager: Option<Arc<BasaltManager>>,
    pub(super) info: Value,
    response: Value,
    busy: bool,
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
    pub(super) fn basalt_command(&mut self, command: BasaltCommand, cx: &mut Context<Self>) {
        if self.read_only {
            self.status =
                "This profile is read-only because a data file could not be loaded.".into();
            return;
        }
        if self.basalt.busy {
            return;
        }
        let Some(manager) = self.basalt.manager.clone() else {
            self.status = "Basalt configuration could not be loaded.".into();
            return;
        };
        let dir = self.input_text("basalt-dir", cx);
        let config = self.input_text("basalt-config", cx);
        let address = self.input_text("base_url", cx);
        let model = self.input_text("provider_model", cx);
        let reserve = self.input_text("basalt-reserve", cx);
        let reserve = if reserve.trim().is_empty() {
            None
        } else {
            match reserve.parse::<f64>() {
                Ok(n) if n.is_finite() && n >= 0. => Some(n),
                _ => {
                    self.status = "VRAM reserve must be a nonnegative number of MiB.".into();
                    return;
                }
            }
        };
        self.basalt.busy = true;
        self.status = "Working…".into();
        let (tx, rx) = mpsc::channel();
        std::thread::spawn(move || {
            let result = (|| -> anyhow::Result<(Value, Value)> {
                let response = match command {
                    BasaltCommand::Inspect => manager.set_paths(Some(&dir), Some(&config))?,
                    BasaltCommand::Config(path) => manager.set_paths(None, Some(&path))?,
                    BasaltCommand::Launch => manager.launch()?,
                    BasaltCommand::Stop => manager.stop()?,
                    BasaltCommand::Status => manager.server_status(&address)?,
                    BasaltCommand::Metrics => manager.metrics(&address)?,
                    BasaltCommand::Load => manager
                        .load_model(&address, (!model.is_empty()).then_some(model.as_str()))?,
                    BasaltCommand::Unload => manager
                        .unload_model(&address, (!model.is_empty()).then_some(model.as_str()))?,
                    BasaltCommand::Reserve => manager.set_vram(&address, reserve)?,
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
                            this.basalt.busy = false;
                            match result {
                                Ok((info, response)) => {
                                    this.basalt.info = info;
                                    this.basalt.response = response;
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
                            this.basalt.busy = false;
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
    fn basalt_button(
        &self,
        id: &str,
        text: &str,
        command: BasaltCommand,
        cx: &Context<Self>,
    ) -> AnyElement {
        self.button(id.to_owned(), text.to_owned(), Command::Basalt(command), cx)
    }
    pub(super) fn basalt_settings(&self, cx: &Context<Self>) -> Vec<AnyElement> {
        let mut rows = vec![
            self.block(vec![
                self.label(self.t("settings.basalt.dir")),
                self.hint(self.t("settings.basalt.dir.hint")),
                self.field("basalt-dir", 48.),
                self.basalt_button("basalt-inspect", "Find configs", BasaltCommand::Inspect, cx),
            ]),
            self.block(vec![
                self.label(self.t("settings.basalt.config")),
                self.field("basalt-config", 48.),
            ]),
        ];
        for (i, config) in self.basalt.info["configs"]
            .as_array()
            .into_iter()
            .flatten()
            .enumerate()
        {
            if let Some(file) = config["file"].as_str() {
                rows.push(self.button(
                    format!("basalt-config-{i}"),
                    config["name"].as_str().unwrap_or(file).to_owned(),
                    Command::Basalt(BasaltCommand::Config(file.into())),
                    cx,
                ));
            }
        }
        rows.push(self.block(vec![
                self.label(self.t("settings.basalt.server")),
                self.hint(format!(
                    "{} · {}",
                    self.basalt.info["state"].as_str().unwrap_or("stopped"),
                    self.basalt.info["address"].as_str().unwrap_or("")
                )),
                div()
                    .flex()
                    .gap(px(8.))
                    .child(self.basalt_button("basalt-launch", "Launch", BasaltCommand::Launch, cx))
                    .child(self.basalt_button("basalt-stop", "Stop", BasaltCommand::Stop, cx))
                    .child(self.basalt_button(
                        "basalt-status",
                        "Refresh status",
                        BasaltCommand::Status,
                        cx,
                    ))
                    .into_any_element(),
            ]));
        rows.push(self.block(vec![
                self.label("Model management"),
                div()
                    .flex()
                    .gap(px(8.))
                    .child(self.basalt_button("basalt-load", "Load model", BasaltCommand::Load, cx))
                    .child(self.basalt_button(
                        "basalt-unload",
                        "Unload model",
                        BasaltCommand::Unload,
                        cx,
                    ))
                    .child(self.basalt_button(
                        "basalt-metrics",
                        "Telemetry",
                        BasaltCommand::Metrics,
                        cx,
                    ))
                    .into_any_element(),
                self.label("VRAM reserve · MiB"),
                self.field("basalt-reserve", 48.),
                self.basalt_button(
                    "basalt-set-reserve",
                    "Apply reserve",
                    BasaltCommand::Reserve,
                    cx,
                ),
            ]));
        if let Some(logs) = self.basalt.info["logs"].as_array() {
            rows.push(self.block(vec![
                    self.label("Server logs"),
                    self.hint(
                        logs.iter()
                            .filter_map(Value::as_str)
                            .collect::<Vec<_>>()
                            .join("\n"),
                    ),
                ]));
        }
        if !self.basalt.response.is_null() {
            rows.push(self.block(vec![
                self.label("Server response"),
                self.hint(serde_json::to_string_pretty(&self.basalt.response).unwrap_or_default()),
            ]));
        }
        rows
    }
}
