use super::*;
use base64::Engine;
use scoria::user_context::UserContext;

pub(super) struct ContextUi {
    pub service: Arc<UserContext>,
    pub files: Vec<Value>,
    pub instructions: String,
    pub thumbnails: BTreeMap<String, Arc<gpui::Image>>,
    pub loading: bool,
}
impl ContextUi {
    pub fn load(store: Store, fallback: &str, writable: bool) -> anyhow::Result<Self> {
        if writable {
            store.update("context", |current| {
                Ok(current
                    .unwrap_or_else(|| json!({"version":1,"instructions":fallback,"files":[]})))
            })?;
        }
        let service = Arc::new(UserContext::new(store));
        let snapshot = service.snapshot()?;
        Ok(Self {
            service,
            thumbnails: thumbnails(&snapshot),
            files: snapshot.files,
            instructions: snapshot.instructions,
            loading: false,
        })
    }
    pub fn fallback(store: Store, instructions: String) -> Self {
        Self {
            service: Arc::new(UserContext::new(store)),
            files: Vec::new(),
            instructions,
            thumbnails: BTreeMap::new(),
            loading: false,
        }
    }
}

fn thumbnails(snapshot: &scoria::user_context::Snapshot) -> BTreeMap<String, Arc<gpui::Image>> {
    snapshot
        .payloads
        .iter()
        .filter_map(|(id, payload)| {
            let url = payload["url"].as_str()?;
            Some((id.clone(), image_from_url(url)?))
        })
        .collect()
}

pub(super) fn image_from_url(url: &str) -> Option<Arc<gpui::Image>> {
    let (header, encoded) = url.split_once(',')?;
    let format = match header {
        "data:image/png;base64" => gpui::ImageFormat::Png,
        "data:image/jpeg;base64" => gpui::ImageFormat::Jpeg,
        "data:image/webp;base64" => gpui::ImageFormat::Webp,
        "data:image/gif;base64" => gpui::ImageFormat::Gif,
        _ => return None,
    };
    let bytes = base64::engine::general_purpose::STANDARD
        .decode(encoded)
        .ok()?;
    Some(Arc::new(gpui::Image::from_bytes(format, bytes)))
}

