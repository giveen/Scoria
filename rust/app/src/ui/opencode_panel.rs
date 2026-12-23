use super::*;
use std::sync::{LazyLock, atomic::AtomicU64};

#[derive(Default)]
pub(super) struct SaveGate {
    pub(super) revision: AtomicU64,
    pub(super) write: Mutex<()>,
}
type SaveGates = BTreeMap<(PathBuf, String), Arc<SaveGate>>;
static SAVES: LazyLock<Mutex<SaveGates>> = LazyLock::new(Default::default);
pub(super) fn save_gate(profile: &std::path::Path, provider: &str) -> Arc<SaveGate> {
    let mut gates = SAVES.lock().unwrap_or_else(|error| error.into_inner());
    gates
        .entry((profile.into(), provider.into()))
        .or_default()
        .clone()
}
#[derive(Default)]
struct Service {
    accepted: bool,
    checking: bool,
    revision: u64,
    epoch: u64,
    status: String,
    unsaved: bool,
    cancel: Arc<AtomicBool>,
}
pub(super) struct OpenCodeUi {
    services: BTreeMap<String, Service>,
    revealed: bool,
    reveal_focus: FocusHandle,
}
impl OpenCodeUi {
    pub(super) fn new(cx: &App) -> Self {
        Self {
            services: Default::default(),
            revealed: false,
            reveal_focus: cx.focus_handle(),
        }
    }
}
impl Drop for OpenCodeUi {
    fn drop(&mut self) {
        for service in self.services.values() {
            service.cancel.store(true, Ordering::Release);
        }
    }
}

