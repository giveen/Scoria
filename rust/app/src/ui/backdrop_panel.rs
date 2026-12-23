use super::*;
use scoria::backdrops::{Backdrops, Snapshot};

pub(super) struct BackdropUi {
    pub service: Arc<Backdrops>,
    pub items: Vec<Value>,
    picks: Value,
    thumbs: BTreeMap<String, Arc<gpui::Image>>,
    pictures: BTreeMap<String, Arc<gpui::Image>>,
    loading: bool,
    focus: [FocusHandle; scoria::backdrops::MAX_PICTURES + 1],
    remove_focus: [FocusHandle; scoria::backdrops::MAX_PICTURES],
    none: std::cell::RefCell<Option<(u32, u32, Arc<RenderImage>)>>,
}
impl BackdropUi {
    fn picked(&self, theme: &str) -> &str {
        self.picks[theme]
            .as_str()
            .filter(|id| self.items.iter().any(|item| item["id"] == *id))
            .unwrap_or_default()
    }
    pub fn new(store: Store, profile: PathBuf, cx: &mut Context<Scoria>) -> Self {
        Self {
            service: Arc::new(Backdrops::new(store, vec![profile])),
            items: Vec::new(),
            picks: Value::Null,
            thumbs: BTreeMap::new(),
            pictures: BTreeMap::new(),
            loading: false,
            focus: std::array::from_fn(|_| cx.focus_handle()),
            remove_focus: std::array::from_fn(|_| cx.focus_handle()),
            none: std::cell::RefCell::new(None),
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
    pub(super) fn backdrop_settings(&self, window: &Window, cx: &Context<Self>) -> AnyElement {
        let p = self.palette();
        let ground = self.chat_palette().surface;
        let selected = self.backdrops.picked(self.backdrop_theme());
        let mut tiles = vec![];
        let ids: Vec<_> = std::iter::once("")
            .chain(
                self.backdrops
                    .items
                    .iter()
                    .filter_map(|item| item["id"].as_str()),
            )
            .take(scoria::backdrops::MAX_PICTURES + 1)
            .collect();
        for (index, id) in ids.iter().copied().enumerate() {
            let checked = selected == id;
            let focus = self.backdrops.focus[index].clone();
            let mut tile = div()
                .id(SharedString::from(if id.is_empty() {
                    "backdrop-none".into()
                } else {
                    format!("backdrop-{id}")
                }))
                .track_focus(&focus)
                .tab_stop(checked)
                .size(design(38.))
                .rounded(design(9.))
                .overflow_hidden()
                .bg(rgb(ground))
                .border(design(1.))
                .border_color(rgba((p.text << 8) | 41))
                .cursor_pointer()
                .role(Role::RadioButton)
                .aria_label(self.t(if id.is_empty() {
                    "look.picture.none"
                } else {
                    "look.picture.own"
                }))
                .aria_toggled(if checked {
                    Toggled::True
                } else {
                    Toggled::False
                });
            if checked {
                tile = tile.shadow(vec![
                    BoxShadow::new(px(0.), px(0.), rgb(p.accent).into())
                        .spread_radius(size_ui::pixels(4., window)),
                    BoxShadow::new(px(0.), px(0.), rgb(ground).into())
                        .spread_radius(size_ui::pixels(2., window)),
                ]);
            }
            if id.is_empty() {
                let key = (ground, p.text);
                if self
                    .backdrops
                    .none
                    .borrow()
                    .as_ref()
                    .is_none_or(|(bg, fg, _)| (*bg, *fg) != key)
                {
                    let svg = format!(
                        "<svg xmlns=\"http://www.w3.org/2000/svg\" width=\"38\" height=\"38\" viewBox=\"0 0 38 38\"><path d=\"M0 0L38 38\" stroke=\"#{:06x}\" stroke-opacity=\".22\" stroke-width=\"1.2\"/></svg>",
                        p.text
                    );
                    if let Ok(image) = cx.svg_renderer().render_single_frame(svg.as_bytes(), 1.) {
                        *self.backdrops.none.borrow_mut() = Some((ground, p.text, image));
                    }
                }
                if let Some((_, _, image)) = self.backdrops.none.borrow().as_ref() {
                    tile = tile.child(img(image.clone()).size_full().rounded(design(9.)));
                }
            } else if let Some(image) = self.backdrops.thumbs.get(id) {
                tile = tile.child(
                    img(image.clone())
                        .size_full()
                        .rounded(design(9.))
                        .object_fit(ObjectFit::Cover),
                );
            }
            let choose = id.to_owned();
            tile = tile
                .on_click(cx.listener(move |this, _, window, cx| {
                    window.focus(&focus, cx);
                    this.command(Command::BackdropPick(choose.clone()), window, cx);
                }))
                .on_key_down(cx.listener(|this, event: &KeyDownEvent, window, cx| {
                    let key = match event.keystroke.key.as_str() {
                        "right" => "ArrowRight",
                        "left" => "ArrowLeft",
                        "up" => "ArrowUp",
                        "down" => "ArrowDown",
                        _ => return,
                    };
                    let ids: Vec<_> = std::iter::once("")
                        .chain(
                            this.backdrops
                                .items
                                .iter()
                                .filter_map(|item| item["id"].as_str()),
                        )
                        .take(scoria::backdrops::MAX_PICTURES + 1)
                        .collect();
                    let picked = this.backdrops.picked(this.backdrop_theme());
                    if let Some(next) = scoria::backdrops::next_tile(&ids, picked, key, true) {
                        let at = ids.iter().position(|id| *id == next).unwrap_or(0);
                        let next = next.to_owned();
                        window.focus(&this.backdrops.focus[at], cx);
                        this.command(Command::BackdropPick(next), window, cx);
                        cx.stop_propagation();
                    }
                }));
            let mut item = div()
                .relative()
                .group("picture-item")
                .flex_shrink_0()
                .child(tile);
            if index > 0 {
                let remove = id.to_owned();
                let remove_focus = self.backdrops.remove_focus[index - 1].clone();
                let visible = remove_focus.is_focused(window)
                    || self.backdrops.focus[index].is_focused(window);
                item = item.child(
                    div()
                        .id(SharedString::from(format!("remove-backdrop-{id}")))
                        .absolute()
                        .top(design(-6.))
                        .right(design(-6.))
                        .size(design(18.))
                        .rounded_full()
                        .track_focus(&remove_focus)
                        .tab_stop(true)
                        .role(Role::Button)
                        .aria_label(self.t("look.picture.remove"))
                        .flex()
                        .items_center()
                        .justify_center()
                        .text_size(design(14.))
                        .bg(rgba(0x141414db))
                        .text_color(rgb(0xffffff))
                        .opacity(if visible { 1. } else { 0. })
                        .group_hover("picture-item", |style| style.opacity(1.))
                        .cursor_pointer()
                        .on_click(cx.listener(move |this, _, window, cx| {
                            cx.stop_propagation();
                            this.command(Command::BackdropRemove(remove.clone()), window, cx);
                        }))
                        .child(
                            svg()
                                .path("settings-close.svg")
                                .size(design(12.))
                                .text_color(rgb(0xffffff)),
                        ),
                );
            }
            tiles.push(item.into_any_element());
        }
        if self.backdrops.items.len() < scoria::backdrops::MAX_PICTURES {
            tiles.push(
                div()
                    .id("add-backdrop")
                    .focusable()
                    .tab_stop(true)
                    .role(Role::Button)
                    .aria_label(self.t("look.picture.add"))
                    .size(design(38.))
                    .rounded(design(9.))
                    .bg(rgba((p.text << 8) | 13))
                    .border(design(1.))
                    .border_color(rgba((p.text << 8) | 41))
                    .flex()
                    .items_center()
                    .justify_center()
                    .text_size(design(20.))
                    .text_color(rgb(p.muted))
                    .cursor_pointer()
                    .on_click(cx.listener(|this, _, window, cx| {
                        this.command(Command::BackdropFiles, window, cx)
                    }))
                    .child("+")
                    .into_any_element(),
            );
        }
        let theme = if self.prefs.theme == "basalt" {
            "basalt"
        } else {
            self.backdrop_theme()
        };
        self.block(vec![
            div()
                .flex()
                .justify_between()
                .items_baseline()
                .gap(design(16.))
                .child(self.label(self.t("settings.look.picture")))
                .child(
                    div()
                        .flex()
                        .gap(design(6.))
                        .text_size(design(13.))
                        .child(self.hint(self.t(&format!("settings.look.{theme}"))))
                        .child(self.hint("·"))
                        .child(
                            div()
                                .text_color(rgb(p.text))
                                .font_weight(FontWeight::MEDIUM)
                                .child(self.t(if selected.is_empty() {
                                    "look.picture.none"
                                } else {
                                    "look.picture.own"
                                })),
                        ),
                )
                .into_any_element(),
            div()
                .id("backdrop-files")
                .role(Role::RadioGroup)
                .aria_label(self.t("settings.look.picture"))
                .flex()
                .flex_wrap()
                .items_center()
                .gap_x(design(10.))
                .gap_y(design(12.))
                .mt(design(8.))
                .py(design(4.))
                .on_drop(cx.listener(|this, paths: &ExternalPaths, _, cx| {
                    cx.stop_propagation();
                    this.add_backdrops(paths.paths().to_vec(), cx);
                }))
                .children(tiles)
                .into_any_element(),
        ])
    }
}
