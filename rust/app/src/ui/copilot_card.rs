use super::*;
use scoria::copilot_card as policy;

#[derive(Clone, Copy)]
pub enum CopilotCommand {
    Status,
    Models,
    Connect,
    Disconnect,
}
struct Account {
    enabled: bool,
    view: Value,
    waiting: bool,
    checking: bool,
    accepted: bool,
    checked: bool,
    status: Value,
    unsaved: bool,
    epoch: u64,
    revision: u64,
    credential_revision: u64,
    bootstrapped: bool,
    cancel: Arc<AtomicBool>,
}
impl Default for Account {
    fn default() -> Self {
        Self {
            enabled: false,
            view: json!({"connected":false,"login":""}),
            waiting: false,
            checking: false,
            accepted: false,
            checked: false,
            status: json!(""),
            unsaved: false,
            epoch: 0,
            revision: 0,
            credential_revision: 0,
            bootstrapped: false,
            cancel: Arc::new(AtomicBool::new(false)),
        }
    }
}
pub(super) struct CopilotUi {
    shared: Arc<Mutex<Account>>,
    local_cancel: Arc<AtomicBool>,
    revealed: bool,
    eye: Option<FocusHandle>,
    seen: u64,
}
impl Default for CopilotUi {
    fn default() -> Self {
        Self {
            shared: Arc::new(Mutex::new(Account::default())),
            local_cancel: Arc::new(AtomicBool::new(false)),
            revealed: false,
            eye: None,
            seen: 0,
        }
    }
}
impl CopilotUi {
    pub(super) fn connected(&self) -> bool {
        self.shared
            .lock()
            .is_ok_and(|state| state.view["connected"] == true)
    }
    pub(super) fn peer(&self) -> Self {
        let mut peer = Self::default();
        peer.shared = self.shared.clone();
        peer
    }
}
impl Drop for CopilotUi {
    fn drop(&mut self) {
        self.local_cancel.store(true, Ordering::Release);
        if let Ok(mut state) = self.shared.lock()
            && Arc::ptr_eq(&state.cancel, &self.local_cancel)
        {
            state.waiting = false;
            state.checking = false;
            state.epoch = state.epoch.wrapping_add(1);
            state.revision = state.revision.wrapping_add(1);
        }
    }
}
enum Event {
    Account(Value),
    Models(Result<Vec<Value>, Value>),
    Error(String),
}
fn copilot_models_error(error: anyhow::Error) -> Value {
    let problem = scoria::provider_catalog::CatalogueError::from_error(&error);
    policy::model_problem(problem.status, &problem.code, &problem.message)
}
impl Scoria {
    fn copilot_text(&self, value: &Value) -> String {
        if let Some(key) = value["key"].as_str() {
            let mut text = self.t(key);
            for name in ["count", "provider", "status"] {
                if let Some(value) = value.get(name) {
                    text = text.replace(&format!("{{{name}}}"), &policy::text(value));
                }
            }
            text
        } else {
            value
                .as_str()
                .map(str::to_owned)
                .unwrap_or_else(|| policy::text(value))
        }
    }
    fn copilot_config(&self) -> Option<providers::ProviderConfig> {
        self.shared_providers
            .lock()
            .ok()
            .and_then(|configs| configs.get("copilot").cloned())
    }
    pub(super) fn conceal_copilot(&mut self, cx: &mut Context<Self>) {
        self.copilot.revealed = false;
        if let Some(input) = self.inputs.get("api_key") {
            input.update(cx, |input, cx| input.set_masked(true, cx));
        }
    }
    pub(super) fn start_copilot_updates(&mut self, cx: &mut Context<Self>) {
        self.copilot.eye = Some(cx.focus_handle());
        let legacy = self
            .prefs
            .extra
            .get("copilot.enabled")
            .is_some_and(|value| value == "1" || value == true);
        match policy::load_enabled(&self.store, legacy) {
            Ok(enabled) => {
                if let Ok(mut state) = self.copilot.shared.lock() {
                    state.enabled = enabled;
                    state.view["connected"] = json!(enabled);
                }
            }
            Err(error) => {
                self.read_only = true;
                self.status = error.to_string();
            }
        }
        cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor()
                    .timer(Duration::from_millis(250))
                    .await;
                if this
                    .update(cx, |this, cx| {
                        let mut bootstrap = None;
                        let ready = this.model_credentials_ready();
                        let config = this.copilot_config();
                        if let Ok(mut state) = this.copilot.shared.lock() {
                            if ready && !state.bootstrapped {
                                state.bootstrapped = true;
                                let key = config
                                    .as_ref()
                                    .is_some_and(|config| !config.api_key.is_empty());
                                state.accepted = key;
                                if key {
                                    bootstrap = Some(CopilotCommand::Models)
                                } else if state.enabled {
                                    bootstrap = Some(CopilotCommand::Status)
                                }
                            }
                            if this.copilot.seen != state.revision {
                                this.copilot.seen = state.revision;
                                if let Ok(models) = this.shared_models.lock() {
                                    this.models = models.clone();
                                }
                                cx.notify();
                            }
                        }
                        if let Some(command) = bootstrap {
                            this.copilot_command(command, cx);
                        }
                    })
                    .is_err()
                {
                    break;
                }
            }
        })
        .detach();
    }
    pub(super) fn open_copilot(&mut self, cx: &mut Context<Self>) {
        self.conceal_copilot(cx);
        if self.copilot.eye.is_none() {
            self.copilot.eye = Some(cx.focus_handle());
        }
        if let Some(config) = self.copilot_config() {
            self.inputs["api_key"].update(cx, |input, cx| {
                input.set_external_text(config.api_key, cx);
                input.set_placeholder(policy::PLACEHOLDER.into(), cx);
            });
        }
        self.sync_copilot(cx);
    }
    pub(super) fn sync_copilot(&mut self, cx: &mut Context<Self>) {
        if !self.model_credentials_ready() {
            return;
        }
        let Some(config) = self.copilot_config() else {
            return;
        };
        let (waiting, enabled, checked) = self
            .copilot
            .shared
            .lock()
            .map(|state| (state.waiting, state.enabled, state.checked))
            .unwrap_or((true, false, true));
        if waiting {
            return;
        }
        if !config.api_key.is_empty() {
            if !checked {
                self.start_copilot_probe(false, true, false, cx);
            }
        } else if enabled {
            self.start_copilot_probe(false, false, false, cx);
        }
    }
    pub(super) fn copilot_command(&mut self, command: CopilotCommand, cx: &mut Context<Self>) {
        if self.read_only {
            return;
        }
        match command {
            CopilotCommand::Connect => self.start_copilot_probe(true, false, false, cx),
            CopilotCommand::Status => {
                let enabled = self.copilot.shared.lock().is_ok_and(|state| state.enabled);
                if enabled {
                    self.start_copilot_probe(false, false, true, cx);
                }
            }
            CopilotCommand::Models => {
                let key = self
                    .copilot_config()
                    .is_some_and(|config| !config.api_key.is_empty());
                if key {
                    self.start_copilot_probe(false, true, false, cx)
                } else if self.copilot.connected() {
                    self.start_copilot_probe(false, false, true, cx)
                }
            }
            CopilotCommand::Disconnect => {
                let stopped = scoria::copilot::prepare_disconnect();
                if let Ok(mut state) = self.copilot.shared.lock() {
                    state.cancel.store(true, Ordering::Release);
                    state.epoch = state.epoch.wrapping_add(1);
                    state.enabled = false;
                    state.view = json!({"connected":false,"login":""});
                    state.waiting = false;
                    state.checking = false;
                    state.status = json!("");
                    state.revision = state.revision.wrapping_add(1);
                }
                if let Err(error) = policy::save_enabled(&self.store, false)
                    && let Ok(mut state) = self.copilot.shared.lock()
                {
                    state.status = json!(error.to_string());
                }
                self.invalidate_usage();
                cx.background_executor()
                    .spawn(async move { stopped.finish() })
                    .detach();
                self.sync_picker_sections(cx);
                cx.notify();
            }
        }
    }
    fn start_copilot_probe(
        &mut self,
        connect: bool,
        token_only: bool,
        refresh: bool,
        cx: &mut Context<Self>,
    ) {
        let Some(config) = self.copilot_config() else {
            return;
        };
        if self.read_only {
            return;
        }
        let (epoch, cancel) = {
            let Ok(mut state) = self.copilot.shared.lock() else {
                return;
            };
            if state.waiting || (!connect && state.checking) {
                return;
            }
            state.cancel.store(true, Ordering::Release);
            state.cancel = Arc::new(AtomicBool::new(false));
            state.epoch = state.epoch.wrapping_add(1);
            state.waiting = !token_only;
            state.checking = token_only;
            state.status = if token_only {
                json!({"key":"settings.key.checking"})
            } else {
                json!("")
            };
            state.bootstrapped = true;
            state.revision = state.revision.wrapping_add(1);
            (state.epoch, state.cancel.clone())
        };
        self.copilot.local_cancel = cancel.clone();
        let owner = self.copilot.shared.clone();
        let requested = config.clone();
        let generations = self.model_picker.catalogues.clone();
        let generation = Self::begin_catalogue(&generations, "copilot");
        let empty = !self
            .models
            .iter()
            .any(|model| model["provider"] == "copilot" && model["nativeLegacyManual"] != true);
        let (tx, rx) = mpsc::channel();
        let worker_cancel = cancel.clone();
        std::thread::spawn(move || {
            if token_only {
                let result =
                    scoria::copilot::models(&config, &worker_cancel).map_err(copilot_models_error);
                let _ = tx.send(Event::Models(result));
                return;
            }
            match scoria::copilot::status(&config, &worker_cancel) {
                Ok(info) => {
                    let connected = info["connected"] == true;
                    let _ = tx.send(Event::Account(info));
                    if connected
                        && (connect || refresh || empty)
                        && !worker_cancel.load(Ordering::Acquire)
                    {
                        let _ = tx.send(Event::Models(
                            scoria::copilot::models(&config, &worker_cancel)
                                .map_err(copilot_models_error),
                        ));
                    }
                }
                Err(error) => {
                    let _ = tx.send(Event::Error(error.to_string()));
                }
            }
        });
        cx.spawn(async move|this,cx|{let mut received=false;loop{cx.background_executor().timer(Duration::from_millis(25)).await;let mut done=false;
            if this.update(cx,|this,cx|{
                if !Arc::ptr_eq(&this.copilot.shared,&owner)||cancel.load(Ordering::Acquire){done=true;return}
                if this.copilot.shared.lock().map_or(true,|state|state.epoch!=epoch){done=true;return}
                if this.copilot_config().as_ref()!=Some(&requested){done=true;if let Ok(mut state)=this.copilot.shared.lock(){state.waiting=false;state.checking=false;}return}
                loop{match rx.try_recv(){
                    Ok(Event::Account(info))=>{received=true;
                        let mut save=false;if let Ok(mut state)=this.copilot.shared.lock(){let applied=policy::apply(&info,state.view["connected"]==true,state.enabled,connect,empty);state.view=json!({"connected":applied["connected"],"login":applied["login"]});state.waiting=false;if !applied["status"].is_null(){state.status=applied["status"].clone();}
if connect&&state.view["connected"]==true{state.enabled=true;save=true;}state.revision=state.revision.wrapping_add(1);}
                        if save{if let Err(error)=policy::save_enabled(&this.store,true)&&let Ok(mut state)=this.copilot.shared.lock(){state.status=json!(error.to_string());}this.invalidate_usage();}this.sync_picker_sections(cx);
                    },
                    Ok(Event::Models(result))=>{received=true;
                        if !Self::catalogue_current(&generations,"copilot",generation){if let Ok(mut state)=this.copilot.shared.lock(){state.checking=false;}continue}
                        match result{Ok(models)=>{this.replace_model_catalogue("copilot",models);if let Ok(mut state)=this.copilot.shared.lock(){state.accepted=true;state.checked=true;state.checking=false;state.status=if state.unsaved{json!({"key":"settings.key.unsaved"})}else{json!("")};state.revision=state.revision.wrapping_add(1);}},Err(error)=>{if let Ok(mut state)=this.copilot.shared.lock(){state.accepted=false;state.checking=false;state.status=json!(error);state.revision=state.revision.wrapping_add(1);}}}this.sync_picker_sections(cx);
                    },
                    Ok(Event::Error(error))=>{received=true;if let Ok(mut state)=this.copilot.shared.lock(){state.view=json!({"connected":false,"login":""});state.waiting=false;state.checking=false;state.status=json!(error);state.revision=state.revision.wrapping_add(1);}this.sync_picker_sections(cx);},
                    Err(mpsc::TryRecvError::Empty)=>break,Err(mpsc::TryRecvError::Disconnected)=>{done=true;if let Ok(mut state)=this.copilot.shared.lock(){state.waiting=false;state.checking=false;if !received{state.status=json!("Copilot account worker stopped before returning a result.");state.revision=state.revision.wrapping_add(1);}}break}
                }}cx.notify();
            }).is_err()||done{break}
        }}).detach();
        cx.notify();
    }
    pub(super) fn copilot_key_changed(&mut self, name: &str, cx: &mut Context<Self>) -> bool {
        if self.provider_page.as_deref() != Some("copilot") || name != "api_key" {
            return false;
        }
        if self.read_only {
            return true;
        }
        let key = self.input_text("api_key", cx).trim().to_owned();
        let Some(mut config) = self.copilot_config() else {
            return true;
        };
        if config.api_key == key {
            return true;
        }
        config.api_key = key.clone();
        config.kind = if key.is_empty() {
            "copilot"
        } else {
            "copilot-token"
        }
        .into();
        let saved = serde_json::to_value(&config).unwrap();
        let result = self.store.update("providers/copilot", |before| {
            let mut value = before.unwrap_or_else(|| json!({}));
            let map = value.as_object_mut().ok_or_else(|| {
                anyhow::anyhow!("Provider settings are not an object; the file was preserved.")
            })?;
            map.extend(saved.as_object().unwrap().clone());
            map.remove("api_key");
            Ok(value)
        });
        if let Err(error) = result {
            if let Ok(mut state) = self.copilot.shared.lock() {
                state.status = json!(error.to_string());
            }
            return true;
        }
        self.providers.insert("copilot".into(), config.clone());
        if let Ok(mut configs) = self.shared_providers.lock() {
            configs.insert("copilot".into(), config);
        }
        self.mark_model_credential_changed("copilot");
        self.invalidate_usage();
        let gate = opencode_panel::save_gate(&self.profile, "copilot");
        let revision = gate.revision.fetch_add(1, Ordering::AcqRel).wrapping_add(1);
        let epoch = {
            let mut state = self
                .copilot
                .shared
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            state.cancel.store(true, Ordering::Release);
            state.epoch = state.epoch.wrapping_add(1);
            state.bootstrapped = true;
            state.waiting = false;
            state.checking = false;
            state.accepted = false;
            state.checked = false;
            state.unsaved = false;
            state.status = if key.is_empty() {
                json!("")
            } else {
                json!({"key":"settings.key.checking"})
            };
            state.credential_revision = revision;
            state.revision = state.revision.wrapping_add(1);
            state.epoch
        };
        let writing = gate.clone();
        let secret = key.clone();
        let owner = self.copilot.shared.clone();
        cx.spawn(async move |this, cx| {
            let result = cx
                .background_executor()
                .spawn(async move {
                    let _guard = writing
                        .write
                        .lock()
                        .map_err(|_| "Credential writer lock poisoned".to_owned())?;
                    if writing.revision.load(Ordering::Acquire) != revision {
                        return Ok(());
                    }
                    providers::credential_set("copilot", &secret).map_err(|error| error.to_string())
                })
                .await;
            // Persist the shared result even if the editing Quick/main pane closed;
            // surviving peers observe the revision through their existing ticker.
            if gate.revision.load(Ordering::Acquire) == revision
                && let Ok(mut state) = owner.lock()
                && state.credential_revision == revision
            {
                state.unsaved = result.is_err();
                if state.unsaved {
                    state.status = json!({"key":"settings.key.unsaved"});
                }
                state.revision = state.revision.wrapping_add(1);
            }
            let _ = this.update(cx, |this, cx| {
                if Arc::ptr_eq(&this.copilot.shared, &owner) {
                    cx.notify();
                }
            });
        })
        .detach();
        if key.is_empty() {
            let enabled = self.copilot.shared.lock().is_ok_and(|state| state.enabled);
            if enabled {
                self.sync_copilot(cx)
            } else {
                let stopped = scoria::copilot::prepare_disconnect();
                cx.background_executor()
                    .spawn(async move { stopped.finish() })
                    .detach();
            }
        } else {
            let owner = self.copilot.shared.clone();
            cx.spawn(async move |this, cx| {
                cx.background_executor()
                    .timer(Duration::from_millis(400))
                    .await;
                let _ = this.update(cx, |this, cx| {
                    if Arc::ptr_eq(&this.copilot.shared, &owner)
                        && this
                            .copilot
                            .shared
                            .lock()
                            .is_ok_and(|state| state.epoch == epoch)
                    {
                        this.start_copilot_probe(false, true, false, cx);
                    }
                });
            })
            .detach();
        }
        cx.notify();
        true
    }
    pub(super) fn copilot_word(&self) -> (bool, String) {
        let Ok(state) = self.copilot.shared.lock() else {
            return (false, self.t("settings.off"));
        };
        let key = self
            .copilot_config()
            .is_some_and(|config| !config.api_key.is_empty());
        let models = self
            .models
            .iter()
            .filter(|model| model["provider"] == "copilot")
            .cloned()
            .collect::<Vec<_>>();
        let view = policy::presentation(&state.view, key, state.accepted, &models);
        (view["working"] == true, self.copilot_text(&view["word"]))
    }
    fn copilot_button(
        &self,
        id: &str,
        text: String,
        command: CopilotCommand,
        primary: bool,
        cx: &Context<Self>,
    ) -> AnyElement {
        let p = self.palette();
        div()
            .id(SharedString::from(id.to_owned()))
            .focusable()
            .tab_stop(true)
            .role(Role::Button)
            .aria_label(text.clone())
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
            .on_click(cx.listener(move |this, _, window, cx| {
                window.focus(&this.focus, cx);
                this.command(Command::Copilot(command), window, cx)
            }))
            .child(text)
            .into_any_element()
    }
    fn copilot_row(&self, label: String, hint: AnyElement, control: AnyElement) -> AnyElement {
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
            .child(div().w(design(260.)).flex_shrink_0().child(control))
            .into_any_element()
    }
    fn copilot_hint(&self, key: &str, url: &str) -> AnyElement {
        let text = format!("{} github.com.", self.t(key));
        let start = text.len() - 11;
        let range = start..start + 10;
        let target = url.to_owned();
        let p = self.palette();
        let styled = StyledText::new(text).with_highlights(vec![(
            range.clone(),
            HighlightStyle {
                underline: Some(UnderlineStyle {
                    thickness: px(self.size_state.zoom),
                    color: Some(rgb(p.muted).into()),
                    wavy: false,
                }),
                ..Default::default()
            },
        )]);
        div()
            .id(SharedString::from(key.to_owned()))
            .focusable()
            .tab_stop(true)
            .role(Role::Link)
            .aria_label(url.to_owned())
            .text_size(design(13.))
            .line_height(design(18.))
            .text_color(rgb(p.muted))
            .on_click(move |event, _, cx| {
                if matches!(event, ClickEvent::Keyboard(_)) {
                    cx.open_url(&target);
                }
            })
            .child(
                InteractiveText::new(SharedString::from(format!("{key}-link")), styled).on_click(
                    vec![range],
                    {
                        let url = url.to_owned();
                        move |_, _, cx| cx.open_url(&url)
                    },
                ),
            )
            .into_any_element()
    }
    pub(super) fn copilot_settings(&self, cx: &Context<Self>) -> Vec<AnyElement> {
        let p = self.palette();
        let state = self
            .copilot
            .shared
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let mut account = state.view.clone();
        account["waiting"] = json!(state.waiting);
        let key = self
            .copilot_config()
            .is_some_and(|config| !config.api_key.is_empty());
        let models = self
            .models
            .iter()
            .filter(|model| model["provider"] == "copilot")
            .cloned()
            .collect::<Vec<_>>();
        let display = policy::presentation(&account, key, state.accepted, &models);
        let word = self.copilot_text(&display["word"]);
        let mut rows = vec![
            self.hint(self.t("settings.lead")),
            div()
                .mt(design(12.))
                .mb(design(8.))
                .child(
                    div()
                        .id("copilot-back")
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
                        .path("brand-copilot.svg")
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
                                .child("GitHub Copilot"),
                        )
                        .child(
                            div()
                                .flex()
                                .gap(design(4.))
                                .text_size(design(13.))
                                .text_color(rgb(p.muted))
                                .child(format!("{} ·", self.t("settings.sub.copilot")))
                                .child(
                                    div()
                                        .when(display["working"] == true, |style| {
                                            style.text_color(rgb(0x69b991))
                                        })
                                        .child(word),
                                ),
                        ),
                )
                .into_any_element(),
        ];
        let mut controls = div().flex().flex_col().gap(design(6.));
        let mut account_row = div()
            .flex()
            .items_center()
            .justify_end()
            .gap(design(8.))
            .min_h(design(36.));
        if display["state"] == "waiting" {
            account_row = account_row.child(scoria::waiting_text::waiting(
                "copilot-waiting",
                self.copilot_text(&display["who"]),
                scoria::waiting_text::colors(&self.prefs.theme, self.system_dark).foreground,
                cx.reduce_motion(),
            ));
        } else if display["state"] == "connected" {
            account_row = account_row
                .child(
                    div()
                        .max_w(design(160.))
                        .text_size(design(13.))
                        .child(self.copilot_text(&display["who"])),
                )
                .child(self.copilot_button(
                    "copilot-disconnect",
                    self.t("settings.copilot.disconnect"),
                    CopilotCommand::Disconnect,
                    false,
                    cx,
                ));
        } else {
            account_row = account_row.child(self.copilot_button(
                "copilot-connect",
                self.t("settings.copilot.connect"),
                CopilotCommand::Connect,
                true,
                cx,
            ));
        }
        controls = controls.child(account_row).child(
            div()
                .id("copilot-account-status")
                .role(Role::Status)
                .text_size(design(12.))
                .text_color(rgb(if state.status == json!("") || state.checking {
                    p.muted
                } else {
                    0xd93a5b
                }))
                .child(self.copilot_text(&state.status)),
        );
        rows.push(self.copilot_row(
            self.t("settings.copilot.label"),
            self.copilot_hint("settings.copilot.hint", policy::CLI_URL),
            controls.into_any_element(),
        ));
        let mut field = div()
            .id("copilot-token-field")
            .role(Role::Group)
            .aria_label(self.t("settings.copilot.key"))
            .h(design(36.))
            .w_full()
            .flex()
            .items_center()
            .pl(design(16.))
            .pr(design(5.))
            .rounded_full()
            .bg(rgb(p.raised))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .h(design(24.))
                    .child(self.inputs["api_key"].clone()),
            );
        if !self.inputs["api_key"].read(cx).text().is_empty()
            && let Some(eye) = self.copilot.eye.as_ref()
        {
            field = field.child(
                div()
                    .id("copilot-token-eye")
                    .track_focus(eye)
                    .tab_stop(true)
                    .role(Role::Button)
                    .aria_label(self.t(if self.copilot.revealed {
                        "settings.key.hide"
                    } else {
                        "settings.key.show"
                    }))
                    .aria_toggled(if self.copilot.revealed {
                        Toggled::True
                    } else {
                        Toggled::False
                    })
                    .size(design(28.))
                    .rounded_full()
                    .flex()
                    .items_center()
                    .justify_center()
                    .cursor_pointer()
                    .on_click(cx.listener(|this, _, window, cx| {
                        if let Some(eye) = this.copilot.eye.as_ref() {
                            window.focus(eye, cx);
                        }
                        this.copilot.revealed = !this.copilot.revealed;
                        let secret = !this.copilot.revealed;
                        this.inputs["api_key"].update(cx, |input, cx| input.set_masked(secret, cx));
                        cx.notify();
                    }))
                    .child(
                        svg()
                            .path(if self.copilot.revealed {
                                "key-eye-shown.svg"
                            } else {
                                "key-eye.svg"
                            })
                            .size(design(20.))
                            .text_color(rgb(p.muted)),
                    ),
            );
        }
        rows.push(self.copilot_row(
            self.t("settings.copilot.key"),
            self.copilot_hint("settings.copilot.keyHint", policy::TOKEN_URL),
            field.into_any_element(),
        ));
        rows
    }
}
