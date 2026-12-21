use super::*;

impl Scoria {
    pub(super) fn reset_pane_settings(&mut self) {
        self.pane_model = self.prefs.model.clone();
        self.pane_provider = self.prefs.provider.clone();
        self.pane_effort = self.prefs.effort.clone();
        self.pane_mode = self.prefs.mode.clone();
        self.sync_permission_mode();
        self.pane_speed = self
            .prefs
            .extra
            .get("speed")
            .and_then(Value::as_str)
            .unwrap_or("standard")
            .to_owned();
    }

    pub(super) fn save_active_settings(&mut self) {
        if let Some(chat) = self
            .library
            .chats
            .iter_mut()
            .find(|c| Some(&c.id) == self.active.as_ref())
        {
            for (key, value) in [
                ("model", &self.pane_model),
                ("nativeProvider", &self.pane_provider),
                ("effort", &self.pane_effort),
                ("mode", &self.pane_mode),
                ("speed", &self.pane_speed),
            ] {
                chat.extra.insert(key.into(), json!(value));
            }
            chat.extra
                .insert("nativeBrowserSession".into(), json!(self.browser.session));
        }
    }

    pub(super) fn load_active_settings(&mut self) {
        self.reset_pane_settings();
        let session = self
            .active
            .as_ref()
            .and_then(|id| self.library.chats.iter().find(|c| &c.id == id))
            .and_then(|c| c.extra.get("nativeBrowserSession"))
            .and_then(Value::as_str)
            .map(str::to_owned)
            .unwrap_or_else(|| {
                self.active
                    .clone()
                    .unwrap_or_else(|| uuid::Uuid::new_v4().to_string())
            });
        self.browser.reset(session);
        if let Some(chat) = self
            .library
            .chats
            .iter()
            .find(|c| Some(&c.id) == self.active.as_ref())
        {
            if let Some(model) = chat.extra.get("model").and_then(Value::as_str) {
                self.pane_model = model.into();
                // An imported model must never silently use another provider's credentials.
                self.pane_provider = chat
                    .extra
                    .get("nativeProvider")
                    .and_then(Value::as_str)
                    .or_else(|| {
                        self.models
                            .iter()
                            .find(|m| m["id"] == model)
                            .and_then(|m| m["provider"].as_str())
                    })
                    .or_else(|| {
                        model
                            .split_once(':')
                            .map(|(provider, _)| provider)
                            .filter(|provider| self.providers.contains_key(*provider))
                    })
                    .unwrap_or_default()
                    .into();
            }
            if let Some(value) = chat.extra.get("effort").and_then(Value::as_str) {
                self.pane_effort = value.into();
            }
            if let Some(value) = chat.extra.get("mode").and_then(Value::as_str) {
                self.pane_mode = value.into();
            }
            if let Some(value) = chat.extra.get("speed").and_then(Value::as_str) {
                self.pane_speed = value.into();
            }
        }
        self.normalize_model_options();
        self.sync_permission_mode();
    }

