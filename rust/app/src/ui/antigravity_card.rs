use super::*;
use scoria::antigravity_card as policy;

#[derive(Clone, Copy)]
pub enum AntigravityCommand {
    Status,
    Connect,
    Models,
    Login(&'static str),
    Disconnect,
}
#[derive(Default)]
struct Account {
    enabled: bool,
    view: Value,
    busy: bool,
    waiting: bool,
    status: Value,
    epoch: u64,
    revision: u64,
    commands: Vec<Value>,
    cancel: Arc<AtomicBool>,
    bootstrapped: bool,
}
#[derive(Default)]
pub(super) struct AntigravityUi {
    shared: Arc<Mutex<Account>>,
    local_cancel: Arc<AtomicBool>,
    seen: u64,
    pub(super) commands: Vec<Value>,
}
impl AntigravityUi {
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
impl Drop for AntigravityUi {
    fn drop(&mut self) {
        self.local_cancel.store(true, Ordering::Release);
        if let Ok(mut state) = self.shared.lock()
            && Arc::ptr_eq(&state.cancel, &self.local_cancel)
        {
            state.epoch = state.epoch.wrapping_add(1);
            state.busy = false;
            state.waiting = false;
            state.revision = state.revision.wrapping_add(1);
        }
    }
}
enum CheckEvent {
    Account(Result<Value, String>),
    Models(Result<Vec<Value>, String>),
    Finished,
}
impl Scoria {
    fn agy_text(&self, value: &Value) -> String {
        if let Some(key) = value["key"].as_str() {
            format!("{}{}", self.t(key), value["suffix"].as_str().unwrap_or(""))
        } else {
            policy::text(value)
        }
    }
    fn agy_config(&self) -> Option<providers::ProviderConfig> {
        self.shared_providers
            .lock()
            .ok()
            .and_then(|configs| configs.get("antigravity").cloned())
    }
    pub(super) fn start_antigravity_updates(&mut self, cx: &mut Context<Self>) {
        let legacy = self
            .prefs
            .extra
            .get("antigravity.enabled")
            .is_some_and(|value| value == "1" || value == true);
        match policy::load_enabled(&self.store, legacy) {
            Ok(enabled) => {
                if let Ok(mut state) = self.antigravity.shared.lock() {
                    state.enabled = enabled;
                    state.view = json!({"connected":enabled});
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
                        let mut bootstrap = false;
                        if let Ok(mut state) = this.antigravity.shared.lock() {
                            if !state.bootstrapped {
                                state.bootstrapped = true;
                                bootstrap = state.enabled && !cfg!(test);
                            }
                            if state.revision != this.antigravity.seen {
                                this.antigravity.seen = state.revision;
                                this.antigravity.commands = state.commands.clone();
                                if let Ok(models) = this.shared_models.lock() {
                                    this.models = models.clone();
                                }
                                cx.notify();
                            }
                        }
                        if bootstrap {
                            this.sync_antigravity(cx);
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
    pub(super) fn open_antigravity(&mut self, cx: &mut Context<Self>) {
        let placeholder = self.t("settings.antigravity.apiKey");
        let names = cx.text_system().all_font_names();
        let candidates: &[&str] = if cfg!(target_os = "linux") {
            &["DejaVu Sans Mono", "Liberation Mono"]
        } else if cfg!(target_os = "windows") {
            &["Consolas", "Cascadia Mono", "Cascadia Code"]
        } else {
            &["Menlo", "SF Mono", "Monaco"]
        };
        let mono = candidates
            .iter()
            .find(|family| names.iter().any(|name| name.eq_ignore_ascii_case(family)))
            .map(|family| SharedString::from((*family).to_owned()));
        self.inputs["antigravity_key"].update(cx, |input, cx| {
            input.set_masked(true, cx);
            input.set_typography(13., 18., true, cx);
            if let Some(family) = &mono {
                input.set_font_family(family.clone(), cx);
            }
            input.set_external_text(String::new(), cx);
            input.set_placeholder(placeholder, cx);
        });
        self.inputs["base_url"].update(cx, |input, cx| {
            input.set_placeholder("agy".into(), cx);
            input.set_typography(13., 18., true, cx);
            if let Some(family) = &mono {
                input.set_font_family(family.clone(), cx);
            }
        });
        self.sync_antigravity(cx);
    }
    pub(super) fn sync_antigravity(&mut self, cx: &mut Context<Self>) {
        if self
            .antigravity
            .shared
            .lock()
            .is_ok_and(|state| state.enabled && !state.busy)
        {
            self.antigravity_command(AntigravityCommand::Status, cx);
        }
    }
    pub(super) fn antigravity_input_changed(&mut self, name: &str, cx: &mut Context<Self>) -> bool {
        // Swallow transient-key changes even while this card is hidden.
        if name == "antigravity_key" {
            return true;
        }
        if self.provider_page.as_deref() != Some("antigravity") || name != "base_url" {
            return false;
        }
        if self.read_only {
            return true;
        }
        let Some(mut config) = self.agy_config() else {
            return true;
        };
        config.base_url = self.input_text("base_url", cx).trim().into();
        let saved = serde_json::to_value(&config).unwrap_or_default();
        if let Err(error) = self.store.update("providers/antigravity", |before| {
            let mut value = before.unwrap_or_else(|| json!({}));
            let object = value.as_object_mut().ok_or_else(|| {
                anyhow::anyhow!("Provider settings are not an object; the file was preserved.")
            })?;
            object.extend(saved.as_object().unwrap().clone());
            object.remove("api_key");
            Ok(value)
        }) {
            self.status = error.to_string();
            return true;
        }
        self.providers.insert("antigravity".into(), config.clone());
        if let Ok(mut configs) = self.shared_providers.lock() {
            configs.insert("antigravity".into(), config);
        }
        self.invalidate_usage();
        let epoch = {
            let mut state = self
                .antigravity
                .shared
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            state.cancel.store(true, Ordering::Release);
            state.epoch = state.epoch.wrapping_add(1);
            state.busy = false;
            state.waiting = false;
            state.epoch
        };
        cx.spawn(async move |this, cx| {
            cx.background_executor()
                .timer(Duration::from_millis(400))
                .await;
            let _ = this.update(cx, |this, cx| {
                if this
                    .antigravity
                    .shared
                    .lock()
                    .is_ok_and(|state| state.epoch == epoch)
                {
                    this.sync_antigravity(cx);
                }
            });
        })
        .detach();
        true
    }
    pub(super) fn antigravity_command(
        &mut self,
        command: AntigravityCommand,
        cx: &mut Context<Self>,
    ) {
        if self.read_only
            && matches!(
                command,
                AntigravityCommand::Connect
                    | AntigravityCommand::Login(_)
                    | AntigravityCommand::Disconnect
            )
        {
            self.status = "This profile is read-only.".into();
            return;
        }
        if matches!(command, AntigravityCommand::Disconnect) {
            let mut state = self
                .antigravity
                .shared
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            state.cancel.store(true, Ordering::Release);
            state.epoch = state.epoch.wrapping_add(1);
            state.busy = false;
            state.waiting = false;
            {
                if let Err(error) = policy::save_enabled(&self.store, false) {
                    state.status = json!(error.to_string());
                    cx.notify();
                    return;
                }
                state.enabled = false;
                state.view = json!({"connected":false});
                state.status = json!("");
                scoria::antigravity::disconnect();
            }
            state.revision = state.revision.wrapping_add(1);
            cx.notify();
            return;
        }
        let key = if matches!(command, AntigravityCommand::Login(_)) {
            self.input_text("antigravity_key", cx).trim().to_owned()
        } else {
            String::new()
        };
        if matches!(command, AntigravityCommand::Login(_)) && key.is_empty() {
            return;
        }
        let Some(config) = self.agy_config() else {
            return;
        };
        let (epoch, cancel) = {
            let mut state = self
                .antigravity
                .shared
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            let passive = matches!(
                command,
                AntigravityCommand::Status | AntigravityCommand::Models
            );
            if state.waiting || (passive && (state.busy || !state.enabled)) {
                return;
            }
            state.cancel.store(true, Ordering::Release);
            state.cancel = Arc::new(AtomicBool::new(false));
            self.antigravity.local_cancel = state.cancel.clone();
            state.epoch = state.epoch.wrapping_add(1);
            state.busy = true;
            state.waiting = !passive;
            state.status = json!("");
            state.revision = state.revision.wrapping_add(1);
            (state.epoch, state.cancel.clone())
        };
        let empty = !self
            .models
            .iter()
            .any(|model| model["provider"] == "antigravity");
        let (tx, rx) = mpsc::channel::<CheckEvent>();
        std::thread::spawn(move || {
            let result = if let AntigravityCommand::Login(method) = command {
                scoria::antigravity::login(&config, method, &key, &cancel)
            } else {
                scoria::antigravity::status(&config, &cancel)
            }
            .map_err(|error| error.to_string());
            let refresh = result.as_ref().is_ok_and(|view| view["connected"] == true)
                && (empty || !matches!(command, AntigravityCommand::Status));
            if tx.send(CheckEvent::Account(result)).is_ok()
                && refresh
                && !cancel.load(Ordering::Acquire)
            {
                let _ = tx.send(CheckEvent::Models(
                    scoria::antigravity::models(&config, &cancel)
                        .map_err(|error| error.to_string()),
                ));
            }
            let _ = tx.send(CheckEvent::Finished);
        });
        cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor()
                    .timer(Duration::from_millis(30))
                    .await;
                let mut done = false;
                if this
                    .update(cx, |this, cx| {
                        let shared = this.antigravity.shared.clone();
                        let mut state = shared
                            .lock()
                            .unwrap_or_else(std::sync::PoisonError::into_inner);
                        if state.epoch != epoch {
                            done = true;
                            return;
                        }
                        match rx.try_recv() {
                            Ok(CheckEvent::Account(result)) => {
                                state.busy = false;
                                state.waiting = false;
                                if matches!(command, AntigravityCommand::Login(_)) {
                                    this.inputs["antigravity_key"].update(cx, |input, cx| {
                                        input.set_external_text(String::new(), cx)
                                    });
                                }
                                match result {
                                    Ok(view) => {
                                        let enabling = view["connected"] == true
                                            && matches!(
                                                command,
                                                AntigravityCommand::Connect
                                                    | AntigravityCommand::Login(_)
                                            );
                                        if enabling {
                                            match policy::save_enabled(&this.store, true) {
                                                Ok(()) => state.enabled = true,
                                                Err(error) => {
                                                    state.status = json!(error.to_string());
                                                    state.revision = state.revision.wrapping_add(1);
                                                    cx.notify();
                                                    return;
                                                }
                                            }
                                        }
                                        let change = policy::apply(
                                            &view,
                                            state.view["connected"] == true,
                                            state.enabled,
                                            !matches!(command, AntigravityCommand::Status),
                                            false,
                                        );
                                        state.status = change["status"].clone();
                                        state.view = view;
                                        if change["changed"] == true {
                                            this.invalidate_usage();
                                        }
                                        if let Some(commands) = state.view["commands"]
                                            .as_array()
                                            .filter(|list| !list.is_empty())
                                        {
                                            state.commands = commands.clone();
                                        }
                                        this.antigravity.commands = state.commands.clone();
                                    }
                                    Err(error) => state.status = json!(error),
                                }
                                state.revision = state.revision.wrapping_add(1);
                                cx.notify();
                            }
                            Ok(CheckEvent::Models(result)) => {
                                state.revision = state.revision.wrapping_add(1);
                                match result {
                                    Ok(models) => {
                                        drop(state);
                                        this.models
                                            .retain(|model| model["provider"] != "antigravity");
                                        this.models.extend(models);
                                        this.publish_models();
                                    }
                                    Err(error) => state.status = json!(error),
                                }
                                cx.notify();
                            }
                            Ok(CheckEvent::Finished) => {
                                done = true;
                            }
                            Err(mpsc::TryRecvError::Disconnected) => {
                                done = true;
                                state.busy = false;
                                state.waiting = false;
                                state.status = json!("Antigravity account worker stopped.");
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
        let state = self
            .antigravity
            .shared
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let mut account = state.view.clone();
        if !account.is_object() {
            account = json!({});
        }
        account["waiting"] = json!(state.waiting);
        let display = policy::presentation(&account);
        let p = self.palette();
        let colors = scoria::waiting_text::colors(&self.prefs.theme, self.system_dark);
        let count = self
            .models
            .iter()
            .filter(|model| model["provider"] == "antigravity")
            .map(|model| policy::text(&model["api"]))
            .collect::<std::collections::BTreeSet<_>>()
            .len();
        let word = if state.view["connected"] == true {
            if count > 0 {
                self.t("settings.models")
                    .replace("{count}", &count.to_string())
            } else {
                self.t("settings.connected")
            }
        } else {
            self.t("settings.off")
        };
        let mut rows = vec![
            div()
                .text_size(design(13.5))
                .line_height(design(20.))
                .text_color(rgb(p.muted))
                .child(self.t("settings.lead"))
                .into_any_element(),
            div()
                .mt(design(18.))
                .flex()
                .items_start()
                .child(
                    div()
                        .id("agy-back")
                        .focusable()
                        .tab_stop(true)
                        .role(Role::Button)
                        .aria_label(self.t("settings.back"))
                        .text_size(design(13.))
                        .line_height(design(18.))
                        .py(design(4.))
                        .pl(design(4.))
                        .pr(design(10.))
                        .ml(design(-6.))
                        .flex()
                        .items_center()
                        .gap(design(4.))
                        .text_color(rgb(p.muted))
                        .cursor_pointer()
                        .on_click(cx.listener(|this, _, window, cx| {
                            this.command(Command::Page("providers".into()), window, cx)
                        }))
                        .child(
                            svg()
                                .path("provider-back.svg")
                                .size(design(16.))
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
                        .path("brand-antigravity.svg")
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
                                .line_height(design(31.05))
                                .font_weight(FontWeight::LIGHT)
                                .child("Antigravity"),
                        )
                        .child(
                            div()
                                .text_size(design(13.))
                                .line_height(design(18.))
                                .flex()
                                .gap(design(4.))
                                .text_color(rgb(p.muted))
                                .child(format!("{} ·", self.t("settings.sub.antigravity")))
                                .child(
                                    div()
                                        .text_color(rgb(if state.view["connected"] == true {
                                            colors.success
                                        } else {
                                            p.muted
                                        }))
                                        .child(word),
                                ),
                        ),
                )
                .into_any_element(),
        ];
        let mut controls = div().flex().flex_col().items_end();
        let mut account_row = div()
            .flex()
            .items_center()
            .justify_end()
            .gap(design(8.))
            .min_h(design(36.));
        let who = self.agy_text(&display["who"]);
        if state.waiting {
            account_row = account_row.child(scoria::waiting_text::waiting(
                "antigravity-waiting",
                who,
                colors.foreground,
                cx.reduce_motion(),
            ));
        } else if !who.is_empty() {
            account_row = account_row.child(
                div()
                    .text_size(design(13.))
                    .max_w(design(220.))
                    .text_ellipsis()
                    .child(who),
            );
        }
        if !state.waiting {
            account_row = account_row.child(self.agy_button(
                if state.view["connected"] == true {
                    "agy-disconnect"
                } else {
                    "agy-connect"
                },
                &self.t(if state.view["connected"] == true {
                    "settings.antigravity.disconnect"
                } else {
                    "settings.antigravity.connect"
                }),
                if state.view["connected"] == true {
                    AntigravityCommand::Disconnect
                } else {
                    AntigravityCommand::Connect
                },
                state.view["connected"] != true,
                cx,
            ));
        }
        controls = controls.child(account_row).child(
            div()
                .flex()
                .items_center()
                .gap(design(8.))
                .mt(design(8.))
                .child(
                    div()
                        .w(design(260.))
                        .flex_shrink_0()
                        .child(self.field("antigravity_key", 36.)),
                )
                .child(self.agy_button(
                    "agy-use-key",
                    &self.t("settings.antigravity.apiKeyUse"),
                    AntigravityCommand::Login("gemini-api-key"),
                    false,
                    cx,
                )),
        );
        if !state.status.is_null() && state.status != "" {
            controls = controls.child(
                div()
                    .id("antigravity-status")
                    .role(Role::Status)
                    .max_w(design(260.))
                    .mr(design(16.))
                    .mt(design(6.))
                    .min_h(design(18.))
                    .text_align(TextAlign::Right)
                    .text_size(design(13.))
                    .line_height(design(18.))
                    .text_color(rgb(colors.danger))
                    .child(self.agy_text(&state.status)),
            );
        }
        let hint = div()
            .flex()
            .flex_col()
            .child(self.agy_hint(self.t("settings.antigravity.hint")))
            .child(
                div()
                    .id("agy-download")
                    .focusable()
                    .tab_stop(true)
                    .role(Role::Link)
                    .aria_label(policy::CLI_URL)
                    .text_size(design(13.))
                    .line_height(design(18.))
                    .whitespace_nowrap()
                    .underline()
                    .text_color(rgb(p.muted))
                    .cursor_pointer()
                    .on_click(|_, _, cx| cx.open_url(policy::CLI_URL))
                    .child("antigravity.google."),
            );
        rows.push(self.agy_row(
            self.t("settings.antigravity.label"),
            hint.into_any_element(),
            controls.into_any_element(),
            None,
        ));
        rows.push(self.agy_row(
            self.t("settings.antigravity.address"),
            self.agy_hint(self.t("settings.antigravity.address.hint")),
            self.field("base_url", 36.),
            Some(260.),
        ));
        rows
    }
    fn agy_row(
        &self,
        label: String,
        hint: AnyElement,
        control: AnyElement,
        width: Option<f32>,
    ) -> AnyElement {
        div()
            .border_t(design(1.))
            .border_color(rgb(self.palette().border))
            .py(design(14.))
            .flex()
            .gap(design(24.))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .flex_col()
                    .gap(design(4.))
                    .child(
                        div()
                            .text_size(design(15.))
                            .line_height(design(22.5))
                            .font_weight(FontWeight::MEDIUM)
                            .child(label),
                    )
                    .child(hint),
            )
            .child(
                div()
                    .when_some(width, |el, width| el.w(design(width)))
                    .flex_shrink_0()
                    .child(control),
            )
            .into_any_element()
    }
    fn agy_hint(&self, text: String) -> AnyElement {
        div()
            .text_size(design(13.))
            .line_height(design(18.))
            .font_weight(FontWeight::NORMAL)
            .text_color(rgb(self.palette().muted))
            .child(text)
            .into_any_element()
    }
    fn agy_button(
        &self,
        id: &str,
        text: &str,
        command: AntigravityCommand,
        primary: bool,
        cx: &Context<Self>,
    ) -> AnyElement {
        let p = self.palette();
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
            .flex_shrink_0()
            .text_size(design(13.5))
            .font_weight(FontWeight::SEMIBOLD)
            .bg(rgb(if primary { p.accent } else { p.raised }))
            .text_color(rgb(if primary { 0x101010 } else { p.text }))
            .cursor_pointer()
            .on_click(cx.listener(move |this, _, window, cx| {
                window.focus(&this.focus, cx);
                this.command(Command::Antigravity(command), window, cx)
            }))
            .child(text.to_owned())
            .into_any_element()
    }
}
