use super::*;
use scoria::model_catalog;
use std::collections::BTreeSet;

pub(super) struct ModelUi {
    sections: Vec<Value>,
    rows: Vec<PickerRow>,
    opened: BTreeSet<String>,
    list: ListState,
    typed: String,
    typed_at: std::time::Instant,
    pending: Option<Value>,
    fixture: bool,
    isolated: bool,
    ready: bool,
    loading: bool,
    credential_error: String,
    pub(super) edited: Arc<Mutex<BTreeSet<String>>>,
    pub(super) configured: Arc<Mutex<BTreeSet<String>>>,
    pub(super) manual: Arc<Mutex<Value>>,
    pub(super) catalogues: Arc<Mutex<BTreeMap<String, u64>>>,
    manual_error: String,
    fresh: BTreeMap<String, std::time::Instant>,
    refreshing: BTreeSet<String>,
}
impl ModelUi {
    pub(super) fn new(profile: &std::path::Path, fixture: bool, isolated: bool) -> Self {
        let configured = ["local", "basalt", "custom"]
            .into_iter()
            .filter(|id| profile.join(format!("store/providers/{id}.json")).is_file())
            .map(str::to_owned)
            .collect();
        let (manual, manual_error) =
            match Store::new(profile.join("store")).read("native-provider-hand") {
                Ok(None) => (json!({}), String::new()),
                Ok(Some(value)) if value.is_object() => (value, String::new()),
                Ok(Some(_)) => (
                    json!({}),
                    "Manual provider settings are not an object; the file was preserved.".into(),
                ),
                Err(error) => (json!({}), error.to_string()),
            };
        Self {
            sections: Vec::new(),
            rows: Vec::new(),
            opened: BTreeSet::new(),
            list: ListState::new(0, ListAlignment::Top, px(180.)),
            typed: String::new(),
            typed_at: std::time::Instant::now(),
            pending: None,
            fixture,
            isolated,
            ready: fixture || cfg!(test),
            loading: false,
            credential_error: String::new(),
            edited: Default::default(),
            configured: Arc::new(Mutex::new(configured)),
            manual: Arc::new(Mutex::new(manual)),
            catalogues: Default::default(),
            manual_error,
            fresh: BTreeMap::new(),
            refreshing: BTreeSet::new(),
        }
    }
}
struct PickerRow {
    key: String,
    label: String,
    model: Option<Value>,
    company: Option<String>,
    parent: Option<String>,
    focus: Option<FocusHandle>,
}
impl Scoria {
    pub(super) fn rescale_picker(&mut self) {
        if !self.model_picker.rows.is_empty() {
            self.model_picker.list.reset_with_uniform_height(
                self.model_picker.rows.len(),
                px(68. * self.size_state.zoom),
            );
        }
    }
    pub(super) fn begin_catalogue(
        generations: &Arc<Mutex<BTreeMap<String, u64>>>,
        id: &str,
    ) -> u64 {
        let mut generations = generations
            .lock()
            .unwrap_or_else(|error| error.into_inner());
        let next = generations.entry(id.into()).or_default();
        *next = next.wrapping_add(1);
        *next
    }
    pub(super) fn catalogue_current(
        generations: &Arc<Mutex<BTreeMap<String, u64>>>,
        id: &str,
        generation: u64,
    ) -> bool {
        generations
            .lock()
            .is_ok_and(|generations| generations.get(id) == Some(&generation))
    }
    pub(super) fn model_credentials_ready(&self) -> bool {
        self.model_picker.ready
    }
    pub(super) fn save_model_credential(
        &mut self,
        id: String,
        key: String,
        cx: &mut Context<Self>,
    ) {
        let gate = opencode_panel::save_gate(&self.profile, &id);
        let revision = gate.revision.fetch_add(1, Ordering::AcqRel).wrapping_add(1);
        let worker = gate.clone();
        cx.spawn(async move|this,cx|{
            let worker_id=id.clone();let result=cx.background_executor().spawn(async move{
                let _write=worker.write.lock().map_err(|_|"Credential writer lock poisoned".to_owned())?;
                if worker.revision.load(Ordering::Acquire)!=revision{return Ok(());}
                providers::credential_set(&worker_id,&key).map_err(|error|error.to_string())
            }).await;
            let _=this.update(cx,|this,cx|{
                if gate.revision.load(Ordering::Acquire)!=revision{return;}
                match result{Err(error)=>this.status=format!("Credential storage failed: {error}. The key is only available for this session."),Ok(())if this.provider_page.as_deref()==Some(&id)&&this.status=="Provider saved. Saving credentials…"=>this.status="Provider saved. Credentials are stored in the system keychain.".into(),_=>{}}
                cx.notify();
            });
        }).detach();
    }
    pub(super) fn refresh_picker_catalogues(&mut self, cx: &mut Context<Self>) {
        if self.model_picker.fixture || self.model_picker.isolated || cfg!(test) {
            return;
        }
        let configs = self
            .shared_providers
            .lock()
            .map(|configs| configs.values().cloned().collect::<Vec<_>>())
            .unwrap_or_default();
        for config in configs {
            let id = config.id.clone();
            if !self.model_provider_connected(&id)
                || self.model_picker.refreshing.contains(&id)
                || self
                    .model_picker
                    .fresh
                    .get(&id)
                    .is_some_and(|at| at.elapsed() < Duration::from_secs(600))
            {
                continue;
            }
            self.model_picker
                .fresh
                .insert(id.clone(), std::time::Instant::now());
            match id.as_str() {
                "chatgpt" => {
                    self.auth_command(auth_panel::AuthCommand::Models, cx);
                    continue;
                }
                "copilot" => {
                    self.copilot_command(copilot_panel::CopilotCommand::Models, cx);
                    continue;
                }
                "antigravity" => {
                    self.antigravity_command(antigravity_panel::AntigravityCommand::Models, cx);
                    continue;
                }
                _ => {}
            }
            self.model_picker.refreshing.insert(id.clone());
            let generations = self.model_picker.catalogues.clone();
            let generation = Self::begin_catalogue(&generations, &id);
            let epoch = usage_panel::credential_epoch();
            let guard = config.clone();
            cx.spawn(async move |this, cx| {
                let result = cx
                    .background_executor()
                    .spawn(async move {
                        providers::models(&config).map_err(|error| {
                            (
                                error.to_string(),
                                scoria::provider_catalog::CatalogueError::from_error(&error),
                            )
                        })
                    })
                    .await;
                let _ = this.update(cx, |this, cx| {
                    this.model_picker.refreshing.remove(&id);
                    let current = this
                        .shared_providers
                        .lock()
                        .ok()
                        .and_then(|configs| configs.get(&id).cloned());
                    if !Self::catalogue_current(&generations, &id, generation)
                        || usage_panel::credential_epoch() != epoch
                        || !current.is_some_and(|config| {
                            config.api_key == guard.api_key
                                && config.base_url == guard.base_url
                                && config.kind == guard.kind
                        })
                    {
                        this.model_picker.fresh.remove(&id);
                        return;
                    }
                    match result {
                        Ok(models) => {
                            this.replace_model_catalogue(&id, models);
                            this.provider_card_catalogue_checked(&id);
                            this.sync_picker_sections(cx);
                        }
                        Err((error, problem)) => {
                            this.status = error;
                            this.provider_card_catalogue_failed(&id, &problem);
                        }
                    }
                    cx.notify();
                });
            })
            .detach();
        }
    }
    pub(super) fn sync_picker_sections(&mut self, cx: &mut Context<Self>) {
        if self.overlay.as_deref() != Some("models") {
            return;
        }
        let chosen = self
            .resolved_model()
            .and_then(|model| model["id"].as_str().map(str::to_owned))
            .unwrap_or_default();
        match model_catalog::groups(
            &self.offered_models(),
            &chosen,
            &model_catalog::default_locale(),
        ) {
            Ok(sections) => {
                self.model_picker.sections = sections.as_array().cloned().unwrap_or_default();
                self.rebuild_picker_rows(cx);
            }
            Err(error) => self.status = error.to_string(),
        }
    }
    pub(super) fn request_model_switch(&mut self, id: &str, cx: &mut Context<Self>) {
        if self.busy
            || self.read_only
            || self.routine_worker
            || self.quick.deleting
            || self.protection_changing.load(Ordering::Acquire)
        {
            self.status = "Finish the current work before changing models.".into();
            return;
        }
        if self.active.as_ref().is_some_and(|id| {
            self.library
                .chats
                .iter()
                .any(|chat| &chat.id == id && chat.extra.contains_key("lock"))
                && !self.unlocked.contains_key(id)
        }) {
            self.status = "Unlock this chat before changing models.".into();
            return;
        }
        let models = self.offered_models();
        let Some(next) = models.iter().find(|model| model["id"] == id).cloned() else {
            self.status = "This model is no longer available.".into();
            return;
        };
        if self.resolved_model().is_some_and(|model| model["id"] == id) {
            self.overlay = None;
            return;
        }
        if model_catalog::has_history(&self.conversation.messages) {
            self.model_picker.pending = Some(next);
            self.overlay = Some("model-confirm".into());
        } else {
            let from = self
                .resolved_model()
                .and_then(|model| model["id"].as_str().map(str::to_owned))
                .unwrap_or_else(|| self.pane_model.clone());
            self.commit_model_choice(&next);
            self.start_model_rules(&from, &next, cx);
        }
        cx.notify();
    }
    fn commit_model_choice(&mut self, model: &Value) {
        if let Err(error) = self.commit_model_choice_checked(model) {
            self.status = error.to_string();
        }
    }
    fn commit_model_choice_checked(&mut self, model: &Value) -> anyhow::Result<()> {
        self.pane_model = model["id"].as_str().unwrap_or("").into();
        self.pane_provider = model["provider"].as_str().unwrap_or("").into();
        self.prefs.model = self.pane_model.clone();
        self.prefs.provider = self.pane_provider.clone();
        self.normalize_model_options();
        self.prefs.effort = self.pane_effort.clone();
        self.prefs
            .extra
            .insert("speed".into(), json!(self.pane_speed));
        self.persist_checked()?;
        self.save_preferences();
        self.overlay = None;
        self.model_picker.pending = None;
        Ok(())
    }
    pub(super) fn confirm_model_switch(&mut self, cx: &mut Context<Self>) {
        if self.busy || self.read_only || self.overlay.as_deref() != Some("model-confirm") {
            return;
        }
        let Some(next) = self.model_picker.pending.clone() else {
            return;
        };
        let models = self.offered_models();
        if !models.iter().any(|model| model["id"] == next["id"]) {
            self.status = "This model is no longer available.".into();
            return;
        }
        let Some(current) = self.resolved_model() else {
            self.status = "Choose a connected model before compacting.".into();
            return;
        };
        let writer = model_catalog::summarizer(
            &models,
            current["id"].as_str().unwrap_or(""),
            next["id"].as_str().unwrap_or(""),
        );
        let previous = current["id"].as_str().unwrap_or_default().to_owned();
        let Some(model) = models.iter().find(|model| model["id"] == writer).cloned() else {
            return;
        };
        let Some(mut config) = self.shared_providers.lock().ok().and_then(|configs| {
            configs
                .get(model["provider"].as_str().unwrap_or(""))
                .cloned()
        }) else {
            self.status = "Provider settings are unavailable.".into();
            return;
        };
        config.model = model["api"]
            .as_str()
            .or_else(|| model["id"].as_str())
            .unwrap_or("")
            .into();
        if config.id == "fixture" {
            self.status = "Visual fixtures do not make provider requests.".into();
            return;
        }
        if let Err(error) =
            scoria::message_edit::ensure_api_key(&config.id, &config.kind, &config.api_key)
        {
            self.status = error.to_string();
            return;
        }
        let window = model_catalog::window_tokens(&models, &writer);
        let output = model["output"].as_u64().unwrap_or(8000);
        let ghost = match self.economy_values() {
            Ok((_, _, ghost)) => ghost,
            Err(error) => {
                self.status = error.to_string();
                return;
            }
        };
        let messages = self.conversation.messages.clone();
        let snapshot = messages.clone();
        let active = self.active.clone();
        let auth = self.auth.service.clone();
        self.cancel = Arc::new(AtomicBool::new(false));
        let cancel = self.cancel.clone();
        let owner = cancel.clone();
        let rules = match self.compaction_rules(cancel.clone(), cx) {
            Ok(rules) => rules.with_model(writer.clone()),
            Err(error) => {
                self.status = error.to_string();
                return;
            }
        };
        let options = providers::CompletionOptions {
            session: self.active.clone().unwrap_or_default(),
            route: model.get("route").cloned(),
            usage: Some(scoria::usage::Usage(self.store.clone())),
            usage_name: model["name"].as_str().map(str::to_owned),
            effort: Some(self.pane_effort.clone()),
            vision: model["vision"].as_bool(),
            thinking: model["thinking"].as_str().map(str::to_owned),
            output_limit: model["output"]
                .as_u64()
                .and_then(|value| u32::try_from(value).ok()),
            ..Default::default()
        };
        self.busy = true;
        self.overlay = None;
        self.status = "Compacting conversation…".into();
        let requested = next.clone();
        cx.spawn(async move |this, cx| {
            let result = cx
                .background_executor()
                .spawn(async move {
                    rules.summarize(
                        config, messages, window, output, ghost, options, auth, "manual",
                    )
                })
                .await;
            let _ = this.update(cx, |this, cx| {
                if !this.compaction_owner(&active, &owner) {
                    owner.store(true, Ordering::Release);
                    if Arc::ptr_eq(&this.cancel, &owner) {
                        this.busy = false;
                    }
                    return;
                }
                this.busy = false;
                match result {
                    Ok(prepared)
                        if !owner.load(Ordering::Acquire)
                            && this.conversation.messages == snapshot =>
                    {
                        this.status.clear();
                        this.compaction_activity(prepared.activity.as_ref());
                        let before = this.conversation.clone();
                        let current = before.messages.clone();
                        let old = (
                            this.pane_model.clone(),
                            this.pane_provider.clone(),
                            this.pane_effort.clone(),
                            this.pane_speed.clone(),
                            this.prefs.model.clone(),
                            this.prefs.provider.clone(),
                            this.prefs.effort.clone(),
                            this.prefs.extra.get("speed").cloned(),
                        );
                        let mut changed = false;
                        if let Err(error) = prepared.commit(&current, |messages| {
                            changed = true;
                            this.conversation.messages = messages;
                            this.conversation.tokens = scoria::compaction::estimate(
                                &scoria::compaction::history(&this.conversation.messages),
                            );
                            this.commit_model_choice_checked(&next)
                        }) {
                            this.conversation = before;
                            (
                                this.pane_model,
                                this.pane_provider,
                                this.pane_effort,
                                this.pane_speed,
                                this.prefs.model,
                                this.prefs.provider,
                                this.prefs.effort,
                            ) = (old.0, old.1, old.2, old.3, old.4, old.5, old.6);
                            if let Some(speed) = old.7 {
                                this.prefs.extra.insert("speed".into(), speed);
                            } else {
                                this.prefs.extra.retain(|key, _| key != "speed");
                            }
                            this.status = error.to_string();
                            if changed && let Err(rollback) = this.persist_checked() {
                                this.status.push_str(&format!(
                                    " Restoring the previous model also failed: {rollback}"
                                ));
                            }
                        }
                    }
                    Ok(_) => {
                        this.status =
                            "Model change cancelled. The conversation was preserved.".into()
                    }
                    Err(error) => this.status = error.to_string(),
                }
                this.model_picker.pending = None;
                cx.notify();
            });
        })
        .detach();
        self.start_model_rules(&previous, &requested, cx);
    }
    pub(super) fn model_confirm_view(&self, cx: &Context<Self>) -> AnyElement {
        let p = self.palette();
        let next = self.model_picker.pending.as_ref();
        let name = next.and_then(|model| model["name"].as_str()).unwrap_or("");
        let models = self.offered_models();
        let current = self.resolved_model();
        let writer = current
            .as_ref()
            .map(|current| {
                model_catalog::summarizer(
                    &models,
                    current["id"].as_str().unwrap_or(""),
                    next.and_then(|next| next["id"].as_str()).unwrap_or(""),
                )
            })
            .unwrap_or_default();
        let from = models
            .iter()
            .find(|model| model["id"] == writer)
            .and_then(|model| model["name"].as_str())
            .unwrap_or("");
        let same = next.is_some_and(|next| next["id"] == writer);
        let description = self
            .t(if same {
                "model.confirm.self"
            } else {
                "model.confirm.text"
            })
            .replace("{from}", from)
            .replace("{to}", name);
        div()
            .absolute()
            .inset_0()
            .occlude()
            .bg(rgba(0x00000088))
            .flex()
            .items_center()
            .justify_center()
            .child(
                div()
                    .w(design(520.))
                    .p(design(28.))
                    .rounded(design(20.))
                    .bg(rgb(p.surface))
                    .text_color(rgb(p.text))
                    .flex()
                    .flex_col()
                    .gap(design(20.))
                    .child(
                        div()
                            .text_size(design(24.))
                            .child(self.t("model.confirm.title").replace("{name}", name)),
                    )
                    .child(description)
                    .child(
                        div()
                            .flex()
                            .gap(design(12.))
                            .justify_end()
                            .child(self.button(
                                "cancel-model-switch",
                                self.t("model.confirm.cancel"),
                                Command::Close,
                                cx,
                            ))
                            .child(self.button(
                                "confirm-model-switch",
                                self.t("model.confirm.ok"),
                                Command::AcceptModelSwitch,
                                cx,
                            )),
                    ),
            )
            .into_any_element()
    }
    pub(super) fn open_model_picker(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let models = self.offered_models();
        let chosen = self
            .resolved_model()
            .and_then(|model| model["id"].as_str().map(str::to_owned))
            .unwrap_or_default();
        match model_catalog::groups(&models, &chosen, &model_catalog::default_locale()) {
            Ok(sections) => {
                self.model_picker.sections = sections.as_array().cloned().unwrap_or_default()
            }
            Err(error) => {
                self.status = error.to_string();
                return;
            }
        }
        self.model_picker.opened = self
            .model_picker
            .sections
            .iter()
            .flat_map(|section| section["companies"].as_array().into_iter().flatten())
            .filter(|company| company["open"] == true)
            .filter_map(|company| company["key"].as_str().map(str::to_owned))
            .collect();
        self.model_picker.typed.clear();
        self.overlay = Some("models".into());
        self.rebuild_picker_rows(cx);
        let index = self
            .model_picker
            .rows
            .iter()
            .position(|row| row.key == chosen)
            .or_else(|| {
                self.model_picker
                    .rows
                    .iter()
                    .position(|row| row.focus.is_some())
            });
        if let Some(index) = index {
            self.focus_picker_row(index, window, cx);
        }
        cx.notify();
        self.refresh_picker_catalogues(cx);
    }
    fn rebuild_picker_rows(&mut self, cx: &mut Context<Self>) {
        let old = self
            .model_picker
            .rows
            .iter()
            .filter_map(|row| row.focus.clone().map(|focus| (row.key.clone(), focus)))
            .collect::<BTreeMap<_, _>>();
        let mut rows = Vec::new();
        for section in &self.model_picker.sections {
            if let Some(label) = section["label"].as_str().filter(|label| !label.is_empty()) {
                rows.push(PickerRow {
                    key: format!("provider:{}", section["provider"]),
                    label: label.into(),
                    model: None,
                    company: None,
                    parent: None,
                    focus: None,
                });
            }
            for company in section["companies"].as_array().into_iter().flatten() {
                let key = company["key"].as_str().unwrap_or("").to_owned();
                let count = company["models"].as_array().map_or(0, Vec::len);
                rows.push(PickerRow {
                    key: key.clone(),
                    label: company["name"].as_str().unwrap_or("").into(),
                    model: Some(json!({"count":count})),
                    company: Some(key.clone()),
                    parent: None,
                    focus: Some(cx.focus_handle()),
                });
                if self.model_picker.opened.contains(&key) {
                    for model in company["models"].as_array().into_iter().flatten() {
                        rows.push(Self::picker_model_row(model, Some(key.clone()), cx));
                    }
                }
            }
            for model in section["models"].as_array().into_iter().flatten() {
                rows.push(Self::picker_model_row(model, None, cx));
            }
        }
        for row in &mut rows {
            if let Some(focus) = old.get(&row.key) {
                row.focus = Some(focus.clone());
            }
        }
        // Seed unmeasured rows so keyboard jumps can reveal off-screen rows
        // before their first layout; actual provider-header heights replace it.
        self.model_picker.list.reset_with_uniform_height(
            rows.len(),
            px(68.
                * if self.size_state.zoom > 0. {
                    self.size_state.zoom
                } else {
                    1.
                }),
        );
        self.model_picker.rows = rows;
    }
    fn picker_model_row(
        model: &Value,
        parent: Option<String>,
        cx: &mut Context<Self>,
    ) -> PickerRow {
        PickerRow {
            key: model["id"].as_str().unwrap_or("").into(),
            label: model["name"]
                .as_str()
                .or_else(|| model["id"].as_str())
                .unwrap_or("")
                .into(),
            model: Some(model.clone()),
            company: None,
            parent,
            focus: Some(cx.focus_handle()),
        }
    }
    fn focus_picker_row(&self, index: usize, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(focus) = self
            .model_picker
            .rows
            .get(index)
            .and_then(|row| row.focus.as_ref())
        {
            window.focus(focus, cx);
            self.model_picker.list.scroll_to_reveal_item(index);
            cx.notify();
        }
    }
    pub(super) fn step_picker(&mut self, back: bool, window: &mut Window, cx: &mut Context<Self>) {
        let visible = self
            .model_picker
            .rows
            .iter()
            .enumerate()
            .filter(|(_, row)| row.focus.is_some())
            .map(|(index, _)| index)
            .collect::<Vec<_>>();
        if visible.is_empty() {
            return;
        }
        let active = visible.iter().position(|index| {
            self.model_picker.rows[*index]
                .focus
                .as_ref()
                .is_some_and(|focus| focus.is_focused(window))
        });
        let next = match active {
            Some(index) if back => (index + visible.len() - 1) % visible.len(),
            Some(index) => (index + 1) % visible.len(),
            None if back => visible.len() - 1,
            None => 0,
        };
        self.focus_picker_row(visible[next], window, cx);
    }
    fn toggle_picker_company(&mut self, key: &str, window: &mut Window, cx: &mut Context<Self>) {
        if !self.model_picker.opened.remove(key) {
            self.model_picker.opened.insert(key.into());
        }
        self.rebuild_picker_rows(cx);
        if let Some(index) = self.model_picker.rows.iter().position(|row| row.key == key) {
            self.focus_picker_row(index, window, cx);
        }
        cx.notify();
    }
    fn picker_key(&mut self, event: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        let key = event.keystroke.key.as_str();
        let active = self.model_picker.rows.iter().position(|row| {
            row.focus
                .as_ref()
                .is_some_and(|focus| focus.is_focused(window))
        });
        match key {
            "up" => self.step_picker(true, window, cx),
            "down" => self.step_picker(false, window, cx),
            "home" | "end" => {
                let found = if key == "home" {
                    self.model_picker
                        .rows
                        .iter()
                        .position(|row| row.focus.is_some())
                } else {
                    self.model_picker
                        .rows
                        .iter()
                        .rposition(|row| row.focus.is_some())
                };
                if let Some(index) = found {
                    self.focus_picker_row(index, window, cx);
                }
            }
            "right" | "left" => {
                if let Some(index) = active {
                    let row = &self.model_picker.rows[index];
                    let target = if key == "right" {
                        row.company
                            .clone()
                            .filter(|key| !self.model_picker.opened.contains(key))
                    } else {
                        row.parent.clone().or_else(|| {
                            row.company
                                .clone()
                                .filter(|key| self.model_picker.opened.contains(key))
                        })
                    };
                    if let Some(target) = target {
                        self.toggle_picker_company(&target, window, cx);
                    }
                }
            }
            _ => {
                if event.keystroke.modifiers.control
                    || event.keystroke.modifiers.platform
                    || event.keystroke.modifiers.alt
                {
                    return;
                }
                let Some(text) = event.keystroke.key_char.as_deref().filter(|text| {
                    text.chars().count() == 1 && text.chars().all(|c| !c.is_control())
                }) else {
                    return;
                };
                if text == " " && self.model_picker.typed_at.elapsed() > Duration::from_millis(800)
                {
                    return;
                }
                if self.model_picker.typed_at.elapsed() > Duration::from_millis(800) {
                    self.model_picker.typed.clear();
                }
                self.model_picker.typed_at = std::time::Instant::now();
                self.model_picker.typed.push_str(&text.to_lowercase());
                let word = &self.model_picker.typed;
                let found = self
                    .model_picker
                    .rows
                    .iter()
                    .enumerate()
                    .cycle()
                    .skip(active.unwrap_or(0) + 1)
                    .take(self.model_picker.rows.len())
                    .find(|(_, row)| {
                        row.focus.is_some() && row.label.to_lowercase().starts_with(word)
                    })
                    .map(|(index, _)| index);
                if let Some(index) = found {
                    self.focus_picker_row(index, window, cx);
                } else {
                    let hidden = self
                        .model_picker
                        .sections
                        .iter()
                        .flat_map(|section| section["companies"].as_array().into_iter().flatten())
                        .filter(|company| {
                            !self
                                .model_picker
                                .opened
                                .contains(company["key"].as_str().unwrap_or(""))
                        })
                        .find_map(|company| {
                            company["models"]
                                .as_array()
                                .into_iter()
                                .flatten()
                                .find(|model| {
                                    model["name"]
                                        .as_str()
                                        .unwrap_or("")
                                        .to_lowercase()
                                        .starts_with(word)
                                })
                                .map(|model| {
                                    (
                                        company["key"].as_str().unwrap_or("").to_owned(),
                                        model["id"].as_str().unwrap_or("").to_owned(),
                                    )
                                })
                        });
                    if let Some((company, id)) = hidden {
                        self.model_picker.opened.insert(company);
                        self.rebuild_picker_rows(cx);
                        if let Some(index) =
                            self.model_picker.rows.iter().position(|row| row.key == id)
                        {
                            self.focus_picker_row(index, window, cx);
                        }
                    }
                }
            }
        }
        window.prevent_default();
        cx.stop_propagation();
    }
    fn picker_row_view(&self, index: usize, cx: &Context<Self>) -> AnyElement {
        let Some(row) = self.model_picker.rows.get(index) else {
            return div().into_any_element();
        };
        let p = self.palette();
        let Some(focus) = row.focus.clone() else {
            return div()
                .h(design(30.))
                .px(design(24.))
                .text_size(design(12.))
                .text_color(rgb(p.muted))
                .child(row.label.clone())
                .into_any_element();
        };
        let model = row.model.as_ref().unwrap();
        let key = row.key.clone();
        let company = row.company.clone();
        let meta = if company.is_some() {
            self.t(if model["count"] == 1 {
                "model.count.one"
            } else {
                "model.count"
            })
            .replace("{count}", &model["count"].to_string())
        } else {
            let context = model_catalog::window_tokens(std::slice::from_ref(model), &key);
            let context = self
                .t("model.context")
                .replace("{size}", &model_catalog::size(context as f64));
            let vision = self.t(if model["vision"] == true {
                "model.vision"
            } else {
                "model.text"
            });
            format!(
                "{context} · {vision}{}",
                if model["tools"] == false {
                    format!(" · {}", self.t("model.plain"))
                } else {
                    String::new()
                }
            )
        };
        let selected = self
            .resolved_model()
            .is_some_and(|model| model["id"] == key);
        div()
            .id(SharedString::from(format!("picker-row-{key}")))
            .track_focus(&focus)
            .tab_stop(true)
            .role(if company.is_some() {
                Role::Button
            } else {
                Role::ListBoxOption
            })
            .aria_label(format!("{}, {meta}", row.label))
            .aria_selected(selected)
            .when(row.company.is_some(), |element| {
                element.aria_expanded(
                    row.company
                        .as_ref()
                        .is_some_and(|key| self.model_picker.opened.contains(key)),
                )
            })
            .h(design(68.))
            .w_full()
            .pl(design(if row.parent.is_some() { 44. } else { 24. }))
            .pr(design(24.))
            .flex()
            .items_center()
            .justify_between()
            .rounded(design(10.))
            .cursor_pointer()
            .focus(|style| style.bg(rgb(p.border)))
            .hover(|style| style.bg(rgb(p.border)))
            .text_color(rgb(if selected { p.accent } else { p.text }))
            .on_click(cx.listener(move |this, _, window, cx| {
                window.focus(&focus, cx);
                if let Some(company) = &company {
                    this.toggle_picker_company(company, window, cx);
                } else {
                    this.command(Command::SelectModel(key.clone()), window, cx);
                }
            }))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(design(4.))
                    .child(div().text_size(design(22.)).child(row.label.clone()))
                    .child(
                        div()
                            .text_size(design(12.))
                            .text_color(rgb(p.muted))
                            .child(meta),
                    ),
            )
            .child(
                if row
                    .company
                    .as_ref()
                    .is_some_and(|key| self.model_picker.opened.contains(key))
                {
                    svg()
                        .path("chevron-down.svg")
                        .size(design(14.))
                        .text_color(rgb(p.muted))
                        .into_any_element()
                } else if row.company.is_some() {
                    svg()
                        .path("chevron-right.svg")
                        .size(design(14.))
                        .text_color(rgb(p.muted))
                        .into_any_element()
                } else if selected {
                    svg()
                        .path("check.svg")
                        .size(design(14.))
                        .text_color(rgb(p.accent))
                        .into_any_element()
                } else {
                    div().into_any_element()
                },
            )
            .into_any_element()
    }
    pub(super) fn model_picker_view(&self, cx: &Context<Self>) -> AnyElement {
        let p = self.palette();
        let weak = cx.entity().downgrade();
        div()
            .absolute()
            .inset_0()
            .bg(rgba(if p.background < 0x808080 {
                0x101113e8
            } else {
                0xf5f5f5ed
            }))
            .occlude()
            .flex()
            .items_center()
            .justify_center()
            .on_key_down(cx.listener(Self::picker_key))
            .child(
                div()
                    .w(design(600.))
                    .max_w(relative(0.95))
                    .h(relative(0.8))
                    .max_h(design(600.))
                    .flex()
                    .flex_col()
                    .gap(design(12.))
                    .child(if self.model_picker.rows.is_empty() {
                        div()
                            .p(design(24.))
                            .text_color(rgb(p.muted))
                            .child("Connect a provider and check its models in Settings.")
                            .into_any_element()
                    } else {
                        list(self.model_picker.list.clone(), move |index, _, cx| {
                            weak.update(cx, |this, cx| this.picker_row_view(index, cx))
                                .unwrap_or_else(|_| div().into_any_element())
                        })
                        .flex_1()
                        .min_h_0()
                        .w_full()
                        .into_any_element()
                    })
                    .child(div().px(design(24.)).child(self.button(
                        "model-settings",
                        self.t("settings.providers"),
                        Command::Settings("providers".into()),
                        cx,
                    ))),
            )
            .into_any_element()
    }
    pub(super) fn manual_context(&self, id: &str) -> String {
        self.model_picker
            .manual
            .lock()
            .ok()
            .and_then(|hand| hand[id]["context"].as_str().map(str::to_owned))
            .unwrap_or_default()
    }
    pub(super) fn manual_models(&self, id: &str) -> Option<String> {
        self.model_picker
            .manual
            .lock()
            .ok()
            .and_then(|hand| hand[id]["names"].as_str().map(str::to_owned))
    }
    pub(super) fn hand_rows(&self, id: &str, models: &[Value]) -> Vec<Value> {
        let hand = self
            .model_picker
            .manual
            .lock()
            .ok()
            .and_then(|map| map.get(id).cloned());
        let hand = hand.or_else(|| (id == "basalt").then(|| json!({"names":"","context":""})));
        let Some(hand) = hand.filter(|_| matches!(id, "local" | "basalt" | "custom")) else {
            return models.to_vec();
        };
        let mut listed = models
            .iter()
            .filter(|model| {
                model["nativeManualModel"] != true && model["nativeLegacyManual"] != true
            })
            .cloned()
            .collect::<Vec<_>>();
        for model in &mut listed {
            if let Some(original) = model.get("nativeAdvertisedContext").cloned() {
                if original.is_null() {
                    model.as_object_mut().unwrap().remove("context");
                } else {
                    model["context"] = original;
                }
            }
        }
        let input = model_catalog::hand(
            hand["names"].as_str().unwrap_or(""),
            hand["context"].as_str().unwrap_or(""),
        );
        let basalt = if id == "basalt" {
            self.basalt
                .info
                .pointer("/selected/maxContext")
                .and_then(Value::as_u64)
                .unwrap_or(0)
        } else {
            0
        };
        if basalt > 0 {
            for model in &mut listed {
                if model["context"] == 131072 {
                    model["context"] = json!(0);
                }
            }
        }
        let mut rows = model_catalog::by_hand(id, &listed, &input, basalt);
        for row in &mut rows {
            if let Some(original) = listed.iter().find(|model| model["api"] == row["api"]) {
                row["nativeAdvertisedContext"] = original["context"].clone();
            } else {
                row["nativeManualModel"] = json!(true);
            }
        }
        rows
    }
    pub(super) fn restore_manual_models(&mut self) {
        for id in ["local", "basalt", "custom"] {
            let own = self
                .models
                .iter()
                .filter(|model| model["provider"] == id)
                .cloned()
                .collect::<Vec<_>>();
            let rows = self.hand_rows(id, &own);
            self.models.retain(|model| model["provider"] != id);
            self.models.extend(rows);
        }
    }
    pub(super) fn replace_model_catalogue(&mut self, provider: &str, models: Vec<Value>) {
        let models = model_catalog::normalize(provider, models);
        let models = self.hand_rows(provider, &models);
        self.models.retain(|model| model["provider"] != provider);
        self.models.extend(models);
        self.publish_models();
    }
    pub(super) fn manual_model_changed(&mut self, cx: &mut Context<Self>) {
        if self.read_only {
            return;
        }
        let Some(id) = self
            .provider_page
            .clone()
            .filter(|id| matches!(id.as_str(), "local" | "basalt" | "custom"))
        else {
            return;
        };
        if !self.model_picker.manual_error.is_empty() {
            self.status = self.model_picker.manual_error.clone();
            return;
        }
        let names = self.input_text("provider_model", cx);
        let context = self.input_text("provider_context", cx);
        let result = (|| -> anyhow::Result<()> {
            let mut hand = self
                .model_picker
                .manual
                .lock()
                .map_err(|_| anyhow::anyhow!("Manual model settings lock poisoned"))?;
            let mut next = hand.clone();
            if next.get(&id).is_some_and(|row| !row.is_object()) {
                anyhow::bail!(
                    "Manual provider settings are not an object; the file was preserved."
                );
            }
            if !next[&id].is_object() {
                next[&id] = json!({});
            }
            next[&id]["names"] = json!(names);
            next[&id]["context"] = json!(context);
            self.store.write("native-provider-hand", &next)?;
            *hand = next;
            Ok(())
        })();
        if let Err(error) = result {
            self.status = error.to_string();
            return;
        }
        let own = self
            .models
            .iter()
            .filter(|model| model["provider"] == id)
            .cloned()
            .collect::<Vec<_>>();
        let rows = self.hand_rows(&id, &own);
        self.models.retain(|model| model["provider"] != id);
        self.models.extend(rows);
        self.publish_models();
        let parsed = model_catalog::hand(&names, &context);
        if !context.trim().is_empty() && parsed["context"] == 0 {
            self.status = self.t("settings.window.least").replace("{need}", "107,000");
        } else {
            self.status.clear();
        }
        cx.notify();
    }
    pub(super) fn mark_model_credential_changed(&mut self, id: &str) {
        if let Ok(mut edited) = self.model_picker.edited.lock() {
            edited.insert(id.into());
        }
    }
    pub(super) fn start_model_credentials(&mut self, cx: &mut Context<Self>) {
        if self.model_picker.ready || self.model_picker.loading {
            return;
        }
        self.model_picker.loading = true;
        let epoch = usage_panel::credential_epoch();
        let ids = self
            .providers
            .values()
            .filter(|config| {
                !matches!(
                    config.id.as_str(),
                    "chatgpt" | "antigravity" | "local" | "basalt" | "fixture"
                ) && !(config.id == "copilot" && config.kind != "copilot-token")
            })
            .map(|config| config.id.clone())
            .collect::<Vec<_>>();
        let edited = self.model_picker.edited.clone();
        cx.spawn(async move |this, cx| {
            let rows = cx
                .background_executor()
                .spawn(async move {
                    let mut rows = Vec::new();
                    for id in ids {
                        if usage_panel::credential_epoch() != epoch {
                            break;
                        }
                        if edited.lock().map_or(true, |edited| edited.contains(&id)) {
                            continue;
                        }
                        rows.push((
                            id.clone(),
                            providers::credential_get(&id).map_err(|error| error.to_string()),
                        ));
                    }
                    rows
                })
                .await;
            let _ = this.update(cx, |this, cx| {
                this.model_picker.loading = false;
                if usage_panel::credential_epoch() != epoch {
                    this.start_model_credentials(cx);
                    return;
                }
                let mut error = String::new();
                if let Ok(mut shared) = this.shared_providers.lock() {
                    for (id, result) in rows {
                        if this
                            .model_picker
                            .edited
                            .lock()
                            .map_or(true, |edited| edited.contains(&id))
                        {
                            continue;
                        }
                        match result {
                            Ok(Some(key)) => {
                                if let Some(config) = shared
                                    .get_mut(&id)
                                    .filter(|config| config.api_key.is_empty())
                                {
                                    config.api_key = key;
                                }
                            }
                            Ok(None) => {}
                            Err(message) => {
                                if error.is_empty() {
                                    error = message;
                                }
                            }
                        }
                    }
                    this.providers = shared.clone();
                }
                this.model_picker.ready = true;
                this.model_picker.credential_error = error;
                if let Some(id) = this
                    .provider_page
                    .clone()
                    .filter(|id| scoria::provider_card::managed(id))
                {
                    this.open_provider_card(&id, cx);
                }
                if this.provider_page.as_deref() == Some("copilot") {
                    this.open_copilot(cx);
                }
                this.normalize_model_options();
                this.sync_picker_sections(cx);
                if this.overlay.as_deref() == Some("models") {
                    this.refresh_picker_catalogues(cx);
                }
                cx.notify();
            });
        })
        .detach();
        // CLI status is a background-owned probe, never a read of CLI credential
        // files. Captures/tests require an explicit action against their fixture.
        if !self.model_picker.isolated && !cfg!(test) {
            if self
                .models
                .iter()
                .any(|model| model["provider"] == "chatgpt")
            {
                self.auth_command(auth_panel::AuthCommand::Status, cx);
            }
            if self
                .models
                .iter()
                .any(|model| model["provider"] == "copilot")
            {
                self.copilot_command(copilot_panel::CopilotCommand::Status, cx);
            }
            if self
                .models
                .iter()
                .any(|model| model["provider"] == "antigravity")
            {
                self.sync_antigravity(cx);
            }
        }
    }
    pub(super) fn model_provider_connected(&self, provider: &str) -> bool {
        if self.model_picker.fixture {
            return self
                .models
                .iter()
                .any(|model| model["provider"] == provider);
        }
        let configs = self.shared_providers.lock().ok();
        let config = configs.as_ref().and_then(|configs| configs.get(provider));
        match provider {
            "chatgpt" => self.auth.connected(),
            "copilot" => {
                self.copilot.connected() || config.is_some_and(|config| !config.api_key.is_empty())
            }
            "antigravity" => self.antigravity.connected(),
            "local" | "basalt" | "custom" => {
                config.is_some_and(|config| !config.base_url.trim().is_empty())
                    && self
                        .model_picker
                        .configured
                        .lock()
                        .is_ok_and(|configured| configured.contains(provider))
            }
            _ => config.is_some_and(|config| !config.api_key.is_empty()),
        }
    }
    pub(super) fn offered_models(&self) -> Vec<Value> {
        if self.model_picker.fixture {
            return self.models.clone();
        }
        model_catalog::collect(&self.models, |provider| {
            self.model_provider_connected(provider)
        })
    }
    pub(super) fn resolved_model(&self) -> Option<Value> {
        let models = self.offered_models();
        // Native pre-canonical records can additionally disambiguate an API name
        // with their explicit provider; imported Electron records use resolve().
        let explicit = self
            .active
            .as_ref()
            .and_then(|id| self.library.chats.iter().find(|chat| &chat.id == id))
            .and_then(|chat| chat.extra.get("nativeProvider"))
            .and_then(Value::as_str);
        model_catalog::resolve_saved(&models, &self.pane_model, &self.prefs.model, explicit)
            .cloned()
    }
    pub(super) fn chosen_model_name(&self) -> String {
        self.resolved_model()
            .and_then(|model| {
                model["name"]
                    .as_str()
                    .or_else(|| model["id"].as_str())
                    .map(str::to_owned)
            })
            .unwrap_or_else(|| self.t("model"))
    }
}
