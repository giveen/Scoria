use super::*;
use crate::native_window::{self, PhotoPlacement};
use scoria::photo::{self, Item, Size};
use std::collections::BTreeSet;

enum Thumb {
    Loading,
    Ready(Arc<RenderImage>),
    Failed,
}
#[derive(Clone, PartialEq)]
struct Scope {
    chat: Option<String>,
    draft: u64,
    locked: bool,
    unlocked: bool,
    changing: bool,
}
pub(super) struct PhotoUi {
    scope: Option<Scope>,
    thumbs: BTreeMap<String, Thumb>,
    allowed: BTreeSet<String>,
    generation: u64,
    cancel: Arc<AtomicBool>,
    opening: Arc<AtomicBool>,
    guard: Arc<AtomicBool>,
    lease: u64,
    loading: bool,
    window: Option<WindowHandle<PhotoViewer>>,
    inline: Option<Entity<PhotoViewer>>,
    privacy: Option<native_window::PhotoPrivacy>,
}
impl Default for PhotoUi {
    fn default() -> Self {
        Self {
            scope: None,
            thumbs: BTreeMap::new(),
            allowed: BTreeSet::new(),
            generation: 0,
            cancel: Arc::new(AtomicBool::new(false)),
            opening: Arc::new(AtomicBool::new(false)),
            guard: Arc::new(AtomicBool::new(false)),
            lease: 0,
            loading: false,
            window: None,
            inline: None,
            privacy: None,
        }
    }
}
impl Drop for PhotoUi {
    fn drop(&mut self) {
        self.privacy.take();
        self.guard.store(false, Ordering::Release);
        self.cancel.store(true, Ordering::Release);
        self.opening.store(true, Ordering::Release);
    }
}
impl PhotoUi {
    pub fn active(&self) -> bool {
        self.loading || self.window.is_some() || self.inline.is_some()
    }
}

