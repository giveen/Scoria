use super::*;
use scoria::backdrops::{Backdrops, Snapshot};

pub(super) struct BackdropUi {
    pub service: Arc<Backdrops>,
    pub items: Vec<Value>,
    picks: Value,
    thumbs: BTreeMap<String, Arc<gpui::Image>>,
    pictures: BTreeMap<String, Arc<gpui::Image>>,
    loading: bool,
}
impl BackdropUi {
    pub fn new(store: Store, profile: PathBuf) -> Self {
        Self {
            service: Arc::new(Backdrops::new(store, vec![profile])),
            items: Vec::new(),
            picks: Value::Null,
            thumbs: BTreeMap::new(),
            pictures: BTreeMap::new(),
            loading: false,
        }
    }
    fn apply(&mut self, snapshot: Snapshot) {
        self.thumbs = snapshot
            .items
            .iter()
            .filter_map(|item| {
                Some((
                    item["id"].as_str()?.to_owned(),
                    context_panel::image_from_url(item["thumb"].as_str()?)?,
                ))
            })
            .collect();
        self.pictures = ["dark", "light"]
            .into_iter()
            .filter_map(|theme| {
                let id = snapshot.picked(theme);
                Some((
                    id.to_owned(),
                    context_panel::image_from_url(snapshot.pictures.get(id)?)?,
                ))
            })
            .collect();
        self.items = snapshot.items;
        self.picks = snapshot.picks;
    }
}
impl Scoria {
    pub(super) fn refresh_backdrops(&mut self) {
        match self.backdrops.service.metadata() {
            Ok((items, picks))
                if items == self.backdrops.items && picks == self.backdrops.picks => {}
            Ok(_) => match self.backdrops.service.snapshot() {
                Ok(snapshot) => self.backdrops.apply(snapshot),
                Err(error) => self.status = error.to_string(),
            },
            Err(error) => self.status = error.to_string(),
        }
    }
    fn backdrop_theme(&self) -> &str {
        if self.prefs.theme == "light" || (self.prefs.theme == "system" && !self.system_dark) {
            "light"
        } else {
            "dark"
        }
    }
    pub(super) fn backdrop_image(&self) -> Option<Arc<gpui::Image>> {
        self.backdrops.picks[self.backdrop_theme()]
            .as_str()
            .and_then(|id| self.backdrops.pictures.get(id))
            .cloned()
    }
    pub(super) fn pick_backdrop(&mut self, id: String) {
        if self.read_only || self.backdrops.loading {
            return;
        }
        match self.backdrops.service.pick(&id, self.backdrop_theme()) {
            Ok(()) => self.refresh_backdrops(),
            Err(error) => self.status = error.to_string(),
        }
    }
    pub(super) fn remove_backdrop(
        &mut self,
        id: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.read_only || self.backdrops.loading {
            return;
        }
        match self.backdrops.service.remove(&id) {
            Ok(()) => self.refresh_backdrops(),
            Err(error) => self.status = error.to_string(),
        }
        window.focus(&self.focus, cx);
    }
    pub(super) fn choose_backdrops(&mut self, cx: &mut Context<Self>) {
        if self.read_only || self.backdrops.loading {
            return;
        }
        let paths = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: true,
            prompt: Some(self.t("look.picture.add").into()),
        });
        cx.spawn(async move |this, cx| match paths.await {
            Ok(Ok(Some(paths))) => {
                let _ = this.update(cx, |this, cx| this.add_backdrops(paths, cx));
            }
            Ok(Ok(None)) => {}
            error => {
                let _ = this.update(cx, |this, cx| {
                    this.status = format!("Could not open picture picker: {error:?}");
                    cx.notify();
                });
            }
        })
        .detach();
    }
    pub(super) fn add_backdrops(&mut self, paths: Vec<PathBuf>, cx: &mut Context<Self>) {
        if self.read_only || self.backdrops.loading || paths.is_empty() {
            return;
        }
        self.backdrops.loading = true;
        self.status.clear();
        let service = self.backdrops.service.clone();
        let theme = self.backdrop_theme().to_owned();
        cx.spawn(async move |this, cx| {
            let result = cx
                .background_executor()
                .spawn(async move {
                    let added = service.add(&paths, &theme)?;
                    Ok::<_, anyhow::Error>((added, service.snapshot()?))
                })
                .await;
            let _ =
                this.update(cx, |this, cx| {
                    this.backdrops.loading = false;
                    match result {
                        Ok((added, snapshot)) => {
                            this.backdrops.apply(snapshot);
                            let mut words = Vec::new();
                            if added.bad > 0 {
                                words.push(
                                    this.t("look.picture.bad")
                                        .replace("{count}", &added.bad.to_string()),
                                );
                            }
                            if added.left > 0 {
                                words.push(this.t("look.picture.full").replace(
                                    "{most}",
                                    &scoria::backdrops::MAX_PICTURES.to_string(),
                                ));
                            }
                            this.status = words.join(" ");
                        }
                        Err(error) => {
                            this.status = error.to_string();
                            this.refresh_backdrops();
                        }
                    }
                    cx.notify();
                });
        })
        .detach();
        cx.notify();
    }
    pub(super) fn backdrop_settings(&self, cx: &Context<Self>) -> AnyElement {
        let p = self.palette();
        let selected = self.backdrops.picks[self.backdrop_theme()]
            .as_str()
            .unwrap_or_default();
        let mut tiles = vec![self.button(
            "backdrop-none",
            self.t("look.picture.none"),
            Command::BackdropPick(String::new()),
            cx,
        )];
        for item in &self.backdrops.items {
            let Some(id) = item["id"].as_str() else {
                continue;
            };
            let choose = id.to_owned();
            let key_choose = choose.clone();
            let remove = id.to_owned();
            tiles.push(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(3.))
                    .child(
                        div()
                            .id(SharedString::from(format!("backdrop-{id}")))
                            .focusable()
                            .tab_stop(true)
                            .size(px(52.))
                            .rounded(px(12.))
                            .overflow_hidden()
                            .cursor_pointer()
                            .border_2()
                            .border_color(rgb(if selected == id { p.text } else { p.border }))
                            .role(Role::RadioButton)
                            .aria_label(self.t("look.picture.own"))
                            .aria_toggled(if selected == id {
                                Toggled::True
                            } else {
                                Toggled::False
                            })
                            .when_some(self.backdrops.thumbs.get(id), |s, image| {
                                s.child(img(image.clone()).size_full().object_fit(ObjectFit::Cover))
                            })
                            .on_click(cx.listener(move |this, _, window, cx| {
                                this.command(Command::BackdropPick(choose.clone()), window, cx)
                            }))
                            .on_key_down(cx.listener(
                                move |this, event: &KeyDownEvent, window, cx| {
                                    if matches!(event.keystroke.key.as_str(), "enter" | "space") {
                                        cx.stop_propagation();
                                        this.command(
                                            Command::BackdropPick(key_choose.clone()),
                                            window,
                                            cx,
                                        );
                                    }
                                },
                            )),
                    )
                    .child(self.button(
                        format!("remove-backdrop-{id}"),
                        "×",
                        Command::BackdropRemove(remove),
                        cx,
                    ))
                    .into_any_element(),
            );
        }
        if self.backdrops.items.len() < scoria::backdrops::MAX_PICTURES {
            tiles.push(self.button(
                "add-backdrop",
                self.t("look.picture.add"),
                Command::BackdropFiles,
                cx,
            ));
        }
        self.block(vec![
            self.label(self.t("settings.look.picture")),
            self.hint(format!(
                "{} · {}",
                self.t(&format!("settings.look.{}", self.prefs.theme)),
                self.t(if selected.is_empty() {
                    "look.picture.none"
                } else {
                    "look.picture.own"
                })
            )),
            div()
                .id("backdrop-files")
                .flex()
                .flex_wrap()
                .items_center()
                .gap(px(12.))
                .on_drop(cx.listener(|this, paths: &ExternalPaths, _, cx| {
                    cx.stop_propagation();
                    this.add_backdrops(paths.paths().to_vec(), cx);
                }))
                .children(tiles)
                .into_any_element(),
        ])
    }
}
