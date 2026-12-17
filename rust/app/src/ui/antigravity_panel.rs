use super::*;
#[derive(Clone, Copy)]
pub enum AntigravityCommand {
    Status,
    Models,
    Login(&'static str),
    Cancel,
    Disconnect,
}
pub(super) struct AntigravityUi {
    view: Value,
    account: Value,
    busy: bool,
    error: String,
    epoch: u64,
    cancel: Arc<AtomicBool>,
    pub(super) commands: Vec<Value>,
}
impl Default for AntigravityUi {
    fn default() -> Self {
        Self {
            view: json!({"connected":false}),
            account: Value::Null,
            busy: false,
            error: String::new(),
            epoch: 0,
            cancel: Arc::new(AtomicBool::new(false)),
            commands: Vec::new(),
        }
    }
}
impl AntigravityUi {
    pub(super) fn connected(&self) -> bool {
        self.view["connected"] == true
    }
}
impl Drop for AntigravityUi {
    fn drop(&mut self) {
        self.cancel.store(true, Ordering::Release);
    }
}
impl Scoria {
    pub(super) fn antigravity_command(
        &mut self,
        command: AntigravityCommand,
        cx: &mut Context<Self>,
    ) {
        if matches!(command, AntigravityCommand::Disconnect) {
            self.antigravity.cancel.store(true, Ordering::Release);
            self.antigravity.epoch = self.antigravity.epoch.wrapping_add(1);
            self.antigravity.view = json!({"connected":false});
            self.antigravity.busy = false;
            self.antigravity.error.clear();
            self.antigravity.account = Value::Null;
            scoria::antigravity::disconnect();
            cx.notify();
            return;
        }
        if matches!(command, AntigravityCommand::Cancel) {
            self.antigravity.cancel.store(true, Ordering::Release);
            self.antigravity.epoch = self.antigravity.epoch.wrapping_add(1);
            self.antigravity.busy = false;
            cx.notify();
            return;
        }
        if self.antigravity.busy {
            return;
        }
        if self.read_only && matches!(command, AntigravityCommand::Login(_)) {
            self.status = "This profile is read-only.".into();
            return;
        }
        // The API key is passed directly to the official CLI's authenticate call.
        // It is never written to the Scoria profile or credential store.
        let key = if matches!(command, AntigravityCommand::Login(_)) {
            self.input_text("api_key", cx)
        } else {
            String::new()
        };
        if matches!(command, AntigravityCommand::Login(_)) {
            self.inputs["api_key"]
                .update(cx, |input, cx| input.set_external_text(String::new(), cx));
        }
        if matches!(
            command,
            AntigravityCommand::Models | AntigravityCommand::Login(_)
        ) {
            self.save_provider(cx);
        }
        let Some(config) = self.providers.get("antigravity").cloned() else {
            return;
        };
        self.antigravity.cancel.store(true, Ordering::Release);
        self.antigravity.cancel = Arc::new(AtomicBool::new(false));
        let cancel = self.antigravity.cancel.clone();
        self.antigravity.epoch = self.antigravity.epoch.wrapping_add(1);
        let epoch = self.antigravity.epoch;
        self.antigravity.busy = true;
        self.antigravity.error.clear();
        let (tx, rx) = mpsc::channel();
        std::thread::spawn(move || {
            let result = (|| -> anyhow::Result<(Value, Option<Vec<Value>>, Value)> {
                let view = if let AntigravityCommand::Login(method) = command {
                    scoria::antigravity::login(&config, method, &key, &cancel)?
                } else {
                    scoria::antigravity::status(&config, &cancel)?
                };
                let models =
                    if matches!(command, AntigravityCommand::Models) && view["connected"] == true {
                        Some(scoria::antigravity::models(&config, &cancel)?)
                    } else {
                        None
                    };
                let account = if view["connected"] == true {
                    scoria::antigravity::account(&config, &cancel)?.unwrap_or_default()
                } else {
                    Value::Null
                };
                Ok((view, models, account))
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
                        if this.antigravity.epoch != epoch {
                            done = true;
                            return;
                        }
                        match rx.try_recv() {
                            Ok(result) => {
                                done = true;
                                this.antigravity.busy = false;
                                match result {
                                    Ok((view, models, account)) => {
                                        this.antigravity.commands = view["commands"]
                                            .as_array()
                                            .cloned()
                                            .unwrap_or_default();
                                        this.antigravity.view = view;
                                        this.antigravity.account = account;
                                        if let Some(models) = models {
                                            this.models
                                                .retain(|model| model["provider"] != "antigravity");
                                            this.status = format!(
                                                "{} Antigravity models found",
                                                models.len()
                                            );
                                            this.models.extend(models);
                                            this.publish_models();
                                            this.sync_picker_sections(cx);
                                        }
                                    }
                                    Err(error) => this.antigravity.error = error,
                                }
                                cx.notify();
                            }
                            Err(mpsc::TryRecvError::Disconnected) => {
                                this.antigravity.busy = false;
                                this.antigravity.error =
                                    "Antigravity account worker stopped.".into();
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
    pub(super) fn antigravity_settings(&self, cx: &Context<Self>) -> Vec<AnyElement> {
        let mut out=vec![self.hint("Antigravity uses your installed official agy CLI. Its sign-in and harness tools stay in the CLI.")];
        if self.antigravity.view["connected"] == true {
            out.push(self.label("Connected to Antigravity CLI"));
            out.push(self.button(
                "agy-disconnect",
                "Disconnect",
                Command::Antigravity(AntigravityCommand::Disconnect),
                cx,
            ));
        } else if self.antigravity.view["installed"] == false {
            out.push(self.hint(
                "Antigravity CLI was not found. Install agy or choose its executable below.",
            ));
        } else if self.antigravity.view["code"] == "antigravity_not_logged_in" {
            out.push(self.hint("Sign in below or run agy in a terminal."));
        }
        if let Some(name) = self.antigravity.view["tier"]["name"].as_str() {
            out.push(self.label(name.to_owned()));
        }
        if let Some(path) = self.antigravity.view["cliPath"]
            .as_str()
            .filter(|path| !path.is_empty())
        {
            out.push(self.hint(path.to_owned()));
        }
        for (id, label, command) in [
            ("agy-status", "Refresh account", AntigravityCommand::Status),
            ("agy-models", "Refresh models", AntigravityCommand::Models),
            (
                "agy-key-login",
                "Sign in with API key",
                AntigravityCommand::Login("gemini-api-key"),
            ),
            (
                "agy-personal-login",
                "Sign in with personal Google account",
                AntigravityCommand::Login("oauth-personal"),
            ),
            (
                "agy-business-login",
                "Sign in with business Google account",
                AntigravityCommand::Login("oauth-business"),
            ),
            (
                "agy-platform-login",
                "Sign in with Agent Platform",
                AntigravityCommand::Login("agent-platform"),
            ),
        ] {
            out.push(self.button(id, label, Command::Antigravity(command), cx));
        }
        if let Some(limits) = self.antigravity.account["limits"].as_array() {
            for limit in limits {
                out.push(self.hint(format!(
                    "{} · {} · {}% remaining",
                    limit["name"].as_str().unwrap_or(""),
                    limit["window"].as_str().unwrap_or(""),
                    limit["remaining"]
                )));
            }
        }
        if self.antigravity.busy {
            out.push(self.hint("Waiting for the official Antigravity CLI…"));
            out.push(self.button(
                "agy-cancel",
                "Cancel check",
                Command::Antigravity(AntigravityCommand::Cancel),
                cx,
            ));
        }
        if !self.antigravity.error.is_empty() {
            out.push(self.hint(self.antigravity.error.clone()));
        }
        out
    }
}
