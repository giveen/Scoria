use super::message_actions::MessageAction;
use super::*;
use scoria::message_edit::{Resend, question};

pub(super) struct Editing {
    expected: Value,
    pub(super) key: String,
}

impl Scoria {
    pub(super) fn message_changes_allowed(&mut self) -> bool {
        if self.read_only || self.quick.deleting || self.protection_changing.load(Ordering::Acquire)
        {
            self.status = "This chat cannot be changed while its data is unavailable or protection is changing.".into();
            return false;
        }
        if self.busy
            || self.pending_approval.is_some()
            || self
                .active
                .as_ref()
                .is_some_and(|id| self.routines.chat_busy(id))
        {
            self.status =
                "Wait for this chat’s current work to finish before editing or regenerating."
                    .into();
            return false;
        }
        let Some(id) = &self.active else { return false };
        if self
            .library
            .chats
            .iter()
            .any(|chat| &chat.id == id && chat.extra.contains_key("lock"))
            && !self.unlocked.contains_key(id)
        {
            self.status = "Unlock the chat before changing its messages.".into();
            return false;
        }
        true
    }

    pub(super) fn message_action(
        &mut self,
        action: MessageAction,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match action {
            MessageAction::RemoveForkImage(at) => self.remove_fork_image(at, window, cx),
            MessageAction::ForkChat => {
                self.fork_message(self.conversation.messages.len(), window, cx)
            }
            MessageAction::Fork(at) => self.fork_message(at, window, cx),
            MessageAction::Download(_) | MessageAction::ExportChat(_) => {
                self.export_action(action, cx)
            }
            MessageAction::CancelEdit(at) => self.cancel_message_edit_at(at, window, cx),
            MessageAction::Edit(at) => {
                if !self.message_changes_allowed() {
                    return;
                }
                let Some(owner) = self.active.clone() else {
                    return;
                };
                if let Some(edit) = self.message_edits.get(&(owner.clone(), at))
                    && let Some(input) = self.inputs.get(&edit.key)
                {
                    window.focus(&input.read(cx).focus_handle(cx), cx);
                    return;
                }
                let Some(entry) = self
                    .conversation
                    .messages
                    .get(at)
                    .filter(|entry| scoria::message_edit::resendable(entry))
                    .cloned()
                else {
                    return;
                };
                let text = entry["text"].as_str().unwrap_or_default().to_owned();
                let key = format!("message-edit:{owner}:{at}");
                self.make_input(&key, &text, true, window, cx);
                self.message_edits.insert(
                    (owner.clone(), at),
                    Editing {
                        expected: entry,
                        key: key.clone(),
                    },
                );
                let input = self.inputs[&key].clone();
                input.update(cx, |input, cx| {
                    use gpui::EntityInputHandler;
                    input.set_selected_text_range(0..text.encode_utf16().count(), window, cx);
                });
                window.focus(&input.focus_handle(cx), cx);
            }
            MessageAction::SaveEdit(at) => {
                if !self.message_changes_allowed() {
                    return;
                }
                let Some(owner) = self.active.clone() else {
                    return;
                };
                let Some(edit) = self.message_edits.get(&(owner.clone(), at)) else {
                    return;
                };
                if self.conversation.messages.get(at) != Some(&edit.expected) {
                    self.status = "The chat changed; open its message editor again.".into();
                    return;
                }
                let key = edit.key.clone();
                match Resend::edited(&self.conversation.messages, at, &self.input_text(&key, cx)) {
                    Ok(Some(resend)) => self.send_prepared(Some(resend), window, cx),
                    Ok(None) => self.cancel_message_edit_at(at, window, cx),
                    Err(error) => self.status = error.to_string(),
                }
            }
            MessageAction::Regenerate(reply) => {
                if !self.message_changes_allowed() {
                    return;
                }
                if let Some(at) = question(&self.conversation.messages, reply) {
                    match Resend::prepare(&self.conversation.messages, at, None) {
                        Ok(resend) => self.send_prepared(Some(resend), window, cx),
                        Err(error) => self.status = error.to_string(),
                    }
                }
            }
        }
        cx.notify();
    }

    fn drop_message_edit(&mut self, owner: &str, at: usize) -> bool {
        let Some(edit) = self.message_edits.remove(&(owner.to_owned(), at)) else {
            return false;
        };
        self.inputs.remove(&edit.key);
        true
    }

    pub(super) fn cancel_message_edit_at(
        &mut self,
        at: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(owner) = self.active.clone() else {
            return;
        };
        if self.drop_message_edit(&owner, at) {
            if let Some(key) = self.active_message_edit_key()
                && let Some(input) = self.inputs.get(&key)
            {
                window.focus(&input.read(cx).focus_handle(cx), cx);
            } else {
                window.focus(&self.composer.read(cx).focus_handle(cx), cx);
            }
        }
    }

    /// Cancel every open editor in the active chat; editors in other chats stay.
    pub(super) fn cancel_message_edit(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(owner) = self.active.clone() else {
            return;
        };
        let keys: Vec<_> = self
            .message_edits
            .keys()
            .filter(|(chat, _)| chat == &owner)
            .cloned()
            .collect();
        for key in keys {
            if let Some(edit) = self.message_edits.remove(&key) {
                self.inputs.remove(&edit.key);
            }
        }
        window.focus(&self.focus, cx);
    }
    pub(super) fn editing_message(&self, at: usize) -> bool {
        self.active
            .as_ref()
            .is_some_and(|owner| self.message_edits.contains_key(&(owner.clone(), at)))
    }
    pub(super) fn message_editor(&self, at: usize, cx: &Context<Self>) -> AnyElement {
        let key = self
            .active
            .as_ref()
            .and_then(|owner| self.message_edits.get(&(owner.clone(), at)))
            .map(|edit| edit.key.as_str())
            .unwrap_or("message-edit");
        div()
            .w(design(580.))
            .max_w_full()
            .flex()
            .flex_col()
            .gap(design(8.))
            .child(self.field_named(key, 110.))
            .child(
                div()
                    .flex()
                    .gap(design(8.))
                    .child(self.button(
                        format!("save-message-edit-{at}"),
                        self.t("message.editSave"),
                        Command::Message(MessageAction::SaveEdit(at)),
                        cx,
                    ))
                    .child(self.button(
                        format!("cancel-message-edit-{at}"),
                        self.t("message.editCancel"),
                        Command::Message(MessageAction::CancelEdit(at)),
                        cx,
                    )),
            )
            .into_any_element()
    }
}
