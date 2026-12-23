use super::*;
use scoria::chat_export::{self, Format, Labels};

#[derive(Clone)]
pub enum MessageAction {
    Download(usize),
    ExportChat(Format),
    Edit(usize),
    Regenerate(usize),
    Fork(usize),
    ForkChat,
    RemoveForkImage(usize),
    SaveEdit(usize),
    CancelEdit(usize),
}

impl Scoria {
    pub(super) fn message_actions(
        &self,
        at: usize,
        message: &Value,
        text: &str,
        cx: &Context<Self>,
    ) -> AnyElement {
        let p = self.palette();
        let icon_btn = |id: SharedString, label: String, icon: &'static str| {
            div()
                .id(id)
                .focusable()
                .tab_stop(true)
                .role(Role::Button)
                .aria_label(label)
                .cursor_pointer()
                .size(design(32.))
                .rounded_full()
                .flex()
                .items_center()
                .justify_center()
                .hover(move |s| s.bg(rgb(p.raised)))
                .child(svg().path(icon).size(design(16.)).text_color(rgb(p.muted)))
        };
        div()
            .flex()
            .items_center()
            .gap(design(2.))
            .when(!text.is_empty() && message["role"] == "assistant", |s| {
                let copy_text = text.to_owned();
                s.child(
                    icon_btn(
                        SharedString::from(format!("copy-{at}")),
                        self.t("message.copy"),
                        "copy.svg",
                    )
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.command(Command::Copy(copy_text.clone()), window, cx)
                    })),
                )
            })
            .when(
                matches!(message["role"].as_str(), Some("user" | "assistant")),
                |s| {
                    s.child(
                        icon_btn(
                            SharedString::from(format!("export-message-{at}")),
                            self.t("message.export"),
                            "message-download.svg",
                        )
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.export_action(MessageAction::Download(at), cx)
                        })),
                    )
                },
            )
            .when(
                matches!(
                    message["role"].as_str(),
                    Some("user" | "assistant" | "multi")
                ) && !self.quick.is_quick
                    && !self.temporary_chat(),
                |row| {
                    row.child(
                        icon_btn(
                            SharedString::from(format!("fork-message-{at}")),
                            self.t("message.fork"),
                            "fork.svg",
                        )
                        .on_click(cx.listener(
                            move |this, _, window, cx| {
                                this.command(Command::Message(MessageAction::Fork(at)), window, cx)
                            },
                        )),
                    )
                },
            )
            .when(
                message["role"] == "user" && scoria::message_edit::resendable(message),
                |s| {
                    s.child(
                        icon_btn(
                            SharedString::from(format!("edit-message-{at}")),
                            self.t("message.edit"),
                            "pencil.svg",
                        )
                        .on_click(cx.listener(
                            move |this, _, window, cx| {
                                this.command(Command::Message(MessageAction::Edit(at)), window, cx)
                            },
                        )),
                    )
                },
            )
            .when(
                scoria::message_edit::question(&self.conversation.messages, at).is_some(),
                |s| {
                    s.child(
                        icon_btn(
                            SharedString::from(format!("regenerate-message-{at}")),
                            self.t("message.regenerate"),
                            "refresh.svg",
                        )
                        .on_click(cx.listener(
                            move |this, _, window, cx| {
                                this.command(
                                    Command::Message(MessageAction::Regenerate(at)),
                                    window,
                                    cx,
                                )
                            },
                        )),
                    )
                },
            )
            .into_any_element()
    }
    pub(super) fn chat_export_actions(&self, cx: &Context<Self>) -> Vec<AnyElement> {
        if self.active.is_none() {
            return Vec::new();
        }
        [
            ("md", Format::Markdown),
            ("html", Format::Html),
            ("pdf", Format::Pdf),
        ]
        .into_iter()
        .map(|(name, format)| {
            self.button(
                format!("export-chat-{name}"),
                self.t(match format {
                    Format::Markdown => "chat.exportMd",
                    Format::Html => "chat.exportHtml",
                    Format::Pdf => "chat.exportPdf",
                }),
                Command::Message(MessageAction::ExportChat(format)),
                cx,
            )
        })
        .collect()
    }
    pub(super) fn export_action(&mut self, action: MessageAction, cx: &mut Context<Self>) {
        let Some(id) = self.active.clone() else {
            self.status = "Open a chat before exporting it.".into();
            return;
        };
        let Some(record) = self.library.chats.iter().find(|chat| chat.id == id) else {
            self.status = "This chat is no longer available.".into();
            return;
        };
        let protected = record.extra.contains_key("lock");
        if protected && !self.unlocked.contains_key(&id) {
            self.status = "Unlock the chat before exporting it.".into();
            return;
        }
        let title = self
            .unlocked
            .get(&id)
            .map(|(_, title)| title.as_str())
            .unwrap_or(&record.title);
        let labels = Labels {
            you: self.t("export.you"),
            scoria: self.t("export.scoria"),
            compacted: self.t("export.compacted"),
        };
        let (format, filename, transcript) = match action {
            MessageAction::Download(at) => (
                Format::Markdown,
                chat_export::filename("message", Format::Markdown),
                chat_export::message_part(&self.conversation.messages, at)
                    .and_then(|messages| chat_export::transcript(&messages, "", &labels)),
            ),
            MessageAction::ExportChat(format) => (
                format,
                chat_export::filename(if title.is_empty() { "chat" } else { title }, format),
                chat_export::transcript(
                    &chat_export::native_messages(&self.conversation.messages),
                    title,
                    &labels,
                ),
            ),
            _ => return,
        };
        let transcript = match transcript {
            Ok(transcript) => transcript,
            Err(error) => {
                self.status = format!("Could not export chat: {error}");
                return;
            }
        };
        let directory = dirs::download_dir()
            .filter(|directory| directory.is_dir())
            .unwrap_or_else(|| self.profile.clone());
        let choice = cx.prompt_for_new_path(&directory, Some(&filename));
        self.overlay = None;
        cx.spawn(async move |this, cx| {
            let path = match choice.await {
                Ok(Ok(Some(path))) => path,
                Ok(Ok(None)) => return,
                error => {
                    let _ = this.update(cx, |this, cx| {
                        if this.active.as_deref() == Some(&id)
                            && (!protected || this.unlocked.contains_key(&id))
                        {
                            this.status = format!("Could not open save dialog: {error:?}");
                            cx.notify();
                        }
                    });
                    return;
                }
            };
            let saved_path = path.clone();
            let result = cx
                .background_executor()
                .spawn(async move {
                    let bytes = chat_export::document_bytes(format, &transcript)?;
                    chat_export::save(&path, &bytes)
                })
                .await;
            let _ = this.update(cx, |this, cx| {
                if this.active.as_deref() == Some(&id)
                    && (!protected || this.unlocked.contains_key(&id))
                {
                    this.status = match result {
                        Ok(()) => format!("Saved export to {}", saved_path.display()),
                        Err(error) => format!("Could not save export: {error}"),
                    };
                    cx.notify();
                }
            });
        })
        .detach();
    }
}
