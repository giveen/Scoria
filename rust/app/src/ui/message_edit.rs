use super::message_actions::MessageAction;
use super::*;
use scoria::message_edit::{Resend, question};

pub(super) struct Editing {
    owner: String,
    at: usize,
    expected: Value,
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
            MessageAction::CancelEdit => self.cancel_message_edit(window, cx),
            MessageAction::Edit(at) => {
                if !self.message_changes_allowed() {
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
                self.make_input("message-edit", &text, true, window, cx);
                self.message_edit = Some(Editing {
                    owner: self.active.clone().unwrap(),
                    at,
                    expected: entry,
                });
                let input = self.inputs["message-edit"].clone();
                input.update(cx, |input, cx| {
                    use gpui::EntityInputHandler;
                    input.set_selected_text_range(0..text.encode_utf16().count(), window, cx);
                });
                window.focus(&input.focus_handle(cx), cx);
            }
            MessageAction::SaveEdit => {
                if !self.message_changes_allowed() {
                    return;
                }
                let Some(edit) = &self.message_edit else {
                    return;
                };
                if self.active.as_deref() != Some(&edit.owner)
                    || self.conversation.messages.get(edit.at) != Some(&edit.expected)
                {
                    self.status = "The chat changed; open its message editor again.".into();
                    return;
                }
                match Resend::edited(
                    &self.conversation.messages,
                    edit.at,
                    &self.input_text("message-edit", cx),
                ) {
                    Ok(Some(resend)) => self.send_prepared(Some(resend), window, cx),
                    Ok(None) => self.cancel_message_edit(window, cx),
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

    pub(super) fn cancel_message_edit(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.message_edit = None;
        self.inputs.remove("message-edit");
        window.focus(&self.focus, cx);
    }
    pub(super) fn editing_message(&self, at: usize) -> bool {
        self.message_edit
            .as_ref()
            .is_some_and(|edit| self.active.as_deref() == Some(&edit.owner) && edit.at == at)
    }
    pub(super) fn message_editor(&self, cx: &Context<Self>) -> AnyElement {
        div()
            .w(design(580.))
            .max_w_full()
            .flex()
            .flex_col()
            .gap(design(8.))
            .child(self.field("message-edit", 110.))
            .child(
                div()
                    .flex()
                    .gap(design(8.))
                    .child(self.button(
                        "save-message-edit",
                        self.t("message.editSave"),
                        Command::Message(MessageAction::SaveEdit),
                        cx,
                    ))
                    .child(self.button(
                        "cancel-message-edit",
                        self.t("message.editCancel"),
                        Command::Message(MessageAction::CancelEdit),
                        cx,
                    )),
            )
            .into_any_element()
    }
}
