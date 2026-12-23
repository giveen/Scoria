//! Source header controls. Rendering and motion are local to each app window.
use super::*;
use scoria::header_chrome::{self as source, Icon, Motion, Target, WorkspaceMotion};
use scoria::scrollbar::Transition;
use std::cell::{Cell, RefCell};
use std::time::Instant;

pub(super) struct ChromeAction<'a> {
    icon: Icon,
    label: &'a str,
    command: Command,
}

#[cfg(test)]
mod tests {
    use super::*;
    #[core::prelude::v1::test]
    fn every_original_header_svg_has_real_ink_in_rest_and_animated_states() {
        let renderer = SvgRenderer::new(Arc::new(crate::assets::Assets));
        for icon in [
            Icon::Search,
            Icon::Add,
            Icon::Temporary,
            Icon::Sidebar,
            Icon::Browser,
            Icon::Close,
            Icon::Settings,
            Icon::Usage,
            Icon::Split,
        ] {
            let mut motion = Motion::default();
            for active in [false, true] {
                for _ in 0..6 {
                    motion.tick(
                        icon,
                        Target {
                            hover: true,
                            down: active,
                            active,
                            ..Target::default()
                        },
                        0.016,
                        false,
                    );
                }
                let source = source::svg(icon, motion, 44., 0xe9ecee, 0.85, false);
                let image = renderer.render_single_frame(source.as_bytes(), 1.).unwrap();
                assert!(
                    image
                        .as_bytes(0)
                        .unwrap()
                        .as_chunks::<4>()
                        .0
                        .iter()
                        .filter(|pixel| pixel[3] > 0)
                        .count()
                        > 20,
                    "{icon:?} {active}"
                );
            }
        }
        for light in [false, true] {
            for width in [44., 72.] {
                renderer
                    .render_single_frame(source::glass_rim_svg(width, light).as_bytes(), 1.)
                    .unwrap();
            }
        }
    }
}
impl<'a> ChromeAction<'a> {
    pub(super) fn new(icon: Icon, label: &'a str, command: Command) -> Self {
        Self {
            icon,
            label,
            command,
        }
    }
}