    pub(super) fn start_store_refresh(&mut self, cx: &mut Context<Self>) {
        self.last_revision = self.store.revision();
        cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor()
                    .timer(Duration::from_millis(300))
                    .await;
                if this
                    .update(cx, |this, cx| {
                        if this.protection_changing.load(Ordering::Acquire) {
                            return;
                        }
                        let models = match this.shared_models.lock() {
                            Ok(models) if *models != this.models => Some(models.clone()),
                            _ => None,
                        };
                        if let Some(models) = models {
                            this.models = models;
                            this.normalize_model_options();
                            cx.notify();
                        }
                        if let Ok(providers) = this.shared_providers.lock()
                            && *providers != this.providers
                        {
                            this.providers = providers.clone();
                            cx.notify();
                        }
                        if this.view == "browser"
                            && !this.browser.busy
                            && this.browser.error.is_empty()
                        {
                            this.browser_command(browser_panel::BrowserCommand::Refresh, cx);
                        }
                        if this.store.revision() == this.last_revision {
                            return;
                        }
                        if let Err(error) = this.library.save(&this.store) {
                            this.status = error.to_string();
                        }
                        this.unlocked.retain(|id, _| {
                            this.library
                                .chats
                                .iter()
                                .any(|chat| &chat.id == id && chat.extra.contains_key("lock"))
                        });
                        if let Ok(Some(value)) = this.store.read("native-preferences") {
                            match serde_json::from_value::<Preferences>(value) {
                                Ok(prefs) => {
                                    if this.prefs.language != prefs.language {
                                        match scoria::localization::Localizer::new(&prefs.language)
                                        {
                                            Ok(locale) => {
                                                this.dictionaries = locale.merged_dictionary()
                                            }
                                            Err(error) => this.status = error.to_string(),
                                        }
                                    }
                                    this.preferences_baseline =
                                        serde_json::to_value(&prefs).unwrap_or_else(|_| json!({}));
                                    if this.prefs.instructions != prefs.instructions {
                                        this.inputs["instructions"].update(cx, |input, cx| {
                                            input.set_external_text(prefs.instructions.clone(), cx)
                                        });
                                    }
                                    this.prefs = prefs;
                                }
                                Err(error) => this.status = error.to_string(),
                            }
                        }
                        this.last_revision = this.store.revision();
                        this.refresh_user_context(cx);
                        this.refresh_backdrops();
                        cx.notify();
                    })
                    .is_err()
                {
                    break;
                }
            }
        })
        .detach();
    }

    pub(super) fn focus_other_pane(
        &mut self,
        id: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let in_split = self.split_open
            && self
                .split
                .as_ref()
                .is_some_and(|pane| pane.read(cx).active.as_deref() == Some(id));
        if in_split {
            self.mark_chat_unread(id, false);
            self.split_open = true;
            if let Some(pane) = &self.split {
                pane.update(cx, |pane, _| {
                    pane.view = pane.workspace_mode.state.mode.view().into();
                    pane.overlay = None;
                });
                window.focus(&pane.read(cx).composer.read(cx).focus_handle(cx), cx);
            }
            cx.notify();
            return true;
        }
        let in_parent = self
            .parent
            .as_ref()
            .and_then(WeakEntity::upgrade)
            .is_some_and(|parent| parent.read(cx).active.as_deref() == Some(id));
        if in_parent {
            self.mark_chat_unread(id, false);
            if let Some(parent) = self.parent.as_ref().and_then(WeakEntity::upgrade) {
                parent.update(cx, |parent, _| {
                    parent.view = parent.workspace_mode.state.mode.view().into();
                    parent.overlay = None;
                });
                window.focus(&parent.read(cx).composer.read(cx).focus_handle(cx), cx);
            }
            return true;
        }
        false
    }

    /// Create the secondary pane for the current workspace if it does not exist.
    pub(super) fn ensure_split_pane(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.split.is_some() {
            return;
        }
        self.persist();
        let profile = self.profile.clone();
        let pane = cx.new(|cx| Self::new(profile, None, None, false, window, cx));
        let parent = cx.entity().downgrade();
        pane.update(cx, |pane, _| {
            pane.scroll_memory = self.scroll_memory.clone();
            pane.store = self.store.clone();
            pane.library = self.library.clone();
            pane.prefs = self.prefs.clone();
            pane.preferences_baseline = self.preferences_baseline.clone();
            pane.workspace_mode.state =
                scoria::workspace_mode::Workspace::new(self.workspace_mode.state.mode);
            pane.view = pane.workspace_mode.state.mode.view().into();
            pane.reset_pane_settings();
            pane.providers = self.providers.clone();
            pane.shared_providers = self.shared_providers.clone();
            pane.shared_models = self.shared_models.clone();
            pane.models = self.models.clone();
            pane.browser.manager = self.browser.manager.clone();
            pane.mcp = self.mcp.peer();
            pane.skills.service = self.skills.service.clone();
            pane.auth.service = self.auth.service.clone();
            pane.user_context.service = self.user_context.service.clone();
            pane.user_context.files = self.user_context.files.clone();
            pane.user_context.thumbnails = self.user_context.thumbnails.clone();
            pane.user_context.instructions = self.user_context.instructions.clone();
            pane.backdrops.service = self.backdrops.service.clone();
            pane.awake.service = self.awake.service.clone();
            pane.notifications.service = self.notifications.service.clone();
            pane.notifications.native = self.notifications.native.clone();
            pane.notifications.owner = self.notifications.owner.clone();
            pane.quick.registry = self.quick.registry.clone();
            pane.refresh_backdrops();
            pane.protection_changing = self.protection_changing.clone();
            pane.routines.service = self.routines.service.clone();
            pane.routines.busy = self.routines.busy.clone();
            pane.sidebar = false;
            pane.read_only = self.read_only;
            pane.is_pane = true;
            pane.parent = Some(parent);
        });
        self.split = Some(pane);
    }

    pub(super) fn persist_split_pairs(&mut self) {
        if self.read_only || self.is_pane {
            return;
        }
        // Round f32 ratios so the stored JSON stays the same number Source saves.
        let pairs: Vec<Value> = self
            .split_pairs
            .iter()
            .map(|pair| {
                json!({
                    "left": pair.left,
                    "right": pair.right,
                    "ratio": (f64::from(pair.ratio) * 1e6).round() / 1e6
                })
            })
            .collect();
        self.prefs
            .extra
            .insert("nativeSplitPairs".into(), Value::Array(pairs));
        self.save_preferences();
    }

    pub(super) fn remove_split_pair_for(&mut self, id: &str) {
        if scoria::workspace_mode::remove_pair_for(&mut self.split_pairs, id) {
            self.persist_split_pairs();
        }
    }

    fn remember_split_values(&mut self, left: &str, right: &str, ratio: f32) {
        let before = self.split_pairs.clone();
        if scoria::workspace_mode::set_pair(&mut self.split_pairs, left, right, ratio).is_some()
            && self.split_pairs != before
        {
            self.persist_split_pairs();
        }
    }

    /// Source `SplitView.remember`: save the open left/right pair and its ratio.
    pub(super) fn remember_split_pair(&mut self, cx: &App) {
        if self.is_pane || self.quick.is_quick || self.restoring_pair || !self.split_open {
            return;
        }
        let Some(left) = self.active.clone() else {
            return;
        };
        let Some(right) = self
            .split
            .as_ref()
            .and_then(|pane| pane.read(cx).active.clone())
        else {
            return;
        };
        let ratio = self.split_ratio;
        self.remember_split_values(&left, &right, ratio);
    }

    /// Close the active split while keeping its saved pair (Source `close({forget:false})`).
    pub(super) fn close_split_keep_pair(&mut self) {
        self.split_open = false;
        self.split_dragging = false;
        if let Some(wanted) = self.sidebar_state.split_sidebar.take() {
            self.sidebar = wanted;
        }
    }

    /// Source `SplitPairs.prune`: forget saved pairs whose chats no longer exist.
    pub(super) fn sync_sidebar_split_pairs(&mut self) {
        if self.is_pane {
            return;
        }
        let chats = &self.library.chats;
        let changed = scoria::workspace_mode::prune_pairs(&mut self.split_pairs, |id| {
            chats.iter().any(|chat| chat.id == id)
        });
        if changed {
            self.persist_split_pairs();
        }
    }

    /// Source `SplitView.unpair`: close a shown pair, or just forget a hidden one.
    pub(super) fn unpair_split(&mut self, id: &str, window: &mut Window, cx: &mut Context<Self>) {
        let Some(pair) = scoria::workspace_mode::pair_for(&self.split_pairs, id).cloned() else {
            return;
        };
        let pane_active = self
            .split
            .as_ref()
            .and_then(|pane| pane.read(cx).active.clone());
        let shown = self.split_open
            && (self
                .active
                .as_ref()
                .is_some_and(|active| pair.contains(active))
                || pane_active
                    .as_ref()
                    .is_some_and(|active| pair.contains(active)));
        if shown {
            self.close_split_keep_pair();
            self.focus_active_editor(window, cx);
        }
        self.remove_split_pair_for(id);
        cx.notify();
    }

    /// Source `SplitView.select`: picking a paired chat opens its saved two-pane
    /// view when this display has room. Returns true when the click is consumed.
    pub(super) fn restore_split_pair(
        &mut self,
        id: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
        save_current: bool,
    ) -> bool {
        if self.is_pane || self.quick.is_quick || self.restoring_pair {
            return false;
        }
        let Some(pair) = scoria::workspace_mode::pair_for(&self.split_pairs, id).cloned() else {
            return false;
        };
        let plain = self.workspace_mode.state.mode == scoria::workspace_mode::Mode::Chat;
        let fits = |chat_id: &str| {
            self.library.chats.iter().any(|chat| {
                chat.id == chat_id
                    && !chat.temporary
                    && !chat.archived
                    && !chat.trashed
                    && (chat.extra.get("kind").and_then(Value::as_str) == Some("chat")) == plain
            })
        };
        if !fits(&pair.left) || !fits(&pair.right) {
            return false;
        }
        if self.split_open
            && self.active.as_deref() == Some(pair.left.as_str())
            && self
                .split
                .as_ref()
                .and_then(|pane| pane.read(cx).active.as_deref())
                == Some(pair.right.as_str())
        {
            return false;
        }
        let zoom = size_ui::resolved(window, cx);
        let page = f32::from(window.viewport_size().width) / zoom;
        let room = f32::from(size_ui::area(window, cx).size.width) / zoom;
        if page < 970. && room * 0.92 < 970. {
            return false;
        }
        if let Some(pane) = &self.split {
            let pane = pane.read(cx);
            if pane.busy
                || pane.pending_approval.is_some()
                || pane.active_message_edit_exists()
                || pane.protection_changing.load(Ordering::Acquire)
            {
                return false;
            }
        }
        self.restoring_pair = true;
        if self.active.as_deref() != Some(pair.left.as_str()) {
            self.open_chat_mode(pair.left.clone(), window, cx, save_current);
        }
        if self.active.as_deref() != Some(pair.left.as_str()) {
            self.restoring_pair = false;
            return true;
        }
        self.ensure_split_pane(window, cx);
        let Some(pane) = self.split.clone() else {
            self.restoring_pair = false;
            return true;
        };
        let requested_right = id == pair.right;
        let ratio = pair.ratio.clamp(0.25, 0.75);
        // The pane cannot be opened synchronously while the primary is mid-update:
        // its focus check reads the main view, which GPUI forbids re-entering.
        if pane.read(cx).active.as_deref() != Some(pair.right.as_str()) {
            let parent = cx.entity().downgrade();
            let pair_right = pair.right.clone();
            let restored = pair.clone();
            window.defer(cx, move |window, cx| {
                pane.update(cx, |pane, cx| {
                    pane.open_chat_mode(pair_right.clone(), window, cx, false)
                });
                let _ = parent.update(cx, |this, cx| {
                    this.finish_restored_split_pair(
                        &pane,
                        &restored,
                        requested_right,
                        ratio,
                        window,
                        cx,
                    );
                });
            });
            cx.notify();
            return true;
        }
        self.finish_restored_split_pair(&pane, &pair, requested_right, ratio, window, cx);
        true
    }

    fn finish_restored_split_pair(
        &mut self,
        pane: &gpui::Entity<Self>,
        pair: &scoria::workspace_mode::SplitPair,
        requested_right: bool,
        ratio: f32,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.restoring_pair = false;
        if pane.read(cx).active.as_deref() == Some(pair.right.as_str()) {
            self.split_open = true;
            self.split_ratio = ratio;
            self.remember_split_values(&pair.left, &pair.right, ratio);
            if requested_right {
                pane.update(cx, |pane, cx| pane.focus_active_editor(window, cx));
            } else {
                self.focus_active_editor(window, cx);
            }
        } else {
            self.split_open = false;
        }
        cx.notify();
    }

    pub(super) fn toggle_split(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(parent) = self.parent.as_ref().and_then(WeakEntity::upgrade) {
            parent.update(cx, |parent, cx| {
                parent.split_open = false;
                parent.split_dragging = false;
                if let Some(active) = parent.active.clone() {
                    parent.remove_split_pair_for(&active);
                }
                if let Some(wanted) = parent.sidebar_state.split_sidebar.take() {
                    parent.sidebar = wanted;
                }
                cx.notify();
            });
            return;
        }
        if !self.split_open {
            let zoom = size_ui::resolved(window, cx);
            let page = f32::from(window.viewport_size().width) / zoom;
            let room = f32::from(size_ui::area(window, cx).size.width) / zoom;
            if page < 970. && room * 0.92 < 970. {
                self.status = "There is not enough room for two chat panes on this display.".into();
                return;
            }
        }
        if let Some(pane) = &self.split
            && pane.read(cx).workspace_mode.state.mode != self.workspace_mode.state.mode
        {
            if pane.read(cx).busy || pane.read(cx).pending_approval.is_some() {
                self.status =
                    "Wait for the other pane’s reply before opening it in this workspace.".into();
                return;
            }
            let saved = pane.update(cx, |pane, cx| {
                pane.save_workspace_draft(cx)
                    .and_then(|()| pane.persist_checked())
            });
            if let Err(error) = saved {
                self.status = error.to_string();
                return;
            }
            self.split = None;
        }
        let was_open = self.split_open;
        self.ensure_split_pane(window, cx);
        if !was_open
            && let Some(pane) = self.split.clone()
            && let Some(active) = self.active.clone()
            && pane.read(cx).active.as_deref() == Some(active.as_str())
        {
            // Reopening with the hidden pane on the main chat would show it twice.
            // The main pane owns this chat's visible draft; copy a hidden-pane draft
            // first when the main composer is empty, then reset the duplicate pane.
            let (pane_text, pane_attachments, pane_loading) = {
                let pane = pane.read(cx);
                (
                    pane.composer.read(cx).text().to_owned(),
                    pane.attachments.clone(),
                    pane.attachments_loading,
                )
            };
            let main_empty =
                self.composer.read(cx).text().trim().is_empty() && self.attachments.is_empty();
            if main_empty
                && !pane_loading
                && (!pane_text.is_empty() || !pane_attachments.is_empty())
            {
                self.attachments = pane_attachments;
                self.composer
                    .update(cx, |input, cx| input.set_text(pane_text, window, cx));
                self.schedule_workspace_draft(cx);
            }
            pane.update(cx, |pane, cx| {
                pane.start_new_workspace_chat(false, window, cx);
            });
        }
        self.split_open = !self.split_open;
        if !self.split_open
            && let Some(wanted) = self.sidebar_state.split_sidebar.take()
        {
            self.sidebar = wanted;
        }
        if self.split_open {
            let pane = self.split.as_ref().unwrap();
            window.focus(&pane.read(cx).composer.read(cx).focus_handle(cx), cx);
            self.remember_split_pair(cx);
        } else if let Some(active) = self.active.clone() {
            // Source `close({forget: true})` forgets the active chat's pair.
            self.remove_split_pair_for(&active);
        }
        cx.notify();
    }
}
