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
    pub(super) fn workspace_tab(&self, label: &str, mode: Mode, cx: &Context<Self>) -> AnyElement {
        div()
            .border_b(design(2.))
            .border_color(if mode == self.workspace_mode.state.mode {
                rgb(self.palette().text)
            } else {
                rgba(0)
            })
            .child(self.button(
                format!("{}-workspace", mode.saved()),
                label.to_owned(),
                Command::Workspace(mode),
                cx,
            ))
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
        if self.busy
            || self.pending_approval.is_some()
            || self
                .split
                .as_ref()
                .is_some_and(|pane| pane.read(cx).busy || pane.read(cx).pending_approval.is_some())
            || self
                .active
                .as_ref()
                .is_some_and(|id| self.routines.chat_busy(id))
        {
            self.status = "End the current reply or routine before switching workspaces.".into();
            return;
        }
        if self.message_edit.is_some() {
            self.status = "Save or cancel the message edit before switching workspaces.".into();
            return;
        }
        if let Err(error) = self.save_workspace_draft(cx) {
            self.status = error.to_string();
            return;
        }
        let current = self.current_workspace_id().map(str::to_owned);
        let library = &self.library;
        let action = self
            .workspace_mode
            .state
            .switch(next, current.as_deref(), |id| {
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
        self.split_open = false;
        self.view = next.view().into();
        self.overlay = None;
        match action {
            Switch::Restore(id) => self.open_chat(id, window, cx),
            Switch::NewDraft => self.command(Command::New(false), window, cx),
            Switch::Unchanged => {}
        }
        cx.notify();
    }
}
