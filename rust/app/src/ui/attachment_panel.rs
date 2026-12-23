use super::*;

impl Scoria {
    pub(super) fn clear_attachments(&mut self) {
        self.draft_epoch = self.draft_epoch.wrapping_add(1);
        self.attachments.clear();
        self.attachments_loading = false;
    }

    pub(super) fn choose_attachments(&mut self, _window: &mut Window, cx: &mut Context<Self>) {
        if self.attachments_loading {
            return;
        }
        let paths = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: true,
            prompt: Some("Attach files".into()),
        });
        let epoch = self.draft_epoch;
        cx.spawn(async move |this, cx| {
            let paths = match paths.await {
                Ok(Ok(Some(paths))) => paths,
                Ok(Ok(None)) => return,
                error => {
                    let _ = this.update(cx, |this, cx| {
                        this.status = format!("Could not open file picker: {error:?}");
                        cx.notify();
                    });
                    return;
                }
            };
            let _ = this.update(cx, |this, cx| {
                if this.draft_epoch == epoch {
                    this.load_attachments(paths, cx);
                }
            });
        })
        .detach();
    }

    pub(super) fn load_attachments(&mut self, mut paths: Vec<PathBuf>, cx: &mut Context<Self>) {
        if self.attachments_loading {
            return;
        }
        let room = 20usize.saturating_sub(self.attachments.len());
        if paths.len() > room {
            self.status = "A message can include at most 20 files.".into();
            paths.truncate(room);
        }
        if paths.is_empty() {
            cx.notify();
            return;
        }
        self.attachments_loading = true;
        let epoch = self.draft_epoch;
        let profile = self.profile.clone();
        cx.notify();
        cx.spawn(async move |this, cx| {
            let result = cx
                .background_executor()
                .spawn(async move {
                    scoria::attachments::AttachmentReader::new(vec![profile]).read_many(&paths)
                })
                .await;
            let _ = this.update(cx, |this, cx| {
                if this.draft_epoch != epoch {
                    return;
                }
                this.attachments_loading = false;
                this.attachments.extend(result);
                cx.notify();
            });
        })
        .detach();
    }

    pub(super) fn attachment_chips(&self, cx: &Context<Self>) -> AnyElement {
        div()
            .child(self.photo_gallery(
                photo_panel::attachment_items(
                    &serde_json::to_value(&self.attachments).unwrap_or_default(),
                ),
                "draft-photos".into(),
                cx,
            ))
            .flex()
            .flex_wrap()
            .gap(design(6.))
            .mb(design(8.))
            .children(self.attachments.iter().enumerate().map(|(index, item)| {
                let detail = item.error.as_deref().unwrap_or(if item.payload.truncated {
                    "Text limited"
                } else {
                    "Ready"
                });
                div()
                    .max_w(design(300.))
                    .border(design(1.))
                    .border_color(rgb(self.palette().border))
                    .rounded(design(10.))
                    .p(design(6.))
                    .flex()
                    .flex_col()
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .justify_between()
                            .gap(design(6.))
                            .child(
                                div()
                                    .text_size(design(13.))
                                    .truncate()
                                    .child(item.name.clone()),
                            )
                            .child(self.icon_button(
                                format!("remove-attachment-{index}"),
                                self.t("chat.delete"),
                                "settings-close.svg",
                                12.,
                                Command::RemoveAttachment(index),
                                cx,
                            )),
                    )
                    .child(self.hint(detail.to_owned()))
                    .into_any_element()
            }))
            .into_any_element()
    }
}