impl Scoria {
    pub(super) fn opencode_model_available(&self, model: &Value) -> bool {
        let Some(provider) = model["provider"]
            .as_str()
            .filter(|provider| matches!(*provider, "opencode" | "opencode-go"))
        else {
            return true;
        };
        !self.opencode.services.contains_key(provider)
            || self
                .providers
                .get(provider)
                .is_some_and(|config| !config.api_key.is_empty())
    }
    pub(super) fn conceal_opencode(&mut self, cx: &mut Context<Self>) {
        self.opencode.revealed = false;
        if let Some(input) = self.inputs.get("api_key") {
            input.update(cx, |input, cx| input.set_masked(true, cx));
        }
        cx.notify();
    }
    pub(super) fn reveal_opencode(&mut self, cx: &mut Context<Self>) {
        self.opencode.revealed = !self.opencode.revealed;
        let masked = !self.opencode.revealed;
        if let Some(input) = self.inputs.get("api_key") {
            input.update(cx, |input, cx| input.set_masked(masked, cx));
        }
        cx.notify();
    }
    pub(super) fn open_opencode(&mut self, id: &str, cx: &mut Context<Self>) {
        self.conceal_opencode(cx);
        let gate = save_gate(&self.profile, id);
        let revision = gate.revision.load(Ordering::Acquire);
        // Another native peer may have changed this credential while this card
        // was closed. A queued check must use that current shared identity.
        if revision > 0 {
            let shared = self
                .shared_providers
                .lock()
                .ok()
                .and_then(|shared| shared.get(id).cloned());
            if let Some(config) = shared {
                if let Some(input) = self.inputs.get("api_key") {
                    input.update(cx, |input, cx| {
                        input.set_external_text(config.api_key.clone(), cx)
                    });
                }
                self.providers.insert(id.into(), config);
            }
        }
        if let Some(input) = self.inputs.get("api_key") {
            input.update(cx, |input, cx| input.set_placeholder("oc_sk_…".into(), cx));
        }
        let has_key = self
            .providers
            .get(id)
            .is_some_and(|config| !config.api_key.is_empty());
        self.opencode
            .services
            .entry(id.into())
            .or_insert_with(|| Service {
                accepted: has_key,
                revision,
                ..Default::default()
            });
        if let Some(service) = self
            .opencode
            .services
            .get_mut(id)
            .filter(|service| service.revision != revision)
        {
            service.accepted = false;
        }
        if has_key {
            self.check_opencode(id, false, cx);
        }
    }
    pub(super) fn opencode_key_changed(&mut self, key: String, cx: &mut Context<Self>) {
        if self.read_only {
            return;
        }
        let Some(id) = self
            .provider_page
            .clone()
            .filter(|id| matches!(id.as_str(), "opencode" | "opencode-go"))
        else {
            return;
        };
        let key = key.trim().to_owned();
        let Some(config) = self.providers.get_mut(&id) else {
            return;
        };
        if config.api_key == key {
            return;
        }
        config.api_key = key.clone();
        let mut saved = config.clone();
        saved.api_key.clear();
        self.mark_model_credential_changed(&id);
        self.invalidate_usage();
        if let Ok(mut shared) = self.shared_providers.lock()
            && let Some(config) = self.providers.get(&id)
        {
            shared.insert(id.clone(), config.clone());
        }
        let gate = save_gate(&self.profile, &id);
        let revision = gate.revision.fetch_add(1, Ordering::AcqRel).wrapping_add(1);
        let checking = self.t("settings.key.checking");
        let row = self.opencode.services.entry(id.clone()).or_default();
        row.cancel.store(true, Ordering::Release);
        row.cancel = Arc::new(AtomicBool::new(false));
        row.epoch = row.epoch.wrapping_add(1);
        row.revision = revision;
        row.accepted = false;
        row.checking = !key.is_empty();
        row.status = if key.is_empty() {
            String::new()
        } else {
            checking
        };
        row.unsaved = false;
        let store = self.store.clone();
        let worker_id = id.clone();
        let worker_gate = gate.clone();
        cx.spawn(async move |this, cx| {
            let result = cx
                .background_executor()
                .spawn(async move {
                    let _write = worker_gate
                        .write
                        .lock()
                        .map_err(|_| "Credential writer lock poisoned".to_string())?;
                    if worker_gate.revision.load(Ordering::Acquire) != revision {
                        return Ok(None);
                    }
                    let secret = providers::credential_set(&worker_id, &key)
                        .map_err(|error| error.to_string());
                    let config = serde_json::to_value(saved)
                        .map_err(|error| error.to_string())
                        .and_then(|value| {
                            store
                                .write(&format!("providers/{worker_id}"), &value)
                                .map_err(|error| error.to_string())
                        });
                    config?;
                    Ok::<_, String>(Some(secret.is_ok()))
                })
                .await;
            let _ = this.update(cx, |this, cx| {
                if gate.revision.load(Ordering::Acquire) != revision {
                    return;
                }
                let unsaved = this.t("settings.key.unsaved");
                let row = this.opencode.services.entry(id.clone()).or_default();
                match result {
                    Ok(Some(saved)) => {
                        row.unsaved = !saved;
                        if !saved {
                            row.status = unsaved;
                        }
                    }
                    Ok(None) => {}
                    Err(error) => row.status = error,
                }
                cx.notify();
            });
        })
        .detach();
        let id = self.provider_page.clone().unwrap();
        self.check_opencode(&id, true, cx);
        cx.notify();
    }
    fn check_opencode(&mut self, id: &str, debounce: bool, cx: &mut Context<Self>) {
        let Some(config) = self
            .providers
            .get(id)
            .cloned()
            .filter(|config| !config.api_key.is_empty())
        else {
            return;
        };
        let id = id.to_owned();
        let gate = save_gate(&self.profile, &id);
        let revision = gate.revision.load(Ordering::Acquire);
        let checking = self.t("settings.key.checking");
        let row = self.opencode.services.entry(id.clone()).or_default();
        row.cancel.store(true, Ordering::Release);
        row.cancel = Arc::new(AtomicBool::new(false));
        row.epoch = row.epoch.wrapping_add(1);
        row.checking = true;
        row.status = checking;
        row.revision = revision;
        let epoch = row.epoch;
        let cancel = row.cancel.clone();
        let pending = cancel.clone();
        cx.spawn(async move |this, cx| {
            if debounce {
                cx.background_executor()
                    .timer(Duration::from_millis(400))
                    .await;
            }
            if pending.load(Ordering::Acquire) || gate.revision.load(Ordering::Acquire) != revision
            {
                return;
            }
            let result = cx
                .background_executor()
                .spawn(async move {
                    scoria::opencode::models(&config, &cancel).map_err(|error| {
                        (
                            error.to_string(),
                            error.downcast_ref::<reqwest::Error>().is_some(),
                        )
                    })
                })
                .await;
            let _ = this.update(cx, |this, cx| {
                if pending.load(Ordering::Acquire)
                    || gate.revision.load(Ordering::Acquire) != revision
                {
                    return;
                }
                let unsaved = this.t("settings.key.unsaved");
                let result = result.map_err(|(message, network)| {
                    let status = message
                        .strip_prefix("HTTP ")
                        .and_then(|message| message.split_once(':'))
                        .and_then(|(status, _)| status.parse::<u16>().ok());
                    let key = if network {
                        Some("error.connect")
                    } else {
                        match status {
                            Some(401) => Some("error.key"),
                            Some(402) => Some("error.quota"),
                            Some(429) => Some("error.rate"),
                            Some(500..) => Some("error.server"),
                            _ => None,
                        }
                    };
                    key.map(|key| {
                        this.t(key).replace(
                            "{provider}",
                            if id == "opencode-go" {
                                "OpenCode Go"
                            } else {
                                "OpenCode"
                            },
                        )
                    })
                    .unwrap_or(message)
                });
                let row = this.opencode.services.entry(id.clone()).or_default();
                if row.epoch != epoch {
                    return;
                }
                row.checking = false;
                match result {
                    Ok(models) => {
                        row.accepted = true;
                        row.status = if row.unsaved { unsaved } else { String::new() };
                        this.models.retain(|model| model["provider"] != id);
                        this.models.extend(models);
                        this.publish_models();
                        this.sync_picker_sections(cx);
                    }
                    Err(error) => {
                        row.accepted = false;
                        row.status = error;
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }
    pub(super) fn opencode_settings(&self, id: &str, cx: &Context<Self>) -> Vec<AnyElement> {
        let p = self.palette();
        let service = self.opencode.services.get(id);
        let keyed = self
            .providers
            .get(id)
            .is_some_and(|config| !config.api_key.is_empty());
        let gate = save_gate(&self.profile, id);
        let accepted = keyed
            && service.is_some_and(|service| {
                service.accepted && service.revision == gate.revision.load(Ordering::Acquire)
            });
        let count = self
            .models
            .iter()
            .filter(|model| model["provider"] == id)
            .map(|model| model["api"].to_string())
            .collect::<std::collections::BTreeSet<_>>()
            .len();
        let word = if accepted {
            if count == 0 {
                self.t("settings.connected")
            } else {
                self.t("settings.models")
                    .replace("{count}", &count.to_string())
            }
        } else {
            self.t("settings.off")
        };
        let status = service
            .map(|service| service.status.clone())
            .unwrap_or_default();
        let name = if id == "opencode-go" {
            "OpenCode Go"
        } else {
            "OpenCode"
        };
        let key = div()
            .id("opencode-key-control")
            .role(Role::Group)
            .aria_label(self.t(&format!("settings.{id}.key")))
            .w(design(260.))
            .h(design(36.))
            .flex()
            .items_center()
            .gap(design(9.))
            .rounded(design(18.))
            .bg(rgb(p.raised))
            .border(design(1.))
            .border_color(rgb(p.border))
            .pl(design(16.))
            .pr(design(5.))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .h(design(24.))
                    .child(self.inputs["api_key"].clone()),
            )
            .when(keyed, |key| {
                key.child(
                    div()
                        .id("opencode-reveal")
                        .track_focus(&self.opencode.reveal_focus)
                        .tab_stop(true)
                        .role(Role::Button)
                        .size(design(28.))
                        .flex_shrink_0()
                        .rounded_full()
                        .flex()
                        .items_center()
                        .justify_center()
                        .cursor_pointer()
                        .text_color(rgb(p.muted))
                        .hover(move |style| style.bg(rgb(p.border)))
                        .aria_label(self.t(if self.opencode.revealed {
                            "settings.key.hide"
                        } else {
                            "settings.key.show"
                        }))
                        .on_click(cx.listener(|this, _, window, cx| {
                            window.focus(&this.opencode.reveal_focus, cx);
                            this.reveal_opencode(cx);
                        }))
                        .child(
                            svg()
                                .path(if self.opencode.revealed {
                                    "key-eye-shown.svg"
                                } else {
                                    "key-eye.svg"
                                })
                                .size(design(20.))
                                .text_color(rgb(p.muted)),
                        ),
                )
            });
        vec![
            self.hint(self.t("settings.lead")),
            div()
                .mt(design(12.))
                .mb(design(8.))
                .child(
                    div()
                        .id("opencode-back")
                        .focusable()
                        .tab_stop(true)
                        .role(Role::Button)
                        .aria_label(self.t("settings.back"))
                        .cursor_pointer()
                        .flex()
                        .items_center()
                        .gap(design(6.))
                        .text_color(rgb(p.muted))
                        .text_size(design(13.))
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
                    div()
                        .relative()
                        .size(design(46.))
                        .child(
                            svg()
                                .path("brand-opencode.svg")
                                .size(design(46.))
                                .text_color(rgb(p.text)),
                        )
                        .when(id == "opencode-go", |mark| {
                            mark.child(
                                div()
                                    .absolute()
                                    .bottom(design(-8.))
                                    .right(design(-14.))
                                    .w(design(22.))
                                    .h(design(15.))
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .rounded(design(5.))
                                    .bg(rgb(p.text))
                                    .text_color(rgb(p.raised))
                                    .text_size(design(11.))
                                    .font_weight(FontWeight::BOLD)
                                    .child("Go"),
                            )
                        }),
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
                                .child(name),
                        )
                        .child(
                            div()
                                .flex()
                                .gap(design(4.))
                                .text_size(design(13.))
                                .text_color(rgb(p.muted))
                                .child(format!("{} ·", self.t(&format!("settings.sub.{id}"))))
                                .child(
                                    div()
                                        .when(accepted, |style| style.text_color(rgb(0x69b991)))
                                        .child(word),
                                ),
                        ),
                )
                .into_any_element(),
            div()
                .border_t(design(1.))
                .border_color(rgb(p.border))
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
                        .child(self.label(self.t(&format!("settings.{id}.key"))))
                        .child(
                            div()
                                .text_size(design(13.))
                                .text_color(rgb(p.muted))
                                .child(self.t(&format!("settings.{id}.hint")))
                                .child(
                                    div()
                                        .id("opencode-console")
                                        .focusable()
                                        .tab_stop(true)
                                        .role(Role::Link)
                                        .aria_label("opencode.ai")
                                        .cursor_pointer()
                                        .text_size(design(13.))
                                        .underline()
                                        .on_click(|_, _, cx| {
                                            cx.open_url("https://opencode.ai/console")
                                        })
                                        .child("opencode.ai."),
                                ),
                        ),
                )
                .child(
                    div()
                        .w(design(260.))
                        .flex_shrink_0()
                        .flex()
                        .flex_col()
                        .gap(design(6.))
                        .child(key)
                        .child(
                            div()
                                .id("opencode-key-status")
                                .role(Role::Status)
                                .text_size(design(12.))
                                .text_color(rgb(p.muted))
                                .child(status),
                        ),
                )
                .into_any_element(),
        ]
    }
}