impl Scoria {
    pub(super) fn refresh_user_context(&mut self, cx: &mut Context<Self>) {
        if let Ok(metadata) = self.user_context.service.metadata()
            && metadata["files"].as_array() == Some(&self.user_context.files)
        {
            let instructions = metadata["instructions"]
                .as_str()
                .unwrap_or_default()
                .to_owned();
            self.user_context.instructions = instructions.clone();
            if self.prefs.instructions != instructions {
                self.prefs.instructions = instructions.clone();
                self.inputs["instructions"]
                    .update(cx, |input, cx| input.set_external_text(instructions, cx));
            }
            return;
        }
        match self.user_context.service.snapshot() {
            Ok(snapshot) => {
                self.user_context.thumbnails = thumbnails(&snapshot);
                self.user_context.files = snapshot.files;
                self.user_context.instructions = snapshot.instructions.clone();
                if self.prefs.instructions != snapshot.instructions {
                    self.prefs.instructions = snapshot.instructions.clone();
                    self.inputs["instructions"].update(cx, |input, cx| {
                        input.set_external_text(snapshot.instructions, cx)
                    });
                }
            }
            Err(error) => self.status = error.to_string(),
        }
    }
    pub(super) fn change_instructions(&mut self, value: String, cx: &mut Context<Self>) {
        if self.read_only || self.protection_changing.load(Ordering::Acquire) {
            return;
        }
        match self.user_context.service.set_instructions(&value) {
            Ok(saved) => {
                if saved != value {
                    self.inputs["instructions"]
                        .update(cx, |input, cx| input.set_external_text(saved.clone(), cx));
                }
                self.prefs.instructions = saved.clone();
                self.user_context.instructions = saved;
                self.save_preferences();
            }
            Err(error) => self.status = error.to_string(),
        }
    }
    pub(super) fn choose_context_files(&mut self, _window: &mut Window, cx: &mut Context<Self>) {
        if self.read_only || self.user_context.loading {
            return;
        }
        let paths = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: true,
            prompt: Some(self.t("settings.files").into()),
        });
        cx.spawn(async move |this, cx| match paths.await {
            Ok(Ok(Some(paths))) => {
                let _ = this.update(cx, |this, cx| this.load_context_files(paths, cx));
            }
            Ok(Ok(None)) => {}
            error => {
                let _ = this.update(cx, |this, cx| {
                    this.status = format!("Could not open file picker: {error:?}");
                    cx.notify();
                });
            }
        })
        .detach();
    }
    pub(super) fn load_context_files(&mut self, paths: Vec<PathBuf>, cx: &mut Context<Self>) {
        if self.read_only
            || self.user_context.loading
            || self.protection_changing.load(Ordering::Acquire)
            || paths.is_empty()
        {
            return;
        }
        self.user_context.loading = true;
        self.status.clear();
        let profile = self.profile.clone();
        let service = self.user_context.service.clone();
        cx.spawn(async move |this, cx| {
            let result = cx
                .background_executor()
                .spawn(async move {
                    let reader = scoria::attachments::AttachmentReader::new(vec![profile])
                        .with_pdf_pictures(false);
                    let mut skipped = Vec::new();
                    for path in paths {
                        // Reject new files over the count limit before decoding; replacements remain allowed.
                        let snapshot = service.snapshot()?;
                        let name = path
                            .file_name()
                            .map(|name| name.to_string_lossy().into_owned())
                            .unwrap_or_else(|| "file".into());
                        if snapshot.files.len() >= scoria::user_context::MAX_FILES
                            && !snapshot
                                .files
                                .iter()
                                .any(|file| file["path"] == path.to_string_lossy().as_ref())
                        {
                            skipped.push(scoria::user_context::Skipped {
                                name,
                                reason: "count",
                            });
                            continue;
                        }
                        skipped.extend(service.add(&[reader.read(&path)])?);
                    }
                    Ok::<_, anyhow::Error>((service.snapshot()?, skipped))
                })
                .await;
            let _ = this.update(cx, |this, cx| {
                this.user_context.loading = false;
                match result {
                    Ok((snapshot, skipped)) => {
                        this.user_context.thumbnails = thumbnails(&snapshot);
                        this.user_context.files = snapshot.files;
                        this.user_context.instructions = snapshot.instructions;
                        if let Some(skipped) = skipped.first() {
                            this.status = this
                                .t(&format!("settings.files.{}", skipped.reason))
                                .replace("{name}", &skipped.name)
                                .replace("{count}", &scoria::user_context::MAX_FILES.to_string());
                        }
                    }
                    Err(error) => this.status = error.to_string(),
                }
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }
    pub(super) fn remove_context_file(&mut self, id: String, cx: &mut Context<Self>) {
        if self.read_only || self.user_context.loading {
            return;
        }
        match self.user_context.service.remove(&id) {
            Ok(_) => {
                self.status.clear();
                self.refresh_user_context(cx);
            }
            Err(error) => self.status = error.to_string(),
        };
        cx.notify();
    }
    pub(super) fn context_files_view(&self, cx: &Context<Self>) -> AnyElement {
        let p = self.palette();
        let mut items = vec![
            self.label(self.t("settings.files")),
            self.hint(self.t("settings.files.hint")),
        ];
        for file in &self.user_context.files {
            let Some(id) = file["id"].as_str() else {
                continue;
            };
            let detail = if file["kind"] == "text" {
                self.t("settings.files.tokens").replace(
                    "{count}",
                    &scoria::user_context::format_tokens(file["chars"].as_u64().unwrap_or(0)),
                )
            } else if file["kind"] == "image" {
                format!(
                    "{}×{}",
                    file["width"].as_u64().unwrap_or(0),
                    file["height"].as_u64().unwrap_or(0)
                )
            } else {
                self.t("settings.files.path")
            };
            items.push(
                div()
                    .flex()
                    .items_center()
                    .gap(design(12.))
                    .justify_between()
                    .p(design(10.))
                    .rounded(design(14.))
                    .bg(rgb(p.raised))
                    .child(if let Some(image) = self.user_context.thumbnails.get(id) {
                        img(image.clone())
                            .size(design(32.))
                            .rounded(design(8.))
                            .object_fit(ObjectFit::Cover)
                            .into_any_element()
                    } else {
                        div()
                            .size(design(32.))
                            .flex()
                            .items_center()
                            .justify_center()
                            .text_size(design(11.))
                            .child(
                                scoria::attachments::describe(
                                    file["name"].as_str().unwrap_or("file"),
                                    "",
                                )
                                .ext
                                .to_uppercase(),
                            )
                            .into_any_element()
                    })
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .flex()
                            .flex_col()
                            .gap(design(3.))
                            .child(self.label(file["name"].as_str().unwrap_or("file").to_owned()))
                            .child(self.hint(format!(
                                    "{} · {} · {detail}",
                                    scoria::attachments::describe(
                                        file["name"].as_str().unwrap_or("file"),
                                        ""
                                    )
                                .name,
                                    scoria::user_context::format_size(
                                        file["size"].as_u64().unwrap_or(0)
                                    )
                                ))),
                    )
                    .child(self.icon_button(
                        format!("remove-context-{id}"),
                        self.t("chat.delete"),
                        "settings-close.svg",
                        13.,
                        Command::RemoveContextFile(id.into()),
                        cx,
                    ))
                    .into_any_element(),
            );
        }
        items.push(self.button(
            "files",
            self.t("settings.files.drop"),
            Command::ContextFiles,
            cx,
        ));
        if self.user_context.loading {
            items.push(self.hint(self.t("cal.feeds.reading")));
        }
        div()
            .id("context-files")
            .flex()
            .flex_col()
            .gap(design(10.))
            .py(design(18.))
            .border_b(design(1.))
            .border_color(rgb(p.border))
            .on_drop(cx.listener(|this, paths: &ExternalPaths, _, cx| {
                cx.stop_propagation();
                this.load_context_files(paths.paths().to_vec(), cx);
            }))
            .children(items)
            .into_any_element()
    }
}
