use super::*;
use scoria::chatgpt::ChatGptAuth;
use sha2::{Digest, Sha256};

#[derive(Clone, Copy)]
pub enum AuthCommand {
    Status,
    Login,
    Cancel,
    Logout,
    Models,
    Limits,
}
pub(super) struct AuthUi {
    pub service: Option<Arc<ChatGptAuth>>,
    view: Value,
    limits: Option<Value>,
    busy: bool,
    error: String,
    epoch: u64,
    cancel: Arc<AtomicBool>,
}
enum AuthEvent {
    Open(String),
    Finished(std::result::Result<AuthResult, String>),
}
enum AuthResult {
    View(Value),
    LoggedIn(Value),
    Models(Vec<Value>),
    Limits(Value),
}
impl AuthUi {
    pub(super) fn connected(&self) -> bool {
        self.view["connected"] == true
    }
    pub fn new(profile: &std::path::Path) -> Self {
        let absolute = if profile.is_absolute() {
            profile.to_path_buf()
        } else {
            std::env::current_dir().unwrap_or_default().join(profile)
        };
        let mut normalized = PathBuf::new();
        for part in absolute.components() {
            match part {
                std::path::Component::CurDir => {}
                std::path::Component::ParentDir => {
                    normalized.pop();
                }
                other => normalized.push(other.as_os_str()),
            }
        }
        let namespace = format!(
            "gpui-{:x}",
            Sha256::digest(normalized.to_string_lossy().as_bytes())
        );
        let (service, error) = match ChatGptAuth::native(&namespace) {
            Ok(auth) => (Some(Arc::new(auth)), String::new()),
            Err(error) => (None, error.to_string()),
        };
        Self {
            service,
            view: json!({"connected":false}),
            limits: None,
            busy: false,
            error,
            epoch: 0,
            cancel: Arc::new(AtomicBool::new(false)),
        }
    }
}
impl Scoria {
    pub(super) fn publish_models(&mut self) {
        if let Ok(mut shared) = self.shared_models.lock() {
            *shared = self.models.clone();
        }
        if !self.read_only
            && let Err(error) = self.store.write("native-models", &json!(self.models))
        {
            self.status = format!("Model cache could not be saved: {error}");
        }
        self.normalize_model_options();
    }
    pub(super) fn auth_command(&mut self, command: AuthCommand, cx: &mut Context<Self>) {
        if self.auth.busy && !matches!(command, AuthCommand::Cancel | AuthCommand::Logout) {
            return;
        }
        let Some(service) = self.auth.service.clone() else {
            return;
        };
        self.auth.cancel.store(true, Ordering::Release);
        self.auth.cancel = Arc::new(AtomicBool::new(false));
        let cancel = self.auth.cancel.clone();
        self.auth.epoch = self.auth.epoch.wrapping_add(1);
        let epoch = self.auth.epoch;
        self.auth.busy = true;
        self.auth.error.clear();
        if matches!(command, AuthCommand::Login) {
            self.auth.view["signingIn"] = json!(true);
        }
        let (tx, rx) = mpsc::channel();
        std::thread::spawn(move || {
            let result = (|| -> anyhow::Result<AuthResult> {
                match command {
                    AuthCommand::Status => service.view().map(AuthResult::View),
                    AuthCommand::Login => {
                        let request = service.begin_login()?;
                        if !cancel.load(Ordering::Acquire) {
                            let _ = tx.send(AuthEvent::Open(request.authorization_url));
                        }
                        service.wait_login(&cancel).map(AuthResult::LoggedIn)
                    }
                    AuthCommand::Cancel => {
                        service.cancel()?;
                        service.view().map(AuthResult::View)
                    }
                    AuthCommand::Logout => service.logout().map(AuthResult::View),
                    AuthCommand::Models => {
                        let account = service.credentials(&cancel)?;
                        let config = ProviderConfig {
                            id: "chatgpt".into(),
                            name: "ChatGPT".into(),
                            ..Default::default()
                        };
                        scoria::responses::models(
                            &config,
                            &[],
                            &scoria::responses::ModelCatalogOptions {
                                account: Some(account.responses_credentials()),
                                ..Default::default()
                            },
                            &cancel,
                        )
                        .map(AuthResult::Models)
                    }
                    AuthCommand::Limits => service.limits(&cancel).map(AuthResult::Limits),
                }
            })()
            .map_err(|error| error.to_string());
            let _ = tx.send(AuthEvent::Finished(result));
        });
        cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor()
                    .timer(Duration::from_millis(30))
                    .await;
                let mut done = false;
                if this
                    .update(cx, |this, cx| {
                        if this.auth.epoch != epoch {
                            done = true;
                            return;
                        }
                        loop {
                            match rx.try_recv() {
                                Ok(AuthEvent::Open(url)) => cx.open_url(&url),
                                Ok(AuthEvent::Finished(result)) => {
                                    done = true;
                                    this.auth.busy = false;
                                    match result {
                                        Ok(AuthResult::View(view)) => {
                                            this.auth.view = view;
                                            if this.auth.view["connected"] != true {
                                                this.auth.limits = None;
                                            }
                                        }
                                        Ok(AuthResult::LoggedIn(view)) => {
                                            this.auth.view = view;
                                            this.auth.view["signingIn"] = json!(false);
                                            cx.activate(true);
                                            this.auth_command(AuthCommand::Models, cx);
                                        }
                                        Ok(AuthResult::Models(models)) => {
                                            this.models
                                                .retain(|model| model["provider"] != "chatgpt");
                                            this.models.extend(models);
                                            this.publish_models();
                                            this.sync_picker_sections(cx);
                                            this.status = "ChatGPT models refreshed.".into();
                                        }
                                        Ok(AuthResult::Limits(limits)) => {
                                            this.auth.limits = Some(limits)
                                        }
                                        Err(error) => {
                                            this.auth.error = error;
                                            this.auth.view["signingIn"] = json!(false);
                                        }
                                    }
                                    break;
                                }
                                Err(mpsc::TryRecvError::Empty) => break,
                                Err(mpsc::TryRecvError::Disconnected) => {
                                    done = true;
                                    this.auth.busy = false;
                                    this.auth.view["signingIn"] = json!(false);
                                    this.auth.error =
                                        "The sign-in worker stopped before completing.".into();
                                    break;
                                }
                            }
                        }
                        cx.notify();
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
    pub(super) fn chatgpt_settings(&self, cx: &Context<Self>) -> Vec<AnyElement> {
        let connected = self.auth.view["connected"] == true;
        let signing = self.auth.view["signingIn"] == true;
        let mut out = vec![self.block(vec![
            self.label(self.t("settings.chatgpt.label")),
            self.hint(self.t("settings.chatgpt.hint")),
        ])];
        if connected {
            out.push(self.hint(format!(
                "{} · {}",
                self.auth.view["email"].as_str().unwrap_or("Connected"),
                self.auth.view["plan"].as_str().unwrap_or_default()
            )));
            out.push(
                div()
                    .flex()
                    .flex_wrap()
                    .child(self.button(
                        "chatgpt-models",
                        "Refresh models",
                        Command::Auth(AuthCommand::Models),
                        cx,
                    ))
                    .child(self.button(
                        "chatgpt-limits",
                        "Usage limits",
                        Command::Auth(AuthCommand::Limits),
                        cx,
                    ))
                    .child(self.button(
                        "chatgpt-logout",
                        self.t("settings.chatgpt.logout"),
                        Command::Auth(AuthCommand::Logout),
                        cx,
                    ))
                    .into_any_element(),
            );
        } else if signing {
            out.push(self.hint(self.t("settings.chatgpt.waiting")));
            out.push(self.button(
                "chatgpt-cancel",
                self.t("settings.chatgpt.cancel"),
                Command::Auth(AuthCommand::Cancel),
                cx,
            ));
        } else {
            out.push(self.button_colored(
                "chatgpt-login",
                self.t("settings.chatgpt.login"),
                Command::Auth(AuthCommand::Login),
                self.palette().text,
                cx,
            ));
        }
        if self.auth.busy && !signing {
            out.push(self.hint("Checking account…"));
        }
        if !self.auth.error.is_empty() {
            out.push(self.hint(self.auth.error.clone()));
        }
        if let Some(limits) = &self.auth.limits {
            if let Some(windows) = limits["windows"].as_array() {
                for window in windows {
                    let hours = window["seconds"].as_f64().unwrap_or_default() / 3600.;
                    let used = window["used"].as_f64().unwrap_or_default();
                    out.push(self.hint(format!("{hours:.0}-hour window: {used:.0}% used")));
                }
            }
            if let Some(balance) = limits["credits"]["balance"].as_str() {
                out.push(self.hint(format!("Credits: {balance}")));
            }
        }
        if self
            .models
            .iter()
            .any(|model| model["provider"] == "chatgpt")
        {
            out.push(self.button(
                "chatgpt-choose-model",
                "Choose a ChatGPT model",
                Command::Provider("chatgpt".into()),
                cx,
            ));
        }
        out
    }

    pub(super) fn openai_settings(&self, cx: &Context<Self>) -> Vec<AnyElement> {
        let p = self.palette();
        let connected = self.auth.view["connected"] == true
            || self
                .providers
                .get("openai")
                .is_some_and(|c| !c.api_key.trim().is_empty());
        let signing = self.auth.view["signingIn"] == true;
        let status_word = if connected {
            "Connected"
        } else {
            "Not connected"
        };
        let mut out = vec![
            div()
                .flex()
                .mb(design(8.))
                .child(
                    div()
                        .id("all-providers")
                        .focusable()
                        .tab_stop(true)
                        .role(Role::Button)
                        .aria_label(self.t("settings.back"))
                        .cursor_pointer()
                        .flex()
                        .items_center()
                        .gap(design(6.))
                        .text_size(design(13.))
                        .text_color(rgb(p.muted))
                        .on_click(cx.listener(|this, _, window, cx| {
                            this.command(Command::Page("providers".into()), window, cx)
                        }))
                        .child(
                            svg()
                                .path("provider-back.svg")
                                .size(design(12.))
                                .text_color(rgb(p.muted)),
                        )
                        .child(self.t("settings.back")),
                )
                .into_any_element(),
            div()
                .flex()
                .items_center()
                .gap(design(18.))
                .my(design(18.))
                .child(
                    svg()
                        .path("brand-openai.svg")
                        .size(design(46.))
                        .text_color(rgb(p.text)),
                )
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .gap(design(4.))
                        .child(
                            div()
                                .text_size(design(27.))
                                .font_weight(FontWeight::LIGHT)
                                .child("OpenAI"),
                        )
                        .child(
                            div()
                                .flex()
                                .gap(design(4.))
                                .text_size(design(13.))
                                .text_color(rgb(p.muted))
                                .child("ChatGPT or an API key ·")
                                .child(
                                    div()
                                        .when(connected, |s| s.text_color(rgb(0x69b991)))
                                        .child(status_word),
                                ),
                        ),
                )
                .into_any_element(),
        ];
        let auth_right = if self.auth.view["connected"] == true {
            div()
                .flex()
                .flex_wrap()
                .gap(design(6.))
                .child(self.button(
                    "chatgpt-models",
                    "Refresh models",
                    Command::Auth(AuthCommand::Models),
                    cx,
                ))
                .child(self.button(
                    "chatgpt-logout",
                    self.t("settings.chatgpt.logout"),
                    Command::Auth(AuthCommand::Logout),
                    cx,
                ))
                .into_any_element()
        } else if signing {
            self.button(
                "chatgpt-cancel",
                self.t("settings.chatgpt.cancel"),
                Command::Auth(AuthCommand::Cancel),
                cx,
            )
        } else {
            div()
                .id("chatgpt-login")
                .role(Role::Button)
                .focusable()
                .tab_stop(true)
                .h(design(34.))
                .px(design(16.))
                .rounded_full()
                .bg(rgb(p.accent))
                .text_color(rgb(p.on_accent))
                .text_size(design(13.))
                .font_weight(FontWeight::SEMIBOLD)
                .flex()
                .items_center()
                .cursor_pointer()
                .child(self.t("settings.chatgpt.login"))
                .on_click(cx.listener(|this, _, window, cx| {
                    this.command(Command::Auth(AuthCommand::Login), window, cx)
                }))
                .into_any_element()
        };
        out.push(
            div()
                .flex()
                .items_start()
                .justify_between()
                .gap(design(20.))
                .py(design(16.))
                .border_t(design(1.))
                .border_color(rgb(p.border))
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .flex()
                        .flex_col()
                        .gap(design(4.))
                        .child(self.label(self.t("settings.chatgpt.label")))
                        .child(self.hint(self.t("settings.chatgpt.hint"))),
                )
                .child(auth_right)
                .into_any_element(),
        );
        out.push(
            div()
                .flex()
                .items_start()
                .justify_between()
                .gap(design(20.))
                .py(design(16.))
                .border_t(design(1.))
                .border_color(rgb(p.border))
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .flex()
                        .flex_col()
                        .gap(design(4.))
                        .child(self.label("OpenAI API key"))
                        .child(self.hint(
                            "Pay as you go, billed by OpenAI. Get a key at platform.openai.com.",
                        )),
                )
                .child(
                    div()
                        .w(design(210.))
                        .flex()
                        .flex_col()
                        .gap(design(6.))
                        .child(self.field("api_key", 40.)),
                )
                .into_any_element(),
        );
        out.push(
            div()
                .flex()
                .items_start()
                .justify_between()
                .gap(design(20.))
                .py(design(16.))
                .border_t(design(1.))
                .border_color(rgb(p.border))
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .flex()
                        .flex_col()
                        .gap(design(4.))
                        .child(self.label("Model ID"))
                        .child(self.hint("Only if a model your key can use is missing from the list. Several IDs go with commas.")),
                )
                .child(div().w(design(210.)).child(self.field("provider_model", 40.)))
                .into_any_element(),
        );
        out
    }
}
impl Drop for AuthUi {
    fn drop(&mut self) {
        self.cancel.store(true, Ordering::Release);
    }
}
