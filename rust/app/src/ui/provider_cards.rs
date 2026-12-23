use super::*;
use scoria::{provider_card, provider_catalog};

#[derive(Default)]
struct Service {
    probe: provider_card::Probe,
    cancel: Arc<AtomicBool>,
    gate_revision: u64,
    signature: String,
}
pub(super) struct ProviderCards {
    services: BTreeMap<String, Service>,
    revealed: bool,
    eye: FocusHandle,
}
impl ProviderCards {
    pub(super) fn new(cx: &App) -> Self {
        Self {
            services: BTreeMap::new(),
            revealed: false,
            eye: cx.focus_handle(),
        }
    }
}
impl Drop for ProviderCards {
    fn drop(&mut self) {
        for row in self.services.values() {
            row.cancel.store(true, Ordering::Release);
        }
    }
}
impl Scoria {
    pub(super) fn refresh_served_catalogue(&mut self, id: &str, cx: &mut Context<Self>) {
        if !matches!(id, "local" | "custom" | "basalt") {
            return;
        }
        if let Some(config) = self
            .shared_providers
            .lock()
            .ok()
            .and_then(|configs| configs.get(id).cloned())
        {
            self.providers.insert(id.into(), config);
        }
        self.provider_cards
            .services
            .entry(id.into())
            .or_default()
            .signature
            .clear();
        self.check_provider_card(id, false, cx);
    }
    fn provider_card_error_text(
        &self,
        id: &str,
        error: &provider_catalog::CatalogueError,
        keyless: bool,
    ) -> String {
        provider_card::card_error_key(id, error.status, &error.code, keyless)
            .map(|key| {
                self.t(&key)
                    .replace("{provider}", scoria::model_catalog::provider_label(id))
                    .replace("{status}", &error.status.to_string())
            })
            .unwrap_or_else(|| {
                if id == "deepseek"
                    && error.message == format!("DeepSeek returned error {}", error.status)
                {
                    self.t("error.status")
                        .replace("{status}", &error.status.to_string())
                } else {
                    error.message.clone()
                }
            })
    }
    pub(super) fn provider_card_catalogue_failed(
        &mut self,
        id: &str,
        error: &provider_catalog::CatalogueError,
    ) {
        if !provider_card::managed(id) {
            return;
        }
        let keyless = self
            .shared_providers
            .lock()
            .ok()
            .and_then(|configs| configs.get(id).map(|config| config.api_key.is_empty()))
            .unwrap_or(true);
        let text = self.provider_card_error_text(id, error, keyless);
        let row = self.provider_cards.services.entry(id.into()).or_default();
        row.probe.checking = false;
        row.probe.accepted = false;
        row.probe.status = text;
    }
    pub(super) fn provider_card_catalogue_checked(&mut self, id: &str) {
        if !provider_card::managed(id) {
            return;
        }
        let Some(config) = self
            .shared_providers
            .lock()
            .ok()
            .and_then(|configs| configs.get(id).cloned())
        else {
            return;
        };
        if !provider_card::has(id, &config.api_key, &config.base_url) {
            return;
        }
        let names = scoria::model_catalog::hand(
            &self
                .manual_models(id)
                .unwrap_or_else(|| config.model.clone()),
            "",
        )["names"]
            .as_array()
            .unwrap()
            .iter()
            .filter_map(Value::as_str)
            .collect::<Vec<_>>()
            .join(",");
        let signature = format!(
            "{}\n{}\n{}\n{}",
            config.api_key,
            config.base_url,
            names,
            self.manual_context(id)
        );
        let unsaved = self.t("settings.key.unsaved");
        let small = if matches!(id, "local" | "custom" | "basalt") {
            provider_card::cramped(
                &self
                    .models
                    .iter()
                    .filter(|model| model["provider"] == id)
                    .cloned()
                    .collect::<Vec<_>>(),
            )
            .map(|small| {
                self.t("settings.window.small")
                    .replace("{models}", &small)
                    .replace("{need}", "107,000")
            })
            .unwrap_or_default()
        } else {
            String::new()
        };
        let row = self.provider_cards.services.entry(id.into()).or_default();
        row.probe.accepted = true;
        row.probe.checking = false;
        row.probe.status = if row.probe.unsaved { unsaved } else { small };
        row.signature = signature;
        row.gate_revision = opencode_panel::save_gate(&self.profile, id)
            .revision
            .load(Ordering::Acquire);
    }
    pub(super) fn provider_card_word(&self, id: &str) -> (bool, String) {
        let config = self
            .shared_providers
            .lock()
            .ok()
            .and_then(|configs| configs.get(id).cloned());
        let accepted = config.is_some_and(|config| {
            let names = scoria::model_catalog::hand(
                &self
                    .manual_models(id)
                    .unwrap_or_else(|| config.model.clone()),
                "",
            )["names"]
                .as_array()
                .unwrap()
                .iter()
                .filter_map(Value::as_str)
                .collect::<Vec<_>>()
                .join(",");
            let signature = format!(
                "{}\n{}\n{}\n{}",
                config.api_key,
                config.base_url,
                names,
                self.manual_context(id)
            );
            self.provider_cards.services.get(id).is_some_and(|service| {
                service.probe.accepted
                    && service.signature == signature
                    && service.gate_revision
                        == opencode_panel::save_gate(&self.profile, id)
                            .revision
                            .load(Ordering::Acquire)
            })
        });
        let count = self
            .models
            .iter()
            .filter(|model| model["provider"] == id)
            .filter_map(|model| model["api"].as_str())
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
        (accepted, word)
    }
    pub(super) fn provider_card_status(&self, id: &str) -> String {
        self.provider_cards
            .services
            .get(id)
            .map(|row| row.probe.status.clone())
            .unwrap_or_default()
    }
    pub(super) fn conceal_provider_cards(&mut self, cx: &mut Context<Self>) {
        self.provider_cards.revealed = false;
        if let Some(input) = self.inputs.get("api_key") {
            input.update(cx, |input, cx| input.set_masked(true, cx));
        }
    }
    pub(super) fn open_provider_card(&mut self, id: &str, cx: &mut Context<Self>) {
        let Some(spec) = provider_card::spec(id) else {
            return;
        };
        self.conceal_provider_cards(cx);
        let config = self
            .shared_providers
            .lock()
            .ok()
            .and_then(|configs| configs.get(id).cloned());
        let Some(mut config) = config else {
            return;
        };
        if matches!(id, "local" | "custom" | "basalt")
            && self.manual_address(id).is_none()
            && !self
                .model_picker
                .configured
                .lock()
                .is_ok_and(|configured| configured.contains(id))
        {
            config.base_url.clear();
        }
        self.providers.insert(id.into(), config.clone());
        for (name, value) in [
            ("api_key", config.api_key.clone()),
            (
                "base_url",
                self.manual_address(id)
                    .unwrap_or_else(|| config.base_url.clone()),
            ),
            (
                "provider_model",
                self.manual_models(id)
                    .unwrap_or_else(|| config.model.clone()),
            ),
            ("provider_context", self.manual_context(id)),
        ] {
            if let Some(input) = self.inputs.get(name) {
                input.update(cx, |input, cx| input.set_external_text(value, cx));
            }
        }
        self.inputs["api_key"].update(cx, |input, cx| {
            input.set_placeholder(spec["placeholder"].as_str().unwrap_or("sk-…").into(), cx)
        });
        if let Some(placeholder) = spec["models"].as_str() {
            self.inputs["provider_model"].update(cx, |input, cx| {
                input.set_placeholder(placeholder.into(), cx)
            });
        }
        if id == "basalt" {
            self.inputs["provider_context"]
                .update(cx, |input, cx| input.set_placeholder("1048576".into(), cx));
        }
        self.inputs["base_url"].update(cx, |input, cx| {
            input.set_placeholder(
                if id == "basalt" {
                    "http://127.0.0.1:8080"
                } else if id == "local" {
                    "http://localhost:11434"
                } else {
                    "https://api.example.com/v1"
                }
                .into(),
                cx,
            )
        });
        self.check_provider_card(id, false, cx);
    }
    fn manual_address(&self, id: &str) -> Option<String> {
        self.model_picker
            .manual
            .lock()
            .ok()
            .and_then(|hand| hand[id]["address"].as_str().map(str::to_owned))
    }
    pub(super) fn provider_card_changed(&mut self, field: &str, cx: &mut Context<Self>) -> bool {
        let Some(id) = self
            .provider_page
            .clone()
            .filter(|id| provider_card::managed(id))
        else {
            return false;
        };
        if !matches!(
            field,
            "api_key" | "base_url" | "provider_model" | "provider_context"
        ) {
            return false;
        }
        if self.read_only {
            return true;
        }
        let key = self.input_text("api_key", cx).trim().to_owned();
        let address = self.input_text("base_url", cx).trim().to_owned();
        let names = self.input_text("provider_model", cx).trim().to_owned();
        let context = self.input_text("provider_context", cx).trim().to_owned();
        let current = self
            .shared_providers
            .lock()
            .ok()
            .and_then(|configs| configs.get(&id).cloned());
        let Some(mut config) = current else {
            return true;
        };
        let previous_key = config.api_key.clone();
        let previous_address = config.base_url.clone();
        config.api_key = if matches!(id.as_str(), "local" | "basalt") {
            String::new()
        } else {
            key.clone()
        };
        if matches!(id.as_str(), "local" | "custom" | "basalt") {
            config.base_url = address.clone();
        }
        if matches!(id.as_str(), "anthropic" | "local" | "custom" | "basalt") {
            config.model = names.clone();
        }
        let mut hand = self
            .model_picker
            .manual
            .lock()
            .map(|hand| hand.clone())
            .unwrap_or(json!({}));
        let save_hand = field != "api_key"
            && matches!(id.as_str(), "anthropic" | "local" | "custom" | "basalt");
        if save_hand && hand.get(&id).is_some_and(|row| !row.is_object()) {
            self.status =
                "Manual provider settings are not an object; the file was preserved.".into();
            return true;
        }
        if save_hand && !hand[&id].is_object() {
            hand[&id] = json!({});
        }
        if save_hand {
            hand[&id]["names"] = json!(names);
        }
        if save_hand && matches!(id.as_str(), "local" | "custom" | "basalt") {
            hand[&id]["context"] = json!(context);
            hand[&id]["address"] = json!(address);
        }
        let save = (|| -> anyhow::Result<()> {
            if save_hand
                && self
                    .store
                    .read("native-provider-hand")?
                    .is_some_and(|value| !value.is_object())
            {
                anyhow::bail!(
                    "Manual provider settings are not an object; the file was preserved."
                );
            }
            let mut saved = self
                .store
                .read(&format!("providers/{id}"))?
                .unwrap_or(json!({}));
            let map = saved.as_object_mut().ok_or_else(|| {
                anyhow::anyhow!("Provider settings are not an object; the file was preserved.")
            })?;
            map.extend(serde_json::to_value(&config)?.as_object().unwrap().clone());
            map.remove("api_key");
            self.store.write(&format!("providers/{id}"), &saved)?;
            if save_hand {
                self.store.write("native-provider-hand", &hand)?;
            }
            Ok(())
        })();
        if let Err(error) = save {
            self.provider_cards
                .services
                .entry(id)
                .or_default()
                .probe
                .status = error.to_string();
            return true;
        }
        if save_hand && let Ok(mut saved) = self.model_picker.manual.lock() {
            *saved = hand;
        }
        if let Ok(mut configured) = self.model_picker.configured.lock() {
            configured.insert(id.clone());
        }
        self.providers.insert(id.clone(), config.clone());
        if let Ok(mut configs) = self.shared_providers.lock() {
            configs.insert(id.clone(), config.clone());
        }
        if previous_key != config.api_key || field == "api_key" {
            self.mark_model_credential_changed(&id);
        }
        if previous_key != config.api_key || previous_address != config.base_url {
            self.invalidate_usage();
        }
        let row = self.provider_cards.services.entry(id.clone()).or_default();
        row.cancel.store(true, Ordering::Release);
        row.probe
            .edit(provider_card::has(&id, &config.api_key, &config.base_url));
        row.signature.clear();
        if field == "api_key" || self.model_credentials_ready() {
            self.save_provider_card_key(&id, &key, cx);
        }
        self.check_provider_card(&id, true, cx);
        cx.notify();
        true
    }
    fn save_provider_card_key(&mut self, id: &str, key: &str, cx: &mut Context<Self>) {
        if matches!(id, "local" | "basalt") {
            return;
        }
        let gate = opencode_panel::save_gate(&self.profile, id);
        let revision = gate.revision.fetch_add(1, Ordering::AcqRel).wrapping_add(1);
        let worker = gate.clone();
        let id = id.to_owned();
        let key = key.to_owned();
        self.provider_cards
            .services
            .entry(id.clone())
            .or_default()
            .gate_revision = revision;
        cx.spawn(async move |this, cx| {
            let worker_id = id.clone();
            let result = cx
                .background_executor()
                .spawn(async move {
                    let _write = worker
                        .write
                        .lock()
                        .map_err(|_| "Credential writer lock poisoned".to_owned())?;
                    if worker.revision.load(Ordering::Acquire) != revision {
                        return Ok(());
                    }
                    providers::credential_set(&worker_id, &key).map_err(|error| error.to_string())
                })
                .await;
            let _ = this.update(cx, |this, cx| {
                if gate.revision.load(Ordering::Acquire) != revision {
                    return;
                }
                let unsaved = this.t("settings.key.unsaved");
                let row = this.provider_cards.services.entry(id).or_default();
                row.probe.unsaved = result.is_err();
                if result.is_err() {
                    row.probe.status = unsaved;
                }
                cx.notify();
            });
        })
        .detach();
    }
    fn check_provider_card(&mut self, id: &str, debounce: bool, cx: &mut Context<Self>) {
        let Some(config) = self.providers.get(id).cloned() else {
            return;
        };
        let has = provider_card::has(id, &config.api_key, &config.base_url);
        let names = scoria::model_catalog::hand(
            &self
                .manual_models(id)
                .unwrap_or_else(|| config.model.clone()),
            "",
        )["names"]
            .as_array()
            .unwrap()
            .iter()
            .filter_map(Value::as_str)
            .map(str::to_owned)
            .collect::<Vec<_>>();
        let signature = format!(
            "{}\n{}\n{}\n{}",
            config.api_key,
            config.base_url,
            names.join(","),
            self.manual_context(id)
        );
        let gate = opencode_panel::save_gate(&self.profile, id);
        let gate_revision = gate.revision.load(Ordering::Acquire);
        let checking_key = format!("settings.{id}.checking");
        let checking = self.t(if self.dictionaries.contains_key(&checking_key) {
            &checking_key
        } else {
            "settings.key.checking"
        });
        let row = self.provider_cards.services.entry(id.into()).or_default();
        if !debounce
            && row.signature == signature
            && (row.probe.checking || row.probe.accepted)
            && row.gate_revision == gate_revision
        {
            return;
        }
        row.cancel.store(true, Ordering::Release);
        row.cancel = Arc::new(AtomicBool::new(false));
        row.probe.edit(has);
        row.signature = signature;
        row.gate_revision = gate_revision;
        row.probe.status = if has { checking } else { String::new() };
        if !has {
            return;
        }
        let id = id.to_owned();
        let revision = row.probe.revision;
        let cancel = row.cancel.clone();
        let owner = cancel.clone();
        let requested = config.clone();
        let generations = self.model_picker.catalogues.clone();
        let legacy = matches!(id.as_str(), "local" | "custom" | "basalt")
            && self.manual_models(&id).is_none();
        let previous = self
            .models
            .iter()
            .filter(|model| model["provider"] == id)
            .cloned()
            .collect::<Vec<_>>();
        cx.spawn(async move |this, cx| {
            if debounce {
                cx.background_executor()
                    .timer(Duration::from_millis(400))
                    .await;
            }
            if owner.load(Ordering::Acquire)
                || gate.revision.load(Ordering::Acquire) != gate_revision
            {
                return;
            }
            let generation = Self::begin_catalogue(&generations, &id);
            let worker_id = id.clone();
            let keyless = config.api_key.is_empty();
            let result = cx
                .background_executor()
                .spawn(async move {
                    let result = match providers::models_with_cancel(&config, &names, &cancel) {
                        Ok(models) => Ok(models),
                        Err(error) => {
                            let error = provider_catalog::CatalogueError::from_error(&error);
                            if !cancel.load(Ordering::Acquire)
                                && error.code != "catalogue_too_large"
                                && provider_card::served_fallback(&worker_id, &names, error.status)
                            {
                                Ok(Vec::new())
                            } else {
                                Err(error)
                            }
                        }
                    };
                    result.map(|models| {
                        if legacy {
                            provider_card::retain_legacy_models(
                                &worker_id, &names, &previous, models,
                            )
                        } else {
                            models
                        }
                    })
                })
                .await;
            let _ = this.update(cx, |this, cx| {
                if owner.load(Ordering::Acquire)
                    || !Self::catalogue_current(&generations, &id, generation)
                    || gate.revision.load(Ordering::Acquire) != gate_revision
                {
                    return;
                }
                let current = this
                    .shared_providers
                    .lock()
                    .ok()
                    .and_then(|configs| configs.get(&id).cloned());
                if current.as_ref() != Some(&requested) {
                    if this.provider_page.as_deref() == Some(&id) {
                        this.open_provider_card(&id, cx);
                    }
                    return;
                }
                let result =
                    result.map_err(|error| this.provider_card_error_text(&id, &error, keyless));
                let row = this.provider_cards.services.entry(id.clone()).or_default();
                match result {
                    Ok(models) => {
                        if !row.probe.finish(revision, Ok(())) {
                            return;
                        }
                        this.replace_model_catalogue(&id, models);
                        this.provider_card_catalogue_checked(&id);
                        this.sync_picker_sections(cx);
                    }
                    Err(error) => {
                        row.probe.finish(revision, Err(error));
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }
    pub(super) fn card_field(&self, key: &str, cx: &Context<Self>) -> AnyElement {
        let p = self.palette();
        let provider = self.provider_page.as_deref().unwrap_or("");
        let property = match key {
            "basalt-dir" => "dir",
            "basalt-config" => "config",
            "basalt-reserve" => "vram",
            "provider_model" => "models",
            "provider_context" => "context",
            "base_url" if matches!(provider, "custom" | "basalt") => "address",
            _ => "key",
        };
        let input = div()
            .flex_1()
            .min_w_0()
            .h(design(24.))
            .child(self.inputs[key].clone());
        let mut out = div()
            .id(SharedString::from(format!("card-field-{key}")))
            .role(Role::Group)
            .aria_label(self.t(&format!("settings.{provider}.{property}")))
            .w_full()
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
            .child(input);
        if key == "api_key" && !self.inputs[key].read(cx).text().is_empty() {
            out = out.child(
                div()
                    .id("provider-card-eye")
                    .track_focus(&self.provider_cards.eye)
                    .tab_stop(true)
                    .role(Role::Button)
                    .aria_label(self.t(if self.provider_cards.revealed {
                        "settings.key.hide"
                    } else {
                        "settings.key.show"
                    }))
                    .aria_toggled(if self.provider_cards.revealed {
                        Toggled::True
                    } else {
                        Toggled::False
                    })
                    .size(design(28.))
                    .flex_shrink_0()
                    .rounded_full()
                    .flex()
                    .items_center()
                    .justify_center()
                    .cursor_pointer()
                    .hover(move |style| style.bg(rgb(p.border)))
                    .on_click(cx.listener(|this, _, window, cx| {
                        window.focus(&this.provider_cards.eye, cx);
                        this.provider_cards.revealed = !this.provider_cards.revealed;
                        let secret = !this.provider_cards.revealed;
                        this.inputs["api_key"].update(cx, |input, cx| input.set_masked(secret, cx));
                        cx.notify();
                    }))
                    .child(
                        svg()
                            .path(if self.provider_cards.revealed {
                                "key-eye-shown.svg"
                            } else {
                                "key-eye.svg"
                            })
                            .size(design(20.))
                            .text_color(rgb(p.muted)),
                    ),
            );
        }
        out.into_any_element()
    }
    pub(super) fn card_row(
        &self,
        label: String,
        hint: AnyElement,
        control: AnyElement,
    ) -> AnyElement {
        let p = self.palette();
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
                    .child(self.label(label))
                    .child(hint),
            )
            .child(div().w(design(260.)).flex_shrink_0().child(control))
            .into_any_element()
    }
    pub(super) fn card_hint(&self, text: String) -> AnyElement {
        div()
            .text_size(design(13.))
            .line_height(design(18.))
            .text_color(rgb(self.palette().muted))
            .child(text)
            .into_any_element()
    }
    fn card_key_hint(&self, id: &str, spec: &Value) -> AnyElement {
        let p = self.palette();
        let mut text = self.t(&format!("settings.{id}.hint"));
        let link = if let (Some(url), Some(host)) =
            (spec["link"]["url"].as_str(), spec["link"]["host"].as_str())
        {
            text.push(' ');
            let start = text.len();
            text.push_str(host);
            let end = text.len();
            text.push('.');
            Some((start..end, url.to_owned(), host.to_owned()))
        } else {
            None
        };
        let note = format!("settings.{id}.note");
        if self.dictionaries.contains_key(&note) {
            text.push(' ');
            text.push_str(&self.t(&note));
        }
        if let Some((range, url, host)) = link {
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
            let target = url.clone();
            div()
                .id("provider-card-link")
                .focusable()
                .tab_stop(true)
                .role(Role::Link)
                .aria_label(host)
                .text_size(design(13.))
                .line_height(design(18.))
                .text_color(rgb(p.muted))
                .on_click(move |event, _, cx| {
                    if matches!(event, ClickEvent::Keyboard(_)) {
                        cx.open_url(&target);
                    }
                })
                .child(
                    InteractiveText::new("provider-card-key-hint", styled)
                        .on_click(vec![range], move |_, _, cx| cx.open_url(&url)),
                )
                .into_any_element()
        } else {
            self.card_hint(text)
        }
    }
    pub(super) fn provider_card_header(&self, id: &str, cx: &Context<Self>) -> Vec<AnyElement> {
        let spec = provider_card::spec(id).unwrap();
        let p = self.palette();
        let (accepted, word) = self.provider_card_word(id);
        let name = spec["name"].as_str().unwrap();
        let name = if name.starts_with("settings.") {
            self.t(name)
        } else {
            name.into()
        };
        let out = vec![
            self.hint(self.t("settings.lead")),
            div()
                .mt(design(12.))
                .mb(design(8.))
                .child(
                    div()
                        .id("provider-card-back")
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
                        .path(SharedString::from(
                            spec["mark"].as_str().unwrap().to_owned(),
                        ))
                        .size(design(46.))
                        .text_color(rgb(spec["color"]
                            .as_u64()
                            .map(|n| n as u32)
                            .unwrap_or(p.text))),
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
        ];
        out
    }
    pub(super) fn provider_card_settings(&self, id: &str, cx: &Context<Self>) -> Vec<AnyElement> {
        let spec = provider_card::spec(id).unwrap();
        let p = self.palette();
        let service = self.provider_cards.services.get(id);
        let mut out = self.provider_card_header(id, cx);
        let status = service
            .map(|row| row.probe.status.clone())
            .unwrap_or_default();
        let checking_key = format!("settings.{id}.checking");
        let checking = self.t(if self.dictionaries.contains_key(&checking_key) {
            &checking_key
        } else {
            "settings.key.checking"
        });
        let status_color = if status.is_empty() || status == checking {
            p.muted
        } else if self.prefs.theme == "basalt" {
            0xd93a5b
        } else if p.background < 0x808080 {
            0xff7369
        } else {
            0xd63028
        };
        if id == "custom" {
            out.push(
                self.card_row(
                    self.t("settings.custom.address"),
                    self.card_hint(self.t("settings.custom.address.hint")),
                    div()
                        .flex()
                        .flex_col()
                        .gap(design(6.))
                        .child(self.card_field("base_url", cx))
                        .child(
                            div()
                                .id("provider-card-address-status")
                                .role(Role::Status)
                                .text_size(design(12.))
                                .text_color(rgb(status_color))
                                .child(status.clone()),
                        )
                        .into_any_element(),
                ),
            );
        }
        let hint = self.card_key_hint(id, &spec);
        let field = if id == "local" { "base_url" } else { "api_key" };
        let mut controls = div()
            .flex()
            .flex_col()
            .gap(design(6.))
            .child(self.card_field(field, cx));
        if id == "local" {
            controls = controls.child(div().flex().gap(design(6.)).children(
                provider_card::PRESETS.map(|(label, address)| {
                    let address = address.to_owned();
                    div()
                        .id(SharedString::from(format!("preset-{label}")))
                        .role(Role::Button)
                        .h(design(28.))
                        .px(design(12.))
                        .rounded_full()
                        .bg(rgb(p.raised))
                        .border(design(1.))
                        .border_color(rgb(p.border))
                        .flex()
                        .items_center()
                        .text_size(design(12.5))
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(rgb(p.text))
                        .cursor_pointer()
                        .child(label)
                        .on_click(cx.listener(move |this, _, window, cx| {
                            this.command(Command::ProviderPreset(address.clone()), window, cx)
                        }))
                        .into_any_element()
                }),
            ));
        }
        if id != "custom" {
            controls = controls.child(
                div()
                    .id("provider-card-key-status")
                    .role(Role::Status)
                    .text_size(design(12.))
                    .text_color(rgb(status_color))
                    .child(status),
            );
        }
        out.push(self.card_row(
            self.t(&format!("settings.{id}.key")),
            hint,
            controls.into_any_element(),
        ));
        for (field, property) in [
            ("provider_model", "models"),
            ("provider_context", "context"),
        ] {
            if property == "models" && spec["models"].is_null()
                || property == "context" && spec["context"] != true
            {
                continue;
            }
            out.push(self.card_row(
                self.t(&format!("settings.{id}.{property}")),
                self.card_hint(self.t(&format!("settings.{id}.{property}.hint"))),
                self.card_field(field, cx),
            ));
        }
        out
    }
    pub(super) fn provider_preset(&mut self, address: String, cx: &mut Context<Self>) {
        if self.provider_page.as_deref() != Some("local") {
            return;
        }
        self.inputs["base_url"].update(cx, |input, cx| input.set_external_text(address, cx));
        self.provider_card_changed("base_url", cx);
    }
    pub(super) fn provider_context_blur(&mut self, cx: &mut Context<Self>) {
        let Some(id) = self
            .provider_page
            .clone()
            .filter(|id| matches!(id.as_str(), "local" | "custom" | "basalt"))
        else {
            return;
        };
        if provider_card::context_warning(&self.input_text("provider_context", cx)) {
            let text = self.t("settings.window.least").replace("{need}", "107,000");
            self.provider_cards
                .services
                .entry(id)
                .or_default()
                .probe
                .status = text;
            cx.notify();
        }
    }
}
