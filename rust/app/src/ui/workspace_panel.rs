use super::*;
use scoria::attachments::Attachment;
use scoria::model::Chat;
use scoria::workspace_mode::{self, Draft, Mode, Switch, Workspace};

pub(super) struct WorkspaceUi {
    pub(super) state: Workspace,
    pub(super) pending: Option<String>,
    files: std::collections::BTreeMap<String, Vec<Attachment>>,
    draft_error: Option<String>,
    save_epoch: u64,
}
impl WorkspaceUi {
    pub(super) fn new(prefs: &Preferences) -> Self {
        Self {
            state: Workspace::new(Mode::from_saved(
                prefs
                    .extra
                    .get("nativeWorkspaceMode")
                    .and_then(Value::as_str),
            )),
            pending: None,
            files: Default::default(),
            draft_error: None,
            save_epoch: 0,
        }
    }
}
impl Scoria {
    pub(super) fn owns_workspace_draft(&self) -> bool {
        !self.quick.is_quick && (!self.is_pane || self.active.is_some())
    }
    pub(crate) fn restore_initial_draft(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.active.is_none() && self.settings.is_none() && !self.quick.is_quick && !self.is_pane
        {
            self.restore_workspace_draft(window, cx);
        }
    }
    pub(super) fn schedule_workspace_draft(&mut self, cx: &mut Context<Self>) {
        if !self.owns_workspace_draft() {
            return;
        }
        self.workspace_mode.save_epoch = self.workspace_mode.save_epoch.wrapping_add(1);
        let epoch = self.workspace_mode.save_epoch;
        let slot = self.draft_slot();
        cx.spawn(async move |this, cx| {
            cx.background_executor()
                .timer(Duration::from_millis(300))
                .await;
            let _ = this.update(cx, |this, cx| {
                if this.workspace_mode.save_epoch == epoch
                    && this.draft_slot() == slot
                    && !this.read_only
                    && let Err(error) = this.save_workspace_draft(cx)
                {
                    this.status = format!("Could not save the draft: {error}");
                    cx.notify();
                }
            });
        })
        .detach();
    }
    pub(super) fn workspace_switch(&self, cx: &Context<Self>) -> AnyElement {
        div()
            .id("workspace-switch")
            .relative()
            .role(Role::TabList)
            .tab_group()
            .aria_label(self.t("workspace.label"))
            .flex()
            .items_center()
            .gap(design(if self.sidebar_width() <= 215. {
                10.
            } else {
                16.
            }))
            .h(design(32.))
            .px(design(2.))
            .on_hover(cx.listener(|this, hover, window, cx| {
                if !hover {
                    this.chrome_workspace_pointer(Some(None), Some(false), window, cx);
                }
            }))
            .child(self.workspace_tab(&self.t("workspace.chat"), Mode::Chat, cx))
            .child(self.workspace_tab(&self.t("workspace.ghost"), Mode::Scoria, cx))
            .child(self.chrome_workspace_indicator(cx))
            .into_any_element()
    }
    fn workspace_tab(&self, label: &str, mode: Mode, cx: &Context<Self>) -> AnyElement {
        let active = mode == self.workspace_mode.state.mode;
        let foreground = self.chrome_ink();
        let mut tab = div()
            .id(SharedString::from(format!("{}-workspace", mode.saved())))
            .track_focus(&self.chrome_workspace_focus(usize::from(mode == Mode::Scoria), cx))
            .tab_index(0)
            .role(Role::Tab)
            .aria_selected(active)
            .aria_label(label.to_owned())
            .h(design(28.))
            .px(design(1.))
            .relative()
            .flex()
            .items_center()
            .rounded(design(6.))
            .cursor_pointer()
            .text_size(design(if self.sidebar_width() <= 215. {
                13.5
            } else {
                15.
            }))
            .font_weight(FontWeight::MEDIUM)
            .text_color(rgb(foreground).opacity(if active { 0.94 } else { 0.42 }))
            .hover(move |s| s.text_color(rgb(foreground).opacity(if active { 0.94 } else { 0.74 })))
            .focus_visible(|s| s.border(design(2.)).border_color(rgba(0xffffff59)))
            .on_click(cx.listener(move |this, _, window, cx| {
                this.command(Command::Workspace(mode), window, cx)
            }))
            .on_hover(cx.listener(move |this, hover, window, cx| {
                let hover = if *hover && mode != this.workspace_mode.state.mode {
                    Some(mode == Mode::Scoria)
                } else {
                    None
                };
                this.chrome_workspace_pointer(Some(hover), None, window, cx);
            }))
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, _, window, cx| {
                    this.chrome_workspace_pointer(None, Some(true), window, cx)
                }),
            )
            .on_mouse_up_out(
                MouseButton::Left,
                cx.listener(|this, _, window, cx| {
                    this.chrome_workspace_pointer(None, Some(false), window, cx)
                }),
            )
            .on_key_down(cx.listener(move |this, event: &KeyDownEvent, window, cx| {
                let next = match event.keystroke.key.as_str() {
                    "home" => Some(Mode::Chat),
                    "end" => Some(Mode::Scoria),
                    "left" | "right" => Some(if this.workspace_mode.state.mode == Mode::Chat {
                        Mode::Scoria
                    } else {
                        Mode::Chat
                    }),
                    _ => None,
                };
                if let Some(next) = next {
                    cx.stop_propagation();
                    this.command(Command::Workspace(next), window, cx);
                    window.focus(
                        &this.chrome_workspace_focus(usize::from(next == Mode::Scoria), cx),
                        cx,
                    );
                }
            }))
            .child(label.to_owned());
        if !active && self.workspace_has_activity(mode, cx) {
            let dot = div()
                .absolute()
                .top(design(4.))
                .right(design(-6.))
                .w(design(4.5))
                .h(design(4.5))
                .rounded_full()
                .bg(rgb(0x30d158));
            let dot = if cx.reduce_motion() {
                dot.into_any_element()
            } else {
                dot.with_animation(
                    SharedString::from(format!("workspace-activity-{}", mode.saved())),
                    Animation::new(Duration::from_millis(1800)).repeat(),
                    |element, t| {
                        let pulse = 0.5 - 0.5 * (std::f32::consts::TAU * t).cos();
                        element.opacity(0.45 + 0.55 * pulse)
                    },
                )
                .into_any_element()
            };
            tab = tab.child(dot);
        }
        tab.child(self.chrome_workspace_tab(usize::from(mode == Mode::Scoria), cx))
            .into_any_element()
    }
    pub(super) fn plain_chat(&self) -> bool {
        let record = self
            .active
            .as_ref()
            .and_then(|id| self.library.chats.iter().find(|chat| &chat.id == id));
        workspace_mode::is_plain(
            record.map(|chat| chat.extra.get("kind").and_then(Value::as_str)),
            self.workspace_mode.state.mode,
        )
    }
    pub(super) fn current_workspace_id(&self) -> Option<&str> {
        self.active
            .as_deref()
            .or(self.workspace_mode.pending.as_deref())
    }
    pub(super) fn workspace_matches(&self, chat: &Chat) -> bool {
        Mode::for_kind(chat.extra.get("kind").and_then(Value::as_str))
            == self.workspace_mode.state.mode
    }
    fn workspace_mode_of(&self, id: &str) -> Option<Mode> {
        self.library
            .chats
            .iter()
            .find(|chat| chat.id == id)
            .map(|chat| Mode::for_kind(chat.extra.get("kind").and_then(Value::as_str)))
    }
    /// Source WorkspaceMode.sync marks the inactive tab while a chat there is at work.
    fn workspace_has_activity(&self, mode: Mode, cx: &Context<Self>) -> bool {
        if mode == self.workspace_mode.state.mode {
            return false;
        }
        if self.busy
            && self
                .active
                .as_deref()
                .is_some_and(|id| self.workspace_mode_of(id) == Some(mode))
        {
            return true;
        }
        if self.split_open
            && let Some(pane) = &self.split
        {
            let pane = pane.read(cx);
            if pane.busy
                && pane
                    .active
                    .as_deref()
                    .is_some_and(|id| self.workspace_mode_of(id) == Some(mode))
            {
                return true;
            }
        }
        if self
            .parked
            .keys()
            .any(|id| self.workspace_mode_of(id) == Some(mode))
        {
            return true;
        }
        if self.routines.busy.lock().is_ok_and(|busy| {
            busy.iter()
                .any(|id| self.workspace_mode_of(id) == Some(mode))
        }) {
            return true;
        }
        self.library.chats.iter().any(|chat| {
            Mode::for_kind(chat.extra.get("kind").and_then(Value::as_str)) == mode
                && self.helper_working(&chat.id)
        })
    }
    pub(super) fn retain_workspace_record(&mut self) {
        self.workspace_mode.pending = self.active.clone();
    }
    pub(super) fn follow_workspace_record(&mut self, id: &str, previous: Option<&str>) {
        let kind = self
            .library
            .chats
            .iter()
            .find(|chat| chat.id == id)
            .and_then(|chat| chat.extra.get("kind"))
            .and_then(Value::as_str);
        let changed = self.workspace_mode.state.follow(kind, previous);
        self.workspace_mode.pending = None;
        if changed && !self.quick.is_quick {
            self.prefs.extra.insert(
                "nativeWorkspaceMode".into(),
                json!(self.workspace_mode.state.mode.saved()),
            );
            self.save_preferences();
        }
    }
    pub(super) fn force_quick_workspace(&mut self) {
        self.workspace_mode.state = Workspace::new(Mode::Scoria);
        self.view = Mode::Scoria.view().into();
    }
    pub(super) fn draft_slot(&self) -> String {
        self.active.clone().unwrap_or_else(|| {
            if self.workspace_mode.state.mode == Mode::Chat {
                "new-chat".into()
            } else {
                "new".into()
            }
        })
    }
    fn draft_protected(&self, id: &str) -> bool {
        self.library
            .chats
            .iter()
            .any(|chat| chat.id == id && chat.extra.contains_key("lock"))
    }
    pub(super) fn temporary_chat(&self) -> bool {
        self.temporary
            || self.active.as_ref().is_some_and(|id| {
                self.library
                    .chats
                    .iter()
                    .any(|chat| &chat.id == id && chat.temporary)
            })
    }
    pub(super) fn save_workspace_draft(&mut self, cx: &Context<Self>) -> anyhow::Result<()> {
        if !self.owns_workspace_draft() {
            return Ok(());
        }
        if self.active.is_none() && self.workspace_mode.pending.is_some() {
            return Ok(());
        }
        if self.temporary_chat() {
            return Ok(());
        }
        anyhow::ensure!(
            !self.attachments_loading,
            "Wait for the selected files to finish loading before leaving this draft."
        );
        let draft = Draft {
            text: self.composer.read(cx).text().to_owned(),
            attachments: self.attachments.clone(),
        };
        if self.read_only {
            anyhow::ensure!(
                draft.text.is_empty() && draft.attachments.is_empty(),
                "This read-only profile cannot save the draft; keep or copy its text before leaving."
            );
            return Ok(());
        }
        let id = self.draft_slot();
        if self.workspace_mode.draft_error.as_deref() == Some(&id) {
            anyhow::ensure!(
                draft.text.is_empty() && draft.attachments.is_empty(),
                "The saved draft could not be opened; copy this new text before leaving to preserve both drafts."
            );
            return Ok(());
        }
        self.workspace_mode
            .files
            .insert(id.clone(), draft.attachments);
        let protected = self.draft_protected(&id);
        let key = self.unlocked.get(&id).map(|(key, _)| key);
        workspace_mode::save_text_draft(&self.store, &id, key, protected, &draft.text)
    }
    pub(super) fn clear_submitted_draft(&mut self, id: &str) {
        if self.quick.is_quick {
            return;
        }
        self.workspace_mode.files.remove(id);
        let protected = self.draft_protected(id);
        let key = self.unlocked.get(id).map(|(key, _)| key);
        if let Err(error) =
            workspace_mode::save_draft(&self.store, id, key, protected, &Draft::default())
        {
            self.status = format!("Could not clear the saved draft: {error}");
        }
    }
    pub(super) fn restore_workspace_draft(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.pending_fork = None;
        if !self.owns_workspace_draft() || self.temporary_chat() {
            return;
        }
        let id = self.draft_slot();
        let protected = self.draft_protected(&id);
        let key = self.unlocked.get(&id).map(|(key, _)| key);
        match workspace_mode::load_draft(&self.store, &id, key, protected) {
            Ok(draft) => {
                self.workspace_mode.draft_error = None;
                self.attachments = self
                    .workspace_mode
                    .files
                    .get(&id)
                    .cloned()
                    .unwrap_or(draft.attachments);
                self.composer
                    .update(cx, |input, cx| input.set_text(draft.text, window, cx));
                self.restore_fork_prompt(&id);
            }
            Err(error) => {
                self.workspace_mode.draft_error = Some(id);
                self.status = format!("Could not open the saved draft: {error}");
            }
        }
    }
    /// Start a new draft in the current workspace without touching a previously
    /// saved draft (used after the old turn has been parked by a workspace switch).
    pub(super) fn start_new_workspace_chat(
        &mut self,
        temporary: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.save_scroll_memory(cx);
        self.reset_thread_scroll();
        self.reset_pill_motion();
        self.routines.dismiss_panel();
        if self.active.as_ref().is_some_and(|id| {
            self.library
                .chats
                .iter()
                .any(|chat| &chat.id == id && chat.extra.contains_key("lock"))
        }) {
            self.clear_locked_chat(window, cx);
        }
        self.active = None;
        self.browser.reset(uuid::Uuid::new_v4().to_string());
        self.chrome.peek = false;
        self.status.clear();
        self.clear_attachments();
        self.reset_pane_settings();
        self.conversation = Conversation::default();
        self.notes = notes_panel::NotesUi::default();
        self.reset_ephemeral_chat_surfaces();
        self.password_target = None;
        self.temporary = temporary;
        self.workspace_mode.pending = None;
        self.view = self.workspace_mode.state.mode.view().into();
        self.overlay = None;
        self.composer.update(cx, |i, cx| i.clear(window, cx));
        self.restore_workspace_draft(window, cx);
        window.focus(&self.composer.read(cx).focus_handle(cx), cx);
    }

    pub(super) fn switch_workspace(
        &mut self,
        next: Mode,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.quick.is_quick {
            return;
        }
        if next == self.workspace_mode.state.mode {
            self.view = next.view().into();
            self.overlay = None;
            return;
        }
        if self
            .split
            .as_ref()
            .is_some_and(|pane| pane.read(cx).busy || pane.read(cx).pending_approval.is_some())
            || self
                .active
                .as_ref()
                .is_some_and(|id| self.routines.chat_busy(id))
            || self
                .parked
                .values()
                .any(|turn| self.routines.chat_busy(&turn.chat))
        {
            self.status = "End the current reply or routine before switching workspaces.".into();
            return;
        }
        if let Err(error) = self.save_workspace_draft(cx) {
            self.status = error.to_string();
            return;
        }
        let previous = self.current_workspace_id().map(str::to_owned);
        let previous_mode = self.workspace_mode.state.mode;
        self.save_scroll_memory(cx);
        // Remember and close an idle split pane for this workspace; Source closes
        // the split view on switch while keeping the workspace pair available.
        if let Some(pane) = self.split.clone() {
            let split_chat = pane.read(cx).active.clone();
            let split_ratio = self.split_ratio;
            let saved = pane.update(cx, |pane, cx| {
                pane.save_scroll_memory(cx);
                pane.save_workspace_draft(cx)
                    .and_then(|()| pane.persist_checked())
            });
            if let Err(error) = saved {
                self.status = error.to_string();
                return;
            }
            self.split_memory.insert(
                previous_mode.saved().to_owned(),
                scoria::workspace_mode::SplitMemory {
                    open: self.split_open,
                    chat: split_chat,
                    ratio: Some(split_ratio),
                },
            );
            self.split = None;
        }
        self.split_open = false;
        if let Some(wanted) = self.sidebar_state.split_sidebar.take() {
            self.sidebar = wanted;
        }
        let parked = self.busy;
        if parked && !self.park_active_turn(cx) {
            self.status = "End the current reply or routine before switching workspaces.".into();
            return;
        }
        let library = &self.library;
        let action = self
            .workspace_mode
            .state
            .switch(next, previous.as_deref(), |id| {
                library
                    .chats
                    .iter()
                    .find(|chat| chat.id == id && !chat.temporary)
                    .map(|chat| Mode::for_kind(chat.extra.get("kind").and_then(Value::as_str)))
            });
        if action == Switch::Unchanged {
            self.view = next.view().into();
            return;
        }
        self.prefs
            .extra
            .insert("nativeWorkspaceMode".into(), json!(next.saved()));
        self.save_preferences();
        self.view = next.view().into();
        self.overlay = None;
        match action {
            Switch::Restore(id) => {
                self.restoring_pair = true;
                self.open_chat_mode(id, window, cx, !parked);
                self.restoring_pair = false;
            }
            Switch::NewDraft => self.start_new_workspace_chat(false, window, cx),
            Switch::Unchanged => {}
        }
        // Restore this workspace's remembered split pane when its chat still exists.
        if let Some(memory) = self.split_memory.get(next.saved()).cloned() {
            let active = self.active.clone();
            let exists = |id: &str| {
                self.library.chats.iter().any(|chat| {
                    chat.id == id
                        && !chat.temporary
                        && Mode::for_kind(chat.extra.get("kind").and_then(Value::as_str)) == next
                })
            };
            if let Some(chat_id) = memory.restore_chat(exists, active.as_deref()) {
                self.ensure_split_pane(window, cx);
                if let Some(pane) = self.split.clone() {
                    pane.update(cx, |pane, cx| {
                        pane.open_chat_mode(chat_id.clone(), window, cx, false)
                    });
                    if pane.read(cx).active.as_deref() == Some(chat_id.as_str()) {
                        self.split_open = true;
                        if let Some(ratio) = memory.ratio {
                            self.split_ratio = ratio.clamp(0.25, 0.75);
                        }
                        self.remember_split_pair(cx);
                        window.focus(&self.composer.read(cx).focus_handle(cx), cx);
                    } else {
                        self.split = None;
                        self.split_open = false;
                    }
                }
            }
        }
        cx.notify();
    }
}