pub(crate) struct PhotoViewer {
    owner: WeakEntity<Scoria>,
    registry: std::rc::Weak<std::cell::RefCell<quick_panel::Desktop>>,
    owner_window: AnyWindowHandle,
    lease: u64,
    chat: Option<String>,
    items: Vec<Item>,
    index: usize,
    image: Option<Arc<RenderImage>>,
    natural: Size,
    placement: PhotoPlacement,
    focus: FocusHandle,
    labels: (String, String, String, String),
    dark: bool,
    error: String,
    loading: bool,
    generation: u64,
    cancel: Arc<AtomicBool>,
    guard: Arc<AtomicBool>,
    protection: Arc<AtomicBool>,
    interceptor: Option<Subscription>,
    popup: bool,
    theme: String,
    opener: Option<FocusHandle>,
    closed: bool,
}
impl PhotoViewer {
    fn install_inline(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let view = cx.entity().downgrade();
        let handle = window.window_handle();
        self.interceptor = Some(cx.intercept_keystrokes(move |event, window, cx| {
            if window.window_handle() != handle {
                return;
            }
            let key = event.keystroke.key.as_str();
            if !matches!(key, "escape" | "left" | "right" | "home" | "end") {
                return;
            }
            let _ = view.update(cx, |this, cx| {
                if this.closed {
                    return;
                }
                match key {
                    "escape" => this.close(true, window, cx),
                    "left" => this.turn(this.index.saturating_sub(1), window, cx),
                    "right" => this.turn(this.index + 1, window, cx),
                    "home" => this.turn(0, window, cx),
                    _ => this.turn(this.items.len() - 1, window, cx),
                }
            });
            window.prevent_default();
            cx.stop_propagation();
        }));
        cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor()
                    .timer(Duration::from_millis(100))
                    .await;
                let result = this.update_in(cx, |this, window, cx| {
                    if this.closed {
                        return true;
                    }
                    let visible = window.is_visible()
                        && this.owner.upgrade().is_some_and(|owner| {
                            let owner = owner.read(cx);
                            owner.photo.lease == this.lease
                                && owner.active == this.chat
                                && !owner.quick.deleting
                        });
                    if !this.valid(cx) || !visible {
                        this.close(false, window, cx);
                        true
                    } else {
                        false
                    }
                });
                if result.unwrap_or(true) {
                    break;
                }
            }
        })
        .detach();
    }
    fn main_view(&self, window: &mut Window, cx: &Context<Self>) -> AnyElement {
        let size = window.viewport_size();
        let zoom = f64::from(size_ui::zoom(window));
        let mut target = photo::main_target(
            Size {
                width: f64::from(size.width) / zoom,
                height: f64::from(size.height) / zoom,
            },
            if cfg!(target_os = "linux") { 0. } else { 36. },
            self.natural,
        );
        for area in [&mut target.frame, &mut target.image] {
            area.x *= zoom;
            area.y *= zoom;
            area.width *= zoom;
            area.height *= zoom;
        }
        let light = self.theme == "light" || (self.theme == "system" && !self.dark);
        let (bg, fg, veil) = if light {
            (0xffffff, 0x000000, 0x00000033)
        } else if self.dark {
            (0x191919, 0xffffff, 0x00000080)
        } else {
            (0x151a1f, 0xe9ecee, 0x080a0c94)
        };
        let item = &self.items[self.index];
        div()
            .absolute()
            .inset_0()
            .occlude()
            .bg(rgba(veil))
            .font_family(if cfg!(target_os = "linux") {
                "Noto Sans"
            } else if cfg!(target_os = "windows") {
                "Segoe UI"
            } else {
                ".SystemUIFont"
            })
            .text_size(design(14.))
            .text_color(rgba((fg << 8) | 217))
            .track_focus(&self.focus)
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, _, window, cx| this.close(true, window, cx)),
            )
            .child(
                div()
                    .absolute()
                    .left(px(target.frame.x as f32))
                    .top(px(target.frame.y as f32))
                    .w(px(target.frame.width as f32))
                    .h(px(target.frame.height as f32))
                    .rounded(design(18.))
                    .bg(rgb(bg))
                    .border_color(rgba(if self.dark { 0x00000080 } else { 0x1e30581a }))
                    .shadow(vec![BoxShadow {
                        color: rgba(0x00000066).into(),
                        offset: point(px(0.), size_ui::pixels(18., window)),
                        blur_radius: size_ui::pixels(50., window),
                        spread_radius: px(0.),
                        inset: false,
                    }])
                    .flex()
                    .flex_col()
                    .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                    .child(
                        div()
                            .absolute()
                            .inset_0()
                            .rounded(design(18.))
                            .border(design(1.))
                            .border_color(rgba(if self.dark { 0x00000080 } else { 0x1e30581a })),
                    )
                    .child(
                        div()
                            .h(design(44.))
                            .flex_shrink_0()
                            .px(design(18.))
                            .flex()
                            .items_center()
                            .font_weight(FontWeight::SEMIBOLD)
                            .child(div().truncate().child(if item.name.is_empty() {
                                self.labels.0.clone()
                            } else {
                                item.name.clone()
                            })),
                    )
                    .child(
                        div()
                            .h(px(target.image.height as f32))
                            .flex_shrink_0()
                            .flex()
                            .items_center()
                            .justify_center()
                            .when_some(self.image.clone(), |s, image| {
                                s.child(
                                    img(image)
                                        .w(px(target.image.width as f32))
                                        .h(px(target.image.height as f32))
                                        .object_fit(ObjectFit::Contain)
                                        .rounded(design(8.)),
                                )
                            })
                            .when(self.image.is_none(), |s| {
                                s.child(if self.loading {
                                    "Loading photo…".into()
                                } else {
                                    self.error.clone()
                                })
                            }),
                    )
                    .child(
                        div()
                            .h(design(44.))
                            .flex_shrink_0()
                            .mx(design(14.))
                            .gap(design(10.))
                            .flex()
                            .items_center()
                            .child(div().flex().items_center().when(self.items.len() > 1, |s| {
                                s.child(self.button(
                                    "photo-previous",
                                    "‹".into(),
                                    self.index > 0,
                                    Some(self.index.saturating_sub(1)),
                                    cx,
                                ))
                                .child(
                                    div()
                                        .text_size(design(12.5))
                                        .text_color(rgba((fg << 8) | 140))
                                        .child(format!(
                                            "{} / {}",
                                            self.index + 1,
                                            self.items.len()
                                        )),
                                )
                                .child(self.button(
                                    "photo-next",
                                    "›".into(),
                                    self.index + 1 < self.items.len(),
                                    Some(self.index + 1),
                                    cx,
                                ))
                            }))
                            .child(div().flex_1().min_w_0().flex().justify_center().when_some(
                                photo::source_link(&item.href),
                                |s, (url, label)| {
                                    s.child(
                                        div()
                                            .id("photo-source")
                                            .role(Role::Link)
                                            .focusable()
                                            .tab_stop(true)
                                            .cursor_pointer()
                                            .text_size(design(12.))
                                            .rounded(design(6.))
                                            .px(design(7.))
                                            .py(design(3.))
                                            .bg(rgba((fg << 8) | 15))
                                            .child(label)
                                            .on_click({
                                                let url = url.clone();
                                                move |_, _, cx| cx.open_url(&url)
                                            })
                                            .on_key_down(
                                                move |event: &KeyDownEvent, window, cx| {
                                                    if event.keystroke.key == "enter" {
                                                        cx.open_url(&url);
                                                        window.prevent_default();
                                                        cx.stop_propagation();
                                                    }
                                                },
                                            ),
                                    )
                                },
                            ))
                            .child(self.button(
                                "photo-close",
                                self.labels.1.clone(),
                                true,
                                None,
                                cx,
                            )),
                    ),
            )
            .into_any_element()
    }
    fn valid(&self, _cx: &App) -> bool {
        !self.closed
            && self.guard.load(Ordering::Acquire)
            && !self.protection.load(Ordering::Acquire)
            && self.owner.upgrade().is_some()
    }
    fn close(&mut self, focus: bool, window: &mut Window, cx: &mut Context<Self>) {
        if self.closed {
            return;
        }
        self.closed = true;
        self.guard.store(false, Ordering::Release);
        self.cancel.store(true, Ordering::Release);
        if let Some(image) = self.image.take() {
            cx.drop_image(image, Some(window));
        }
        let owner = self.owner.clone();
        let registry = self.registry.clone();
        let lease = self.lease;
        let parent = self.owner_window;
        let handle = window.window_handle();
        if self.popup {
            window.remove_window();
        } else {
            if let Some(opener) = &self.opener {
                window.focus(opener, cx);
            }
            window.refresh();
            cx.notify();
        }
        let popup = self.popup;
        cx.defer(move |cx| {
            // An editable pane can have been handed off or dropped before its viewer closes.
            if let Some(registry) = registry.upgrade() {
                registry
                    .borrow_mut()
                    .photos
                    .retain(|(photo, _)| *photo != handle);
            }
            let _ = owner.update(cx, |owner, cx| {
                if owner.photo.lease == lease {
                    owner.photo.window = None;
                    owner.photo.inline = None;
                    owner.photo.privacy = None;
                    owner.photo.loading = false;
                    owner.photo.lease = owner.photo.lease.wrapping_add(1);
                    cx.notify();
                }
            });
            if !popup {
                let _ = parent.update(cx, |_, window, _| window.refresh());
            }
            if focus && popup {
                let _ = parent.update(cx, |_, window, cx| {
                    if window.is_visible() {
                        native_window::activate_photo_owner(window);
                        cx.activate(true);
                    }
                });
            }
        });
    }
    fn place(
        &self,
        natural: Size,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> anyhow::Result<()> {
        if !self.popup {
            window.focus(&self.focus, cx);
            window.refresh();
            return Ok(());
        }
        let frame = photo::frame(
            natural,
            photo::maximum(
                self.placement.area,
                self.placement.scale * self.placement.zoom,
            ),
        );
        let bounds = photo::placement(
            self.placement.area,
            self.placement.owner,
            frame,
            self.placement.scale * self.placement.zoom,
        );
        native_window::photo_window(window, bounds, self.placement, true)?;
        window.focus(&self.focus, cx);
        window.refresh();
        Ok(())
    }
    fn sharpen(&self, natural: Size, cx: &mut Context<Self>) {
        let Some(url) = photo::sharper(&self.items[self.index].url) else {
            return;
        };
        let item = Item {
            url,
            ..self.items[self.index].clone()
        };
        let cancel = self.cancel.clone();
        let generation = self.generation;
        cx.spawn(async move |this, cx| {
            let result =
                cx.background_executor()
                    .spawn(async move {
                        photo::load(std::path::Path::new(""), None, &item, None, &cancel)
                    })
                    .await;
            if let Ok(decoded) = result {
                let _ = this.update_in(cx, |this, window, cx| {
                    if this.generation == generation
                        && this.valid(cx)
                        && decoded.natural.width > natural.width
                    {
                        if let Some(image) = this.image.take() {
                            cx.drop_image(image, Some(window));
                        }
                        this.image = Some(Arc::new(RenderImage::new(decoded.frames)));
                        this.natural = decoded.natural;
                        cx.notify();
                    }
                });
            }
        })
        .detach();
    }
    fn turn(&mut self, index: usize, window: &mut Window, cx: &mut Context<Self>) {
        if index >= self.items.len() || index == self.index || !self.valid(cx) {
            return;
        }
        self.index = index;
        self.generation = self.generation.wrapping_add(1);
        self.cancel.store(true, Ordering::Release);
        self.cancel = Arc::new(AtomicBool::new(false));
        if let Some(image) = self.image.take() {
            cx.drop_image(image, Some(window));
        }
        self.error.clear();
        self.loading = true;
        let Some(owner) = self.owner.upgrade() else {
            return;
        };
        let access = if self.popup {
            self.owner_window
                .update(cx, |_, _, cx| owner.read(cx).photo_access())
                .unwrap_or_else(Err)
        } else {
            owner.read(cx).photo_access()
        };
        let (profile, chat, key) = match access {
            Ok(access) => access,
            Err(error) => {
                self.error = error.to_string();
                self.loading = false;
                cx.notify();
                return;
            }
        };
        let item = self.items[index].clone();
        let cancel = self.cancel.clone();
        let generation = self.generation;
        cx.spawn(async move |this, cx| {
            let result = cx
                .background_executor()
                .spawn(async move {
                    photo::load(&profile, chat.as_deref(), &item, key.as_ref(), &cancel)
                })
                .await;
            let _ = this.update_in(cx, |this, window, cx| {
                if this.generation != generation || !this.valid(cx) {
                    return;
                }
                this.loading = false;
                match result {
                    Ok(decoded) => {
                        this.natural = decoded.natural;
                        this.image = Some(Arc::new(RenderImage::new(decoded.frames)));
                        if let Err(error) = this.place(decoded.natural, window, cx) {
                            this.error = error.to_string();
                        }
                        this.sharpen(decoded.natural, cx);
                    }
                    Err(error) => {
                        this.error = error.to_string();
                        let item = &this.items[this.index];
                        let _ = this.place(
                            Size {
                                width: item.width,
                                height: item.height,
                            },
                            window,
                            cx,
                        );
                    }
                }
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }
    fn button(
        &self,
        id: &'static str,
        label: String,
        enabled: bool,
        index: Option<usize>,
        cx: &Context<Self>,
    ) -> AnyElement {
        div()
            .id(id)
            .role(Role::Button)
            .aria_label(match id {
                "photo-previous" => self.labels.2.clone(),
                "photo-next" => self.labels.3.clone(),
                _ => label.clone(),
            })
            .focusable()
            .tab_stop(enabled)
            .h(design(28.))
            .px(design(12.))
            .when(!self.popup && index.is_some(), |s| {
                s.w(design(28.)).px(design(0.)).flex_shrink_0()
            })
            .rounded(design(7.))
            .flex()
            .items_center()
            .justify_center()
            .text_size(design(13.))
            .when(index.is_none(), |s| {
                s.when(!self.popup, |s| {
                    s.h(design(30.))
                        .px(design(14.))
                        .rounded(design(999.))
                        .bg(linear_gradient(
                            180.,
                            linear_color_stop(
                                rgba(
                                    if self.theme == "light"
                                        || (self.theme == "system" && !self.dark)
                                    {
                                        0x2882ff4d
                                    } else {
                                        0x3c8efff0
                                    },
                                ),
                                0.,
                            ),
                            linear_color_stop(
                                rgba(
                                    if self.theme == "light"
                                        || (self.theme == "system" && !self.dark)
                                    {
                                        0x146ef53d
                                    } else {
                                        0x1c70f0e6
                                    },
                                ),
                                1.,
                            ),
                        ))
                        .text_color(rgb(
                            if self.theme == "light" || (self.theme == "system" && !self.dark) {
                                0x0e4ebe
                            } else {
                                0xffffff
                            },
                        ))
                })
                .border(design(1.))
                .border_color(rgba(if self.dark { 0xffffff33 } else { 0x00000033 }))
                .font_weight(FontWeight::MEDIUM)
            })
            .opacity(if enabled { 1. } else { 0.28 })
            .when(enabled, |s| s.cursor_pointer())
            .hover(|s| s.bg(rgba(0x80808020)))
            .on_click(cx.listener(move |this, _, window, cx| {
                if enabled {
                    if let Some(index) = index {
                        this.turn(index, window, cx)
                    } else {
                        this.close(true, window, cx)
                    }
                }
            }))
            .on_key_down(cx.listener(move |this, event: &KeyDownEvent, window, cx| {
                if enabled && matches!(event.keystroke.key.as_str(), "enter" | "space") {
                    if let Some(index) = index {
                        this.turn(index, window, cx)
                    } else {
                        this.close(true, window, cx)
                    }
                    window.prevent_default();
                    cx.stop_propagation();
                }
            }))
            .when(!self.popup && index.is_some(), |s| {
                s.child(
                    svg()
                        .path(if id == "photo-previous" {
                            "photo-previous.svg"
                        } else {
                            "photo-next.svg"
                        })
                        .size(design(14.)),
                )
            })
            .when(self.popup || index.is_none(), |s| s.child(label))
            .into_any_element()
    }
}
impl Drop for PhotoViewer {
    fn drop(&mut self) {
        self.cancel.store(true, Ordering::Release);
    }
}
impl Render for PhotoViewer {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if !self.valid(cx) {
            self.close(false, window, cx);
            return div().size_full().into_any_element();
        }
        let next_zoom = f64::from(size_ui::resolved(window, cx));
        if self.popup && (next_zoom - self.placement.zoom).abs() > 0.001 {
            let previous = self.placement;
            self.placement.zoom = next_zoom;
            if let Err(error) = self.place(self.natural, window, cx) {
                self.placement = previous;
                self.error = error.to_string();
            }
        }
        window.set_rem_size(px(16.
            * if self.popup {
                self.placement.zoom as f32
            } else {
                next_zoom as f32
            }));
        if !self.popup {
            return self.main_view(window, cx);
        }
        let bg = if self.dark { 0x191919 } else { 0xffffff };
        let fg = if self.dark { 0xffffff } else { 0x000000 };
        let item = &self.items[self.index];
        div()
            .size_full()
            .font_family(if cfg!(target_os = "linux") {
                "Noto Sans"
            } else if cfg!(target_os = "windows") {
                "Segoe UI"
            } else {
                ".SystemUIFont"
            })
            .text_size(design(14.))
            .pt(design(30.))
            .px(design(50.))
            .pb(design(70.))
            .track_focus(&self.focus)
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, _, window, cx| this.close(true, window, cx)),
            )
            .child(
                div()
                    .size_full()
                    .flex()
                    .flex_col()
                    .rounded(design(18.))
                    .bg(rgb(bg))
                    .text_color(rgba((fg << 8) | 217))
                    .border(design(1.))
                    .border_color(rgba(if self.dark { 0x00000080 } else { 0x1e30581a }))
                    .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                    .child(
                        div()
                            .h(design(44.))
                            .flex_shrink_0()
                            .flex()
                            .items_center()
                            .px(design(18.))
                            .font_weight(FontWeight::SEMIBOLD)
                            .child(div().truncate().child(if item.name.is_empty() {
                                self.labels.0.clone()
                            } else {
                                item.name.clone()
                            })),
                    )
                    .child(
                        div()
                            .flex_1()
                            .min_h_0()
                            .px(design(14.))
                            .pb(design(14.))
                            .flex()
                            .items_center()
                            .justify_center()
                            .when_some(self.image.clone(), |s, image| {
                                s.child(
                                    img(image)
                                        .w(design(self.natural.width as f32))
                                        .h(design(self.natural.height as f32))
                                        .max_w_full()
                                        .max_h_full()
                                        .object_fit(ObjectFit::Contain)
                                        .rounded(design(8.)),
                                )
                            })
                            .when(self.image.is_none(), |s| {
                                s.child(if self.loading {
                                    "Loading photo…".into()
                                } else {
                                    self.error.clone()
                                })
                            }),
                    )
                    .child(
                        div()
                            .h(design(52.))
                            .flex_shrink_0()
                            .mx(design(14.))
                            .border_t(design(1.))
                            .border_color(rgba((fg << 8) | 23))
                            .flex()
                            .items_center()
                            .justify_between()
                            .child(div().flex().items_center().when(self.items.len() > 1, |s| {
                                s.child(self.button(
                                    "photo-previous",
                                    "‹".into(),
                                    self.index > 0,
                                    Some(self.index.saturating_sub(1)),
                                    cx,
                                ))
                                .child(div().text_size(design(12.5)).child(format!(
                                    "{} / {}",
                                    self.index + 1,
                                    self.items.len()
                                )))
                                .child(self.button(
                                    "photo-next",
                                    "›".into(),
                                    self.index + 1 < self.items.len(),
                                    Some(self.index + 1),
                                    cx,
                                ))
                            }))
                            .child(self.button(
                                "photo-close",
                                self.labels.1.clone(),
                                true,
                                None,
                                cx,
                            )),
                    ),
            )
            .into_any_element()
    }
}

impl Scoria {
    fn photo_scope(&self) -> Scope {
        let locked = self.active.as_ref().is_some_and(|id| {
            self.library
                .chats
                .iter()
                .any(|chat| &chat.id == id && chat.extra.contains_key("lock"))
        });
        Scope {
            chat: self.active.clone(),
            draft: self.draft_epoch,
            locked,
            unlocked: self
                .active
                .as_ref()
                .is_some_and(|id| self.unlocked.contains_key(id)),
            changing: self.protection_changing.load(Ordering::Acquire),
        }
    }
    fn photo_access(
        &self,
    ) -> anyhow::Result<(PathBuf, Option<String>, Option<scoria::crypto::SecretKey>)> {
        anyhow::ensure!(
            !self.protection_changing.load(Ordering::Acquire),
            "Wait for chat protection to finish"
        );
        let chat = self
            .active
            .as_ref()
            .and_then(|id| self.library.chats.iter().find(|chat| &chat.id == id));
        let key =
            if let Some(chat) = chat.filter(|chat| chat.extra.contains_key("lock")) {
                let (key, _) = self
                    .unlocked
                    .get(&chat.id)
                    .ok_or_else(|| anyhow::anyhow!("Unlock the chat to view its pictures"))?;
                chat.extra["lock"]
                    .get("pictures")
                    .map(|sealed| {
                        let sealed = serde_json::from_value(sealed.clone())?;
                        let value = key.open(&sealed)?;
                        scoria::crypto::SecretKey::from_base64(value["key"].as_str().ok_or_else(
                            || anyhow::anyhow!("The protected picture key is missing"),
                        )?)
                    })
                    .transpose()?
            } else {
                None
            };
        Ok((self.profile.clone(), self.active.clone(), key))
    }
    pub(crate) fn close_photo(&mut self, focus: bool, cx: &mut Context<Self>) {
        self.photo.privacy = None;
        self.photo.guard.store(false, Ordering::Release);
        self.photo.opening.store(true, Ordering::Release);
        self.photo.opening = Arc::new(AtomicBool::new(false));
        self.photo.lease = self.photo.lease.wrapping_add(1);
        self.photo.loading = false;
        if let Some(handle) = self.photo.window.take() {
            let _ = handle.update(cx, |photo, window, cx| photo.close(focus, window, cx));
        }
        if let Some(view) = self.photo.inline.take() {
            let handle = view.read(cx).owner_window;
            cx.defer(move |cx| {
                let _ = handle.update(cx, |_, window, cx| {
                    view.update(cx, |photo, cx| photo.close(focus, window, cx))
                });
            });
        }
    }
    pub(crate) fn close_window_photos(&mut self, focus: bool, cx: &mut Context<Self>) {
        self.close_photo(focus, cx);
        if let Some(split) = &self.split {
            split.update(cx, |pane, cx| pane.close_window_photos(focus, cx));
        }
    }
    pub(super) fn window_photo_active(&self, cx: &App) -> bool {
        self.photo.active()
            || self
                .split
                .as_ref()
                .is_some_and(|split| split.read(cx).window_photo_active(cx))
    }
    fn inline_photo(&self, cx: &App) -> Option<Entity<PhotoViewer>> {
        self.photo
            .inline
            .as_ref()
            .filter(|view| view.read(cx).valid(cx))
            .cloned()
            .or_else(|| {
                self.split
                    .as_ref()
                    .and_then(|pane| pane.read(cx).inline_photo(cx))
            })
    }
    pub(super) fn photo_layer(&self, cx: &Context<Self>) -> AnyElement {
        if let Some(view) = self.inline_photo(cx) {
            view.into_any_element()
        } else {
            self.photo_veil(cx)
        }
    }
    pub(super) fn photo_candidates(
        &self,
        owner: WeakEntity<Scoria>,
        cx: &App,
    ) -> Vec<(AnyWindowHandle, Option<WeakEntity<Scoria>>)> {
        let mut candidates = Vec::new();
        if let Some(photo) = self.photo.window {
            candidates.push((photo.into(), Some(owner)));
        }
        if let Some(split) = &self.split
            && let Some(photo) = split.read(cx).photo.window
        {
            candidates.push((photo.into(), Some(split.downgrade())));
        }
        candidates
    }
    pub(super) fn invalidate_photo_media(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.close_photo(false, cx);
        self.photo.allowed.clear();
        self.photo.cancel.store(true, Ordering::Release);
        self.photo.cancel = Arc::new(AtomicBool::new(false));
        self.photo.generation = self.photo.generation.wrapping_add(1);
        for (_, thumb) in std::mem::take(&mut self.photo.thumbs) {
            if let Thumb::Ready(image) = thumb {
                cx.drop_image(image, Some(window));
            }
        }
    }
    pub(super) fn sync_photo_media(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let scope = self.photo_scope();
        if self.photo.scope.as_ref() != Some(&scope) {
            self.invalidate_photo_media(window, cx);
            self.photo.scope = Some(scope.clone());
        }
        if scope.changing || (scope.locked && !scope.unlocked) {
            return;
        }
        let items = self.all_photo_items();
        let mut room = 4usize.saturating_sub(
            self.photo
                .thumbs
                .values()
                .filter(|thumb| matches!(thumb, Thumb::Loading))
                .count(),
        );
        for item in items {
            if !photo::automatic_thumbnail(&item.url) && !self.photo.allowed.contains(&item.url) {
                continue;
            }
            if room == 0 {
                break;
            }
            if self.photo.thumbs.contains_key(&item.url) {
                continue;
            }
            let access = match self.photo_access() {
                Ok(access) => access,
                Err(_) => return,
            };
            self.photo.thumbs.insert(item.url.clone(), Thumb::Loading);
            room -= 1;
            let (profile, chat, key) = access;
            let generation = self.photo.generation;
            let cancel = self.photo.cancel.clone();
            let url = item.url.clone();
            let scope = scope.clone();
            cx.spawn(async move |this, cx| {
                let result = cx
                    .background_executor()
                    .spawn(async move {
                        let decoded =
                            photo::load(&profile, chat.as_deref(), &item, key.as_ref(), &cancel)?;
                        let buffer = decoded
                            .frames
                            .into_iter()
                            .next()
                            .ok_or_else(|| anyhow::anyhow!("Empty photo"))?
                            .into_buffer();
                        let image = image::DynamicImage::ImageRgba8(buffer)
                            .thumbnail(256, 256)
                            .into_rgba8();
                        Ok::<_, anyhow::Error>(Arc::new(RenderImage::new(vec![image::Frame::new(
                            image,
                        )])))
                    })
                    .await;
                let _ = this.update(cx, |this, cx| {
                    if this.photo.generation != generation || this.photo_scope() != scope {
                        return;
                    }
                    this.photo.thumbs.insert(
                        url,
                        match result {
                            Ok(image) => Thumb::Ready(image),
                            Err(_) => Thumb::Failed,
                        },
                    );
                    cx.notify();
                });
            })
            .detach();
        }
    }
    fn all_photo_items(&self) -> Vec<Item> {
        let mut items =
            attachment_items(&serde_json::to_value(&self.attachments).unwrap_or_default());
        for message in &self.conversation.messages {
            items.extend(message_items(message));
        }
        items.extend(self.fork_photo_items());
        items
    }
    fn photo_placeholder(&self, item: &Item) -> String {
        if photo::automatic_thumbnail(&item.url) || self.photo.allowed.contains(&item.url) {
            "Photo".into()
        } else {
            photo::thumbnail_prompt(&item.url)
        }
    }
    pub(super) fn photo_gallery(
        &self,
        items: Vec<Item>,
        id: String,
        cx: &Context<Self>,
    ) -> AnyElement {
        div()
            .flex()
            .flex_wrap()
            .gap(design(6.))
            .children(items.iter().enumerate().map(|(index, item)| {
                let photos = items.clone();
                let keyboard = items.clone();
                div()
                    .id((SharedString::from(id.clone()), index))
                    .role(Role::Button)
                    .focusable()
                    .tab_stop(true)
                    .aria_label(format!("Open photo {}", item.name))
                    .w(design(92.))
                    .h(design(76.))
                    .rounded(design(8.))
                    .overflow_hidden()
                    .cursor_pointer()
                    .bg(rgb(self.palette().raised))
                    .flex()
                    .items_center()
                    .justify_center()
                    .when_some(
                        match self.photo.thumbs.get(&item.url) {
                            Some(Thumb::Ready(image)) => Some(image.clone()),
                            _ => None,
                        },
                        |s, image| s.child(img(image).size_full().object_fit(ObjectFit::Cover)),
                    )
                    .when(
                        !matches!(self.photo.thumbs.get(&item.url), Some(Thumb::Ready(_))),
                        |s| s.child(self.photo_placeholder(item)),
                    )
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.open_photo(photos.clone(), index, window, cx)
                    }))
                    .on_key_down(cx.listener(move |this, event: &KeyDownEvent, window, cx| {
                        if matches!(event.keystroke.key.as_str(), "enter" | "space") {
                            this.open_photo(keyboard.clone(), index, window, cx);
                            window.prevent_default();
                            cx.stop_propagation();
                        }
                    }))
                    .into_any_element()
            }))
            .into_any_element()
    }
    pub(super) fn photo_inline(
        &self,
        items: Vec<Item>,
        index: usize,
        id: String,
        cx: &Context<Self>,
    ) -> AnyElement {
        let item = &items[index];
        let keyboard = items.clone();
        let image = match self.photo.thumbs.get(&item.url) {
            Some(Thumb::Ready(image)) => Some(image.clone()),
            _ => None,
        };
        div()
            .id(SharedString::from(id))
            .w_full()
            .h(design(320.))
            .role(Role::Button)
            .focusable()
            .tab_stop(true)
            .aria_label(format!("Open photo {}", item.name))
            .cursor_pointer()
            .flex()
            .items_center()
            .justify_center()
            .when_some(image.clone(), |s, image| {
                s.child(img(image).size_full().object_fit(ObjectFit::Contain))
            })
            .when(image.is_none(), |s| s.child(self.photo_placeholder(item)))
            .on_click(cx.listener(move |this, _, window, cx| {
                this.open_photo(items.clone(), index, window, cx)
            }))
            .on_key_down(cx.listener(move |this, event: &KeyDownEvent, window, cx| {
                if matches!(event.keystroke.key.as_str(), "enter" | "space") {
                    this.open_photo(keyboard.clone(), index, window, cx);
                    window.prevent_default();
                    cx.stop_propagation();
                }
            }))
            .into_any_element()
    }
    fn open_photo(
        &mut self,
        items: Vec<Item>,
        index: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.overlay.is_some()
            || self.settings.is_some()
            || self.pending_approval.is_some()
            || self.photo.active()
        {
            return;
        }
        let selected = items.get(index).map(|item| item.url.clone());
        let items = match photo::sanitize(items) {
            Ok(items) => items,
            Err(error) => {
                self.status = error.to_string();
                return;
            }
        };
        let selected = selected
            .filter(|url| items.iter().any(|item| &item.url == url))
            .unwrap_or_else(|| items[0].url.clone());
        self.photo.allowed.insert(selected.clone());
        let items: Vec<_> = items
            .into_iter()
            .filter(|item| {
                photo::automatic_thumbnail(&item.url) || self.photo.allowed.contains(&item.url)
            })
            .collect();
        let index = items
            .iter()
            .position(|item| item.url == selected)
            .unwrap_or(0);
        self.close_photo(false, cx);
        let index = index.min(items.len() - 1);
        let item = items[index].clone();
        let (profile, chat, key) = match self.photo_access() {
            Ok(access) => access,
            Err(error) => {
                self.status = error.to_string();
                return;
            }
        };
        self.photo.loading = true;
        self.photo.guard = Arc::new(AtomicBool::new(true));
        self.photo.lease = self.photo.lease.wrapping_add(1);
        let lease = self.photo.lease;
        let cancel = self.photo.opening.clone();
        let owner_window = window.window_handle();
        let placement = native_window::photo_placement(window, cx);
        cx.spawn(async move |this, cx| {
            let decoded = cx
                .background_executor()
                .spawn(async move {
                    photo::load(&profile, chat.as_deref(), &item, key.as_ref(), &cancel)
                })
                .await;
            let _ = this.update_in(cx, |this, window, cx| {
                if this.photo.lease != lease || this.photo_scope().changing {
                    return;
                }
                let (natural, image, error) = match decoded {
                    Ok(decoded) => (
                        decoded.natural,
                        Some(Arc::new(RenderImage::new(decoded.frames))),
                        String::new(),
                    ),
                    Err(error) => (
                        Size {
                            width: items[index].width,
                            height: items[index].height,
                        },
                        None,
                        error.to_string(),
                    ),
                };
                let frame = photo::frame(
                    natural,
                    photo::maximum(placement.area, placement.scale * placement.zoom),
                );
                let bounds = photo::placement(
                    placement.area,
                    placement.owner,
                    frame,
                    placement.scale * placement.zoom,
                );
                let owner = cx.entity().downgrade();
                let registry = this.quick.registry.clone();
                let guard = this.photo.guard.clone();
                let protection = this.protection_changing.clone();
                let owner_chat = this.active.clone();
                let labels = (
                    this.t("viewer.label"),
                    this.t("viewer.close"),
                    this.t("media.prev"),
                    this.t("media.next"),
                );
                let dark = this.prefs.theme == "dark"
                    || (this.prefs.theme == "system" && this.system_dark);
                let theme = this.prefs.theme.clone();
                if !this.quick.is_quick {
                    let opener = window.focused(cx);
                    let view = cx.new(|cx| PhotoViewer {
                        owner,
                        registry,
                        owner_window,
                        lease,
                        chat: owner_chat,
                        items,
                        index,
                        image,
                        natural,
                        placement,
                        focus: cx.focus_handle(),
                        labels,
                        dark,
                        error,
                        loading: false,
                        generation: 0,
                        cancel: Arc::new(AtomicBool::new(false)),
                        guard,
                        protection,
                        interceptor: None,
                        popup: false,
                        theme,
                        opener,
                        closed: false,
                    });
                    view.update(cx, |viewer, cx| {
                        viewer.install_inline(window, cx);
                        window.focus(&viewer.focus, cx);
                        viewer.sharpen(natural, cx);
                    });
                    this.photo.inline = Some(view);
                    this.photo.loading = false;
                    window.refresh();
                    cx.notify();
                    return;
                }
                let opened = cx.open_window(
                    WindowOptions {
                        app_id: Some("scoria-photo".into()),
                        window_bounds: Some(WindowBounds::Windowed(Bounds::new(
                            point(
                                px((bounds.x / placement.scale) as f32),
                                px((bounds.y / placement.scale) as f32),
                            ),
                            size(
                                px((bounds.width / placement.scale) as f32),
                                px((bounds.height / placement.scale) as f32),
                            ),
                        ))),
                        titlebar: Some(TitlebarOptions {
                            title: Some("Scoria Photo".into()),
                            ..Default::default()
                        }),
                        show: true,
                        focus: false,
                        kind: WindowKind::PopUp,
                        is_resizable: false,
                        is_minimizable: false,
                        is_movable: false,
                        window_background: WindowBackgroundAppearance::Transparent,
                        ..Default::default()
                    },
                    move |window, cx| {
                        size_ui::attach(window);
                        let _ = native_window::photo_window(window, bounds, placement, false);
                        cx.new(|cx: &mut Context<PhotoViewer>| {
                            let mut viewer = PhotoViewer {
                                owner,
                                registry,
                                owner_window,
                                lease,
                                chat: owner_chat,
                                items,
                                index,
                                image,
                                natural,
                                placement,
                                focus: cx.focus_handle(),
                                labels,
                                dark,
                                error,
                                loading: false,
                                generation: 0,
                                cancel: Arc::new(AtomicBool::new(false)),
                                guard,
                                protection,
                                interceptor: None,
                                popup: true,
                                theme,
                                opener: None,
                                closed: false,
                            };
                            let view = cx.entity().downgrade();
                            let handle = window.window_handle();
                            viewer.interceptor =
                                Some(cx.intercept_keystrokes(move |event, window, cx| {
                                    if window.window_handle() != handle {
                                        return;
                                    }
                                    let key = event.keystroke.key.as_str();
                                    if !matches!(key, "escape" | "left" | "right" | "home" | "end")
                                    {
                                        return;
                                    }
                                    let _ = view.update(cx, |this, cx| match key {
                                        "escape" => this.close(true, window, cx),
                                        "left" => {
                                            this.turn(this.index.saturating_sub(1), window, cx)
                                        }
                                        "right" => this.turn(this.index + 1, window, cx),
                                        "home" => this.turn(0, window, cx),
                                        _ => this.turn(this.items.len() - 1, window, cx),
                                    });
                                    window.prevent_default();
                                    cx.stop_propagation();
                                }));
                            cx.spawn(async move |this, cx| {
                                loop {
                                    cx.background_executor()
                                        .timer(Duration::from_millis(100))
                                        .await;
                                    let result = this.update_in(cx, |this, window, cx| {
                                        let visible = this
                                            .owner_window
                                            .update(cx, |_, window, cx| {
                                                window.is_visible()
                                                    && this.owner.upgrade().is_some_and(|owner| {
                                                        let owner = owner.read(cx);
                                                        owner.photo.lease == this.lease
                                                            && owner.active == this.chat
                                                            && !owner.quick.deleting
                                                    })
                                            })
                                            .unwrap_or(false);
                                        if !this.valid(cx) || !visible {
                                            this.close(false, window, cx);
                                            true
                                        } else {
                                            false
                                        }
                                    });
                                    if result.unwrap_or(true) {
                                        break;
                                    }
                                }
                            })
                            .detach();
                            viewer
                        })
                    },
                );
                cx.spawn(async move |this, cx| {
                    let opened = opened.await;
                    let _ = owner_window.update(cx, |_, _, cx| {
                        this.update(cx, |this, cx| {
                            if this.photo.lease != lease {
                                if let Ok(handle) = opened {
                                    let _ =
                                        handle.update(cx, |_, window, _| window.remove_window());
                                }
                                return;
                            }
                            this.photo.loading = false;
                            match opened {
                                Ok(handle) => {
                                    this.photo.window = Some(handle);
                                    if let Some(registry) = this.quick.registry.upgrade() {
                                        registry
                                            .borrow_mut()
                                            .photos
                                            .push((handle.into(), Some(cx.entity().downgrade())));
                                    }
                                    let updated = handle.update(cx, |viewer, window, cx| {
                                        let view = cx.entity().downgrade();
                                        window.on_window_should_close(cx, move |window, cx| {
                                            let _ = view.update(cx, |viewer, cx| {
                                                viewer.close(true, window, cx)
                                            });
                                            false
                                        });
                                        viewer.place(natural, window, cx)?;
                                        viewer.sharpen(natural, cx);
                                        Ok::<_, anyhow::Error>(native_window::photo_privacy(window))
                                    });
                                    match updated {
                                        Ok(Ok(privacy)) => this.photo.privacy = privacy,
                                        Ok(Err(error)) | Err(error) => {
                                            this.close_photo(false, cx);
                                            this.status = error.to_string();
                                        }
                                    }
                                }
                                Err(error) => this.status = error.to_string(),
                            }
                            cx.notify();
                        })
                    });
                })
                .detach();
            });
        })
        .detach();
        cx.notify();
    }
    pub(super) fn photo_veil(&self, cx: &Context<Self>) -> AnyElement {
        div()
            .absolute()
            .inset_0()
            .occlude()
            .bg(rgba(0x00000055))
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, _, _, cx| {
                    this.close_window_photos(true, cx);
                    cx.stop_propagation();
                    cx.notify();
                }),
            )
            .into_any_element()
    }
}
pub(super) fn attachment_items(value: &Value) -> Vec<Item> {
    photo::attachment_items(value)
}
pub(super) fn message_items(message: &Value) -> Vec<Item> {
    photo::message_items(message)
}
