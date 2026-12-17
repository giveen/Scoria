use super::*;

#[derive(Clone, Copy)]
pub enum CopilotCommand {
    Status,
    Models,
    Cancel,
}
pub(super) struct CopilotUi {
    view: Value,
    busy: bool,
    error: String,
    epoch: u64,
    cancel: Arc<AtomicBool>,
}
impl Default for CopilotUi {
    fn default() -> Self {
        Self {
            view: json!({"connected":false}),
            busy: false,
            error: String::new(),
            epoch: 0,
            cancel: Arc::new(AtomicBool::new(false)),
        }
    }
}
impl CopilotUi {
    pub(super) fn connected(&self) -> bool {
        self.view["connected"] == true
    }
}
impl Drop for CopilotUi {
    fn drop(&mut self) {
        self.cancel.store(true, Ordering::Release);
    }
}
impl Scoria {
    pub(super) fn copilot_command(&mut self, command: CopilotCommand, cx: &mut Context<Self>) {
        if matches!(command, CopilotCommand::Cancel) {
            self.copilot.cancel.store(true, Ordering::Release);
            self.copilot.epoch = self.copilot.epoch.wrapping_add(1);
            self.copilot.busy = false;
            self.copilot.error.clear();
            cx.notify();
            return;
        }
        if self.copilot.busy {
            return;
        }
        if matches!(command, CopilotCommand::Models) {
            self.save_provider(cx);
        }
        let Some(config) = self.providers.get("copilot").cloned() else {
            return;
        };
        self.copilot.cancel.store(true, Ordering::Release);
        self.copilot.cancel = Arc::new(AtomicBool::new(false));
        let cancel = self.copilot.cancel.clone();
        self.copilot.epoch = self.copilot.epoch.wrapping_add(1);
        let epoch = self.copilot.epoch;
        self.copilot.busy = true;
        self.copilot.error.clear();
        let (tx, rx) = mpsc::channel();
        std::thread::spawn(move || {
            let result = (|| -> anyhow::Result<(Value, Option<Vec<Value>>)> {
                let view = scoria::copilot::status(&config, &cancel)?;
                let models =
                    if matches!(command, CopilotCommand::Models) && view["connected"] == true {
                        Some(scoria::copilot::models(&config, &cancel)?)
                    } else {
                        None
                    };
                Ok((view, models))
            })()
            .map_err(|error| error.to_string());
            let _ = tx.send(result);
        });
        cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor()
                    .timer(Duration::from_millis(30))
                    .await;
                let mut done = false;
                if this
                    .update(cx, |this, cx| {
                        if this.copilot.epoch != epoch {
                            done = true;
                            return;
                        }
                        match rx.try_recv() {
                            Ok(result) => {
                                done = true;
                                this.copilot.busy = false;
                                match result {
                                    Ok((view, models)) => {
                                        this.copilot.view = view;
                                        if let Some(models) = models {
                                            this.models
                                                .retain(|model| model["provider"] != "copilot");
                                            this.status =
                                                format!("{} Copilot models found", models.len());
                                            this.models.extend(models);
                                            this.publish_models();
                                            this.sync_picker_sections(cx);
                                        }
                                    }
                                    Err(error) => {
                                        this.copilot.view["connected"] = json!(false);
                                        this.copilot.error = error;
                                    }
                                }
                                cx.notify();
                            }
                            Err(mpsc::TryRecvError::Disconnected) => {
                                this.copilot.busy = false;
                                this.copilot.error = "Copilot account worker stopped.".into();
                                done = true;
                                cx.notify();
                            }
                            Err(mpsc::TryRecvError::Empty) => {}
                        }
                    })
                    .is_err()
                    || done
                {
                    break;
                }
            }
        })
        .detach();
        cx.notify();
    }
    pub(super) fn copilot_settings(&self, cx: &Context<Self>) -> Vec<AnyElement> {
        let mut out = vec![self.hint("Copilot uses your installed official GitHub Copilot CLI. Sign in with copilot login in a terminal, or supply a GitHub token with Copilot Requests permission.")];
        if self.copilot.view["connected"] == true {
            out.push(self.label(format!(
                    "Connected as {}",
                    self.copilot.view["login"]
                        .as_str()
                        .filter(|name| !name.is_empty())
                        .unwrap_or("Copilot CLI account")
                )));
        } else if self.copilot.view["installed"] == false {
            out.push(self.hint(
                "GitHub Copilot CLI was not found. Install it or choose its executable below.",
            ));
        } else if self.copilot.view["installed"] == true && self.copilot.error.is_empty() {
            out.push(
                self.hint(
                    self.copilot.view["message"]
                        .as_str()
                        .filter(|message| !message.is_empty())
                        .unwrap_or("Copilot CLI is not signed in. Run copilot login in a terminal.")
                        .to_owned(),
                ),
            );
        }
        if let Some(path) = self.copilot.view["cliPath"]
            .as_str()
            .filter(|path| !path.is_empty())
        {
            out.push(self.hint(path.to_owned()));
        }
        out.push(self.button(
            "copilot-status",
            "Refresh account",
            Command::Copilot(CopilotCommand::Status),
            cx,
        ));
        out.push(self.button(
            "copilot-models",
            "Refresh models",
            Command::Copilot(CopilotCommand::Models),
            cx,
        ));
        if self.copilot.busy {
            out.push(self.hint("Checking the official Copilot CLI…"));
            out.push(self.button(
                "copilot-cancel",
                "Cancel check",
                Command::Copilot(CopilotCommand::Cancel),
                cx,
            ));
        }
        if !self.copilot.error.is_empty() {
            out.push(self.hint(self.copilot.error.clone()));
        }
        out
    }
}