struct Control {
    icon: Icon,
    motion: Motion,
    target: Target,
    opacity: Transition,
    focus: FocusHandle,
    image: Option<(String, Arc<RenderImage>)>,
    highlight: bool,
    keyboard_down: bool,
}
#[derive(Default)]
struct WorkspaceVisual {
    focus: [Option<FocusHandle>; 2],
    boxes: [Option<Bounds<Pixels>>; 2],
    layout: Option<[(f64, f64); 2]>,
    motion: Option<WorkspaceMotion>,
    goal: (f64, f64),
    hover: Option<bool>,
    down: bool,
}
pub(super) struct ChromeUi {
    controls: RefCell<BTreeMap<&'static str, Control>>,
    started: Instant,
    last: Instant,
    scheduled: bool,
    pub(super) sidebar_width: Cell<f32>,
    pub(super) peek: bool,
    pub(super) routines_anchor: std::rc::Rc<Cell<Option<Bounds<Pixels>>>>,
    toggle_bounds: Cell<Bounds<Pixels>>,
    workspace: RefCell<WorkspaceVisual>,
    rows: RefCell<BTreeMap<String, FocusHandle>>,
    menu_focus: Option<(String, FocusHandle)>,
    rims: RefCell<BTreeMap<(u32, bool), Arc<RenderImage>>>,
}
impl Default for ChromeUi {
    fn default() -> Self {
        Self {
            controls: RefCell::new(BTreeMap::new()),
            started: Instant::now(),
            last: Instant::now(),
            scheduled: false,
            sidebar_width: Cell::new(240.),
            peek: false,
            routines_anchor: std::rc::Rc::new(Cell::new(None)),
            toggle_bounds: Cell::new(Bounds::default()),
            workspace: RefCell::new(WorkspaceVisual::default()),
            rows: RefCell::new(BTreeMap::new()),
            menu_focus: None,
            rims: RefCell::new(BTreeMap::new()),
        }
    }
}
impl Scoria {
    pub(super) fn chrome_workspace_focus(&self, index: usize, cx: &Context<Self>) -> FocusHandle {
        self.chrome.workspace.borrow_mut().focus[index]
            .get_or_insert_with(|| cx.focus_handle().tab_stop(true).tab_index(0))
            .clone()
    }
    pub(super) fn chrome_ink(&self) -> u32 {
        scoria::theme_preview::colors(self.chrome_theme())
            .map_or(self.palette().text, |colors| colors.foreground)
    }
    pub(super) fn chrome_row_focus(&self, id: &str, cx: &Context<Self>) -> FocusHandle {
        let mut rows = self.chrome.rows.borrow_mut();
        if rows.len() > self.library.chats.len() + 32 {
            let live = self
                .library
                .chats
                .iter()
                .map(|chat| chat.id.as_str())
                .collect::<std::collections::BTreeSet<_>>();
            rows.retain(|id, _| live.contains(id.as_str()));
        }
        rows.entry(id.to_owned())
            .or_insert_with(|| cx.focus_handle().tab_stop(true).tab_index(0))
            .clone()
    }
    pub(super) fn take_chat_menu_focus(&mut self) -> Option<FocusHandle> {
        self.chrome
            .menu_focus
            .take()
            .filter(|(id, _)| self.active.as_ref() == Some(id))
            .map(|(_, focus)| focus)
    }
    pub(super) fn chrome_main_contour(&self) -> AnyElement {
        let border = self.palette().border;
        canvas(
            |_, _, _| {},
            move |bounds, _, window, _| {
                let zoom = size_ui::zoom(window);
                window.paint_quad(
                    outline(bounds, rgb(border), BorderStyle::Solid)
                        .border_widths(px(0.6 * zoom))
                        .corner_radii(px(12. * zoom)),
                );
            },
        )
        .absolute()
        .inset_0()
        .into_any_element()
    }
    pub(super) fn chrome_workspace_pointer(
        &mut self,
        hover: Option<Option<bool>>,
        down: Option<bool>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        {
            let mut state = self.chrome.workspace.borrow_mut();
            if let Some(hover) = hover {
                state.hover = hover;
            }
            if let Some(down) = down {
                state.down = down;
            }
        }
        self.chrome.last = Instant::now();
        self.chrome_schedule(window, cx);
    }
    pub(super) fn chrome_workspace_tab(&self, index: usize, cx: &Context<Self>) -> AnyElement {
        let weak = cx.entity().downgrade();
        canvas(
            move |bounds, _, cx| {
                let _ = weak.update(cx, |this, _| {
                    this.chrome.workspace.borrow_mut().boxes[index] = Some(bounds)
                });
            },
            |_, _, _, _| {},
        )
        .absolute()
        .inset_0()
        .into_any_element()
    }
    pub(super) fn chrome_workspace_indicator(&self, cx: &Context<Self>) -> AnyElement {
        let place = cx.entity().downgrade();
        let paint = place.clone();
        canvas(
            move |bounds, window, cx| {
                let _ = place.update(cx, |this, cx| {
                    let zoom = f64::from(size_ui::zoom(window));
                    let selected = usize::from(
                        this.workspace_mode.state.mode == scoria::workspace_mode::Mode::Scoria,
                    );
                    let wake = {
                        let mut state = this.chrome.workspace.borrow_mut();
                        if let [Some(left), Some(right)] = state.boxes {
                            let layout = [left, right].map(|rect| {
                                (
                                    f64::from(rect.left() - bounds.left()) / zoom,
                                    f64::from(rect.size.width) / zoom,
                                )
                            });
                            let goal = layout[selected];
                            if state.layout != Some(layout) {
                                state.motion = Some(WorkspaceMotion::new(goal.0, goal.1));
                                state.layout = Some(layout);
                            }
                            let wake = state.goal != goal;
                            state.goal = goal;
                            wake
                        } else {
                            false
                        }
                    };
                    if wake {
                        this.chrome_schedule(window, cx);
                    }
                });
            },
            move |bounds, _, window, cx| {
                let _ = paint.update(cx, |this, cx| {
                    if let Some(motion) = this.chrome.workspace.borrow().motion {
                        let (left, width, scale) = motion.bar(cx.reduce_motion());
                        let z = size_ui::zoom(window);
                        let actual = width * scale;
                        let bounds = Bounds::new(
                            point(
                                bounds.left() + px((left + (width - actual) / 2.) as f32 * z),
                                bounds.bottom() - px(4.75 * z),
                            ),
                            size(px(actual as f32 * z), px(1.75 * z)),
                        );
                        let color = scoria::theme_preview::colors(this.chrome_theme())
                            .map_or(this.palette().text, |colors| colors.foreground);
                        window.paint_quad(
                            fill(
                                bounds,
                                rgb(color).opacity(if this.chrome_theme() == "light" {
                                    0.78
                                } else {
                                    0.86
                                }),
                            )
                            .corner_radii(px(1. * z)),
                        );
                    }
                });
            },
        )
        .absolute()
        .inset_0()
        .into_any_element()
    }
    pub(super) fn toggle_sidebar_chrome(&mut self) {
        if self.sidebar_docked {
            self.sidebar = !self.sidebar;
            self.chrome.peek = false;
        } else {
            self.chrome.peek = !self.chrome.peek;
        }
    }
    pub(super) fn sidebar_peek(&self, window: &Window, cx: &Context<Self>) -> AnyElement {
        let background = if self.chrome_theme() == "light" {
            rgba(0xeaebf3e6)
        } else {
            rgba(0x2c2c30d0)
        };
        div()
            .id("sidebar-peek")
            .occlude()
            .absolute()
            .left(design(14.))
            .top(design(48.))
            .bottom(design(14.))
            .w(design(self.sidebar_width()))
            .rounded(design(20.))
            .bg(background)
            .border(design(0.6))
            .border_color(rgba(0xffffff29))
            .on_mouse_down_out(cx.listener(|this, event: &MouseDownEvent, _, cx| {
                if !this.chrome.toggle_bounds.get().contains(&event.position) {
                    this.chrome.peek = false;
                    cx.notify();
                }
            }))
            .child(self.sidebar(window, cx))
            .into_any_element()
    }
    pub(super) fn open_sidebar_chat_menu(
        &mut self,
        id: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.command(Command::Open(id.to_owned()), window, cx);
        // Open may route to a busy Quick/pane owner, reject a routine owner, or
        // require unlock. Never apply this window's menu to a different chat.
        if self.active.as_deref() == Some(id) && self.overlay.is_none() {
            self.command(Command::Menu, window, cx);
            self.chrome.menu_focus = Some((id.to_owned(), self.chrome_row_focus(id, cx)));
        }
    }
    pub(super) fn sidebar_width(&self) -> f32 {
        self.chrome.sidebar_width.get()
    }
    pub(super) fn chat_chrome(&self, window: &Window, cx: &Context<Self>) -> AnyElement {
        let left = div()
            .absolute()
            .top(design(11.))
            .left(design(8.))
            .flex()
            .items_center()
            .gap(design(8.))
            .h(design(30.))
            .child(self.plan_measure(1, cx))
            .when(!self.is_pane, |s| {
                s.child(
                    self.chrome_glass(
                        div()
                            .flex()
                            .items_center()
                            .justify_center()
                            .w(design(44.))
                            .h(design(30.))
                            .child(self.chrome_button(
                                "sidebar-toggle",
                                ChromeAction::new(
                                    Icon::Sidebar,
                                    &self.t(if self.sidebar_shown() || self.chrome.peek {
                                        "sidebar.hide"
                                    } else {
                                        "sidebar.show"
                                    }),
                                    Command::ToggleSidebar,
                                ),
                                true,
                                !(self.sidebar_shown() || self.chrome.peek),
                                window,
                                cx,
                            )),
                        44.,
                        cx,
                    ),
                )
            })
            .when(
                self.notes_visible() && self.overlay.as_deref() != Some("notes"),
                |s| s.child(self.chrome_notes(cx)),
            );
        let split = self.is_pane || (!self.split_open && self.sidebar_state.split_room);
        let browser = !self.plain_chat();
        let count = usize::from(split) + usize::from(browser);
        let right = div()
            .absolute()
            .top(design(11.))
            .right(design(14.))
            .flex()
            .items_center()
            .gap(design(8.))
            .h(design(30.))
            .child(self.plan_measure(2, cx))
            .when(self.ask.active(), |s| s.child(self.ask_stop_view(cx)))
            .when_some(self.update_pill_view(), |s, (label, waiting)| {
                let p = self.palette();
                s.child(
                    div()
                        .id("update-pill")
                        .role(Role::Button)
                        .focusable()
                        .tab_index(0)
                        .h(design(30.))
                        .px(design(12.))
                        .rounded_full()
                        .bg(rgb(if waiting { p.raised } else { p.accent }))
                        .text_color(rgb(if waiting { p.text } else { p.on_accent }))
                        .text_size(design(13.))
                        .font_weight(FontWeight::MEDIUM)
                        .flex()
                        .items_center()
                        .gap(design(6.))
                        .cursor_pointer()
                        .child(label)
                        .on_click(cx.listener(|this, _, window, cx| {
                            this.command(Command::InstallUpdate, window, cx)
                        })),
                )
            })
            .when(!self.is_pane && self.routine_pill_visible(), |s| {
                s.child(self.chrome_routines(cx))
            })
            .when(count > 0, |s| {
                s.child(
                    self.chrome_glass(
                        div()
                            .flex()
                            .items_center()
                            .justify_center()
                            .gap(design(2.))
                            .w(design(if count > 1 { 72. } else { 44. }))
                            .when(count > 1, |s| s.justify_start().pl(design(7.)))
                            .h(design(30.))
                            .when(split, |s| {
                                s.child(self.chrome_button(
                                    "split-chat",
                                    ChromeAction::new(
                                        if self.is_pane {
                                            Icon::Close
                                        } else {
                                            Icon::Split
                                        },
                                        &self.t(if self.is_pane {
                                            "split.close"
                                        } else {
                                            "split.open"
                                        }),
                                        Command::Split,
                                    ),
                                    true,
                                    false,
                                    window,
                                    cx,
                                ))
                            })
                            .when(browser, |s| {
                                s.child(self.chrome_button(
                                    "browser",
                                    ChromeAction::new(
                                        Icon::Browser,
                                        &self.t("browser.show"),
                                        Command::View("browser".into()),
                                    ),
                                    true,
                                    false,
                                    window,
                                    cx,
                                ))
                            }),
                        if count > 1 { 72. } else { 44. },
                        cx,
                    ),
                )
            });
        div()
            .absolute()
            .inset_0()
            .tab_group()
            .child(left)
            .child(right)
            .into_any_element()
    }
    fn chrome_glass(&self, content: Div, width: f32, cx: &Context<Self>) -> AnyElement {
        let light = self.chrome_theme() == "light";
        let key = (width.to_bits(), light);
        let mut rims = self.chrome.rims.borrow_mut();
        if let std::collections::btree_map::Entry::Vacant(entry) = rims.entry(key)
            && let Ok(image) = cx
                .svg_renderer()
                .render_single_frame(source::glass_rim_svg(width, light).as_bytes(), 1.)
        {
            entry.insert(image);
        }
        let image = rims.get(&key).cloned();
        content
            .relative()
            .rounded_full()
            .bg(rgba(0xffffff33))
            .when_some(image, |s, image| {
                s.child(
                    img(image)
                        .absolute()
                        .inset_0()
                        .size_full()
                        .object_fit(ObjectFit::Fill),
                )
            })
            .into_any_element()
    }
    fn active_routine_items(&self) -> Vec<scoria::routines::Routine> {
        let Some(id) = self.active.as_deref() else {
            return Vec::new();
        };
        if self.quick.is_quick {
            return Vec::new();
        }
        let Some(chat) = self
            .library
            .chats
            .iter()
            .find(|chat| chat.id == id && !chat.temporary)
        else {
            return Vec::new();
        };
        if chat.extra.contains_key("lock") && !self.unlocked.contains_key(id) {
            return Vec::new();
        }
        self.routine_items_for(id)
    }
    fn routine_pill_visible(&self) -> bool {
        !self.active_routine_items().is_empty()
    }
    fn chrome_routines(&self, cx: &Context<Self>) -> AnyElement {
        let p = self.palette();
        let light = self.chrome_theme() == "light";
        let items = self.active_routine_items();
        let live = items.iter().filter(|item| item.live()).count();
        let aria = if live > 0 {
            self.t("routine.open.count")
                .replace("{n}", &live.to_string())
        } else {
            self.t("routine.open")
        };
        let anchor = self.chrome.routines_anchor.clone();
        let away = self.overlay.as_deref() == Some("routines");
        div()
            .id("routines-pill")
            .role(Role::Button)
            .aria_label(aria)
            .relative()
            .when(away, |s| s.opacity(0.))
            .h(design(30.))
            .flex()
            .items_center()
            .gap(design(6.))
            .pl(design(9.))
            .pr(design(if live > 0 { 5. } else { 13. }))
            .rounded_full()
            .bg(if light {
                rgba(0xffffffd9)
            } else {
                rgba(0xffffff29)
            })
            .border(design(0.6))
            .border_color(if light {
                rgba(0x141e3c1f)
            } else {
                rgba(0xffffff24)
            })
            .text_size(design(14.))
            .line_height(design(18.))
            .font_weight(FontWeight::MEDIUM)
            .text_color(rgb(p.text))
            .when(!away, |s| {
                s.focusable()
                    .tab_index(0)
                    .cursor_pointer()
                    .hover(move |s| s.bg(rgba((p.text << 8) | 16)))
                    .focus_visible(|s| s.border(design(2.)).border_color(rgba(0xffffff59)))
                    .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                    .on_click(cx.listener(|this, _, window, cx| {
                        this.toggle_routine_pill(window, cx);
                    }))
                    .on_key_down(cx.listener(|this, event: &KeyDownEvent, window, cx| {
                        if matches!(event.keystroke.key.as_str(), "enter" | "space") {
                            this.toggle_routine_pill(window, cx);
                            window.prevent_default();
                            cx.stop_propagation();
                        }
                    }))
            })
            .child(
                canvas(
                    move |bounds, _, _| anchor.set(Some(bounds)),
                    |_, _, _, _| {},
                )
                .absolute()
                .inset_0(),
            )
            .child(
                svg()
                    .path("routine.svg")
                    .size(design(20.))
                    .text_color(rgb(p.text).opacity(0.85)),
            )
            .child(self.t("routine.title"))
            .when(live > 0, |s| {
                s.child(
                    div()
                        .ml(design(2.))
                        .min_w(design(20.))
                        .h(design(20.))
                        .px(design(6.))
                        .pb(design(1.5))
                        .rounded_full()
                        .flex()
                        .items_center()
                        .justify_center()
                        .text_size(design(12.))
                        .line_height(design(12.))
                        .font_weight(FontWeight(650.))
                        .bg(rgb(p.text))
                        .text_color(rgb(if light { 0xffffff } else { 0x141416 }))
                        .child(live.to_string()),
                )
            })
            .into_any_element()
    }
    fn toggle_routine_pill(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.overlay.as_deref() == Some("routines") {
            self.close_routine_panel(window, cx);
        } else if self.active.is_some() {
            self.settings = None;
            self.overlay = Some("routines".into());
            self.routines.open_list(self.active.clone());
            cx.notify();
        }
    }
    fn chrome_notes(&self, cx: &Context<Self>) -> AnyElement {
        let count = self.notes_count();
        let light = self.chrome_theme() == "light";
        let ink = if light { 0x000000 } else { 0x1c1806 };
        div()
            .id("notes")
            .role(Role::Button)
            .focusable()
            .tab_index(0)
            .aria_label(if count > 0 {
                self.t("notes.open.count")
                    .replace("{n}", &count.to_string())
            } else {
                self.t("notes.open")
            })
            .h(design(30.))
            .flex()
            .items_center()
            .gap(design(8.))
            .pl(design(13.))
            .pr(design(if count > 0 { 5. } else { 13. }))
            .rounded_full()
            .bg(if light {
                linear_gradient(
                    180.,
                    linear_color_stop(rgba(0xffdb2b99), 0.),
                    linear_color_stop(rgba(0xffd13789), 1.),
                )
            } else {
                linear_gradient(
                    180.,
                    linear_color_stop(rgba(0xffd60aeb), 0.),
                    linear_color_stop(rgba(0xffc600e0), 1.),
                )
            })
            .text_size(design(14.))
            .line_height(design(18.))
            .font_weight(FontWeight::MEDIUM)
            .text_color(rgb(ink).opacity(if light { 0.85 } else { 1. }))
            .cursor_pointer()
            .focus_visible(|s| s.border(design(2.)).border_color(rgba(0xffffff59)))
            .on_click(cx.listener(|this, _, window, cx| this.command(Command::Notes, window, cx)))
            .child(self.t("notes.title"))
            .child(
                canvas(
                    |_, _, _| {},
                    move |bounds, _, window, _| {
                        let zoom = size_ui::zoom(window);
                        window.paint_quad(
                            outline(
                                bounds,
                                rgba(if light { 0xd6a0004d } else { 0xfff0aa99 }),
                                BorderStyle::Solid,
                            )
                            .border_widths(px(0.6 * zoom))
                            .corner_radii(px(15. * zoom)),
                        );
                    },
                )
                .absolute()
                .inset_0(),
            )
            .when(count > 0, |s| {
                s.child(
                    div()
                        .min_w(design(20.))
                        .h(design(20.))
                        .px(design(6.))
                        .pb(design(1.5))
                        .text_size(design(12.))
                        .line_height(design(12.))
                        .font_weight(FontWeight(650.))
                        .rounded_full()
                        .flex()
                        .items_center()
                        .justify_center()
                        .bg(rgb(ink))
                        .text_color(rgb(if self.chrome_theme() == "light" {
                            0xffffff
                        } else {
                            0xffd60a
                        }))
                        .child(count.to_string()),
                )
            })
            .into_any_element()
    }
    fn chrome_schedule(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.chrome.scheduled {
            return;
        }
        self.chrome.scheduled = true;
        self.chrome.last = Instant::now();
        cx.on_next_frame(window, |this, window, cx| {
            this.chrome.scheduled = false;
            let now = Instant::now();
            let dt = now.duration_since(this.chrome.last).as_secs_f64();
            this.chrome.last = now;
            let time = this.chrome.started.elapsed().as_secs_f64() * 1000.;
            let mut moving = false;
            for control in this.chrome.controls.borrow_mut().values_mut() {
                moving |= control
                    .motion
                    .tick(control.icon, control.target, dt, cx.reduce_motion());
                moving |= control.opacity.moving(time);
            }
            {
                let mut state = this.chrome.workspace.borrow_mut();
                let (goal, hover, down) = (state.goal, state.hover, state.down);
                if let Some(motion) = state.motion.as_mut() {
                    moving |= motion.tick(goal, hover, down, dt, cx.reduce_motion());
                }
            }
            cx.notify();
            if moving {
                this.chrome_schedule(window, cx);
            }
        });
    }
    fn chrome_point(
        &mut self,
        id: &'static str,
        hover: Option<bool>,
        down: Option<bool>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(control) = self.chrome.controls.borrow_mut().get_mut(id) {
            if let Some(hover) = hover {
                control.target.hover = hover;
                if !hover {
                    control.target.down = false;
                }
            }
            if let Some(down) = down {
                control.target.down = down;
                control.keyboard_down = down && window.last_input_was_keyboard();
            }
            let highlight = control.target.hover
                || control.focus.is_focused(window) && window.last_input_was_keyboard()
                || control.icon == Icon::Usage && control.target.active;
            control.highlight = highlight;
            let target = f64::from(highlight);
            control
                .opacity
                .set(target, self.chrome.started.elapsed().as_secs_f64() * 1000.);
        }
        self.chrome.last = Instant::now();
        self.chrome_schedule(window, cx);
    }
    pub(super) fn release_chrome(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let mut changed = false;
        {
            let mut workspace = self.chrome.workspace.borrow_mut();
            changed |= workspace.down;
            workspace.down = false;
        }
        for control in self.chrome.controls.borrow_mut().values_mut() {
            changed |= control.target.down;
            control.target.down = false;
        }
        if changed {
            self.chrome_schedule(window, cx);
        }
    }
    pub(super) fn chrome_button(
        &self,
        id: &'static str,
        action: ChromeAction<'_>,
        compact: bool,
        active: bool,
        window: &Window,
        cx: &Context<Self>,
    ) -> AnyElement {
        let ChromeAction {
            icon,
            label,
            command,
        } = action;
        let mut controls = self.chrome.controls.borrow_mut();
        let control = controls.entry(id).or_insert_with(|| {
            let mut motion = Motion::default();
            motion.snap(icon, active);
            Control {
                icon,
                motion,
                target: Target {
                    active,
                    ..Target::default()
                },
                opacity: Transition::new(0., 200.),
                focus: cx.focus_handle().tab_stop(true).tab_index(0),
                image: None,
                highlight: false,
                keyboard_down: false,
            }
        });
        let mut change = control.target.active != active;
        control.target.active = active;
        let focused = control.focus.is_focused(window);
        if control.keyboard_down && !focused {
            control.keyboard_down = false;
            control.target.down = false;
            change = true;
        }
        let highlight = control.target.hover
            || focused && window.last_input_was_keyboard()
            || icon == Icon::Usage && active;
        if highlight != control.highlight {
            control.highlight = highlight;
            control.opacity.set(
                f64::from(highlight),
                self.chrome.started.elapsed().as_secs_f64() * 1000.,
            );
            change = true;
        }
        let base = if compact { 0.78 } else { 0.55 };
        let high = if compact { 1. } else { 0.85 };
        let opacity = base
            + (high - base)
                * control
                    .opacity
                    .value(self.chrome.started.elapsed().as_secs_f64() * 1000.)
                    as f32;
        let color = scoria::theme_preview::colors(self.chrome_theme())
            .map_or(self.palette().text, |colors| colors.foreground);
        let pixels = 22. * size_ui::zoom(window) * window.scale_factor();
        let svg = source::svg(icon, control.motion, pixels, color, opacity, false);
        if control.image.as_ref().is_none_or(|(key, _)| key != &svg) {
            control.image = cx
                .svg_renderer()
                .render_single_frame(svg.as_bytes(), 1.)
                .ok()
                .map(|image| (svg, image));
        }
        let image = control.image.as_ref().map(|(_, image)| image.clone());
        let focus = control.focus.clone();
        let pointer_focus = focus.clone();
        drop(controls);
        let weak = cx.entity().downgrade();
        let icon_box = div()
            .size(design(22.))
            .when_some(image, |s, image| s.child(img(image).size_full()));
        div()
            .id(id)
            .relative()
            .track_focus(&focus)
            .tab_index(0)
            .role(Role::Button)
            .aria_label(label.to_owned())
            .when(matches!(icon, Icon::Sidebar | Icon::Browser), |s| {
                s.aria_expanded(if icon == Icon::Sidebar {
                    !active
                } else {
                    active
                })
            })
            .flex()
            .items_center()
            .justify_center()
            .flex_shrink_0()
            .size(design(if compact { 26. } else { 32. }))
            .rounded(design(if compact { 13. } else { 8. }))
            .cursor_pointer()
            .when(icon == Icon::Settings, |s| {
                s.w_auto()
                    .pl(design(5.))
                    .pr(design(12.))
                    .gap(design(6.))
                    .rounded_full()
            })
            .focus_visible(|s| s.border(design(2.)).border_color(rgba(0xffffff59)))
            .on_hover(cx.listener(move |this, hover, window, cx| {
                this.chrome_point(id, Some(*hover), None, window, cx)
            }))
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |this, _, window, cx| {
                    window.focus(&pointer_focus, cx);
                    this.chrome_point(id, None, Some(true), window, cx)
                }),
            )
            .on_mouse_up(
                MouseButton::Left,
                cx.listener(move |this, _, window, cx| {
                    this.chrome_point(id, None, Some(false), window, cx)
                }),
            )
            .on_mouse_up_out(
                MouseButton::Left,
                cx.listener(move |this, _, window, cx| {
                    this.chrome_point(id, None, Some(false), window, cx)
                }),
            )
            .on_key_down(cx.listener(move |this, event: &KeyDownEvent, window, cx| {
                if !event.is_held && matches!(event.keystroke.key.as_str(), "space" | "enter") {
                    this.chrome_point(id, None, Some(true), window, cx);
                }
            }))
            .on_key_up(cx.listener(move |this, _: &KeyUpEvent, window, cx| {
                this.chrome_point(id, None, Some(false), window, cx)
            }))
            // Button semantics synthesize keyboard clicks; this is the only activation path.
            .on_click(cx.listener(move |this, _, window, cx| {
                this.chrome_point(id, None, Some(false), window, cx);
                this.command(command.clone(), window, cx);
            }))
            .child(icon_box)
            .when(icon == Icon::Sidebar, |s| {
                let weak = cx.entity().downgrade();
                s.child(
                    canvas(
                        move |bounds, _, cx| {
                            let _ =
                                weak.update(cx, |this, _| this.chrome.toggle_bounds.set(bounds));
                        },
                        |_, _, _, _| {},
                    )
                    .absolute()
                    .inset_0(),
                )
            })
            .when(icon == Icon::Settings, |s| {
                s.child(
                    div()
                        .text_size(design(14.))
                        .text_color(rgb(color).opacity(opacity))
                        .child(label.to_owned()),
                )
            })
            .when(change, |s| {
                s.child(
                    canvas(
                        move |_, window, cx| {
                            let _ = weak.update(cx, |this, cx| this.chrome_schedule(window, cx));
                        },
                        |_, _, _, _| {},
                    )
                    .size_0(),
                )
            })
            .into_any_element()
    }
    fn chrome_theme(&self) -> &str {
        if self.prefs.theme == "system" {
            if self.system_dark { "dark" } else { "light" }
        } else {
            &self.prefs.theme
        }
    }
}
