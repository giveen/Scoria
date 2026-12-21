//! Native presentation of Source RulesSettings. Business changes stay in rules_panel.
use super::rules_panel::{Pick, RulesCommand as RC};
use super::*;
use scoria::rules::editor as ed;
use std::{
    cell::{Cell, RefCell},
    collections::BTreeMap,
    rc::Rc,
};

#[derive(Default)]
pub(super) struct RulesViewState {
    focus: RefCell<BTreeMap<String, FocusHandle>>,
    anchors: Rc<RefCell<BTreeMap<String, Bounds<Pixels>>>>,
    group: RefCell<String>,
    menu_key: RefCell<String>,
    pointed: RefCell<usize>,
    gesture: RefCell<Option<RuleGesture>>,
    settle: RefCell<Option<RuleDropSettle>>,
    settle_serial: Cell<u64>,
    targets: Rc<RefCell<RuleTargetBounds>>,
    snapshots: RefCell<BTreeMap<String, Rc<str>>>,
}
type RuleTargetBounds = BTreeMap<(String, usize), Bounds<Pixels>>;
#[derive(Clone)]
struct RuleBlockDrag {
    owner: EntityId,
    epoch: u64,
    part: String,
    index: usize,
    snapshot: Rc<str>,
}
struct RuleGesture {
    payload: RuleBlockDrag,
    down: Point<Pixels>,
    at: Point<Pixels>,
    threshold: Pixels,
    lifted: bool,
    boxes: Vec<(usize, Bounds<Pixels>)>,
    to: usize,
    shift: Pixels,
}
#[derive(Clone)]
struct RuleDropSettle {
    part: String,
    index: usize,
    offset: Pixels,
    token: u64,
}
fn rules_drag_ready(dy: Pixels, threshold: Pixels) -> bool {
    dy.abs() >= threshold
}
fn rules_drag_destination(from: usize, boxes: &[(usize, Bounds<Pixels>)], dy: Pixels) -> usize {
    let Some((_, original)) = boxes.iter().find(|(index, _)| *index == from) else {
        return from;
    };
    let mid = original.center().y + dy;
    let mut to = from;
    for (index, bounds) in boxes {
        if *index < from && mid < bounds.center().y {
            return *index;
        }
        if *index > from && mid > bounds.center().y {
            to = *index;
        }
    }
    to
}
/// Source moves every crossed sibling by the dragged block's original height plus
/// its 14px gap. The dragged block itself stays under the pointer clone.
fn rules_drag_shift(shift: Pixels, from: usize, to: usize, index: usize) -> Pixels {
    if index == from {
        return px(0.);
    }
    if from < to && index > from && index <= to {
        -shift
    } else if from > to && index >= to && index < from {
        shift
    } else {
        px(0.)
    }
}
/// The final top of the moved block after the frozen source list is reordered;
/// used to start Source's 420ms settle animation at the exact drop point.
fn rules_drag_placed_top(
    boxes: &[(usize, Bounds<Pixels>)],
    from: usize,
    to: usize,
    gap: Pixels,
) -> Option<Pixels> {
    let mut sorted: Vec<(usize, Bounds<Pixels>)> = boxes.to_vec();
    sorted.sort_by_key(|(index, _)| *index);
    let first_top = sorted.first()?.1.top();
    let moved = sorted.iter().find(|(index, _)| *index == from)?.1;
    let mut order: Vec<usize> = sorted.iter().map(|(index, _)| *index).collect();
    let at = order.iter().position(|index| *index == from)?;
    order.remove(at);
    let destination = to.min(order.len());
    order.insert(destination, from);
    let mut top = first_top;
    for (position, index) in order.into_iter().enumerate() {
        if position == to {
            return Some(top);
        }
        let bounds = if index == from {
            moved
        } else {
            sorted.iter().find(|(item, _)| *item == index)?.1
        };
        top += bounds.size.height + gap;
    }
    None
}
/// Source translates the lifted block only along Y and keeps its grab offset.
/// The overlay is clamped to the Rules page because it sits above the scroll view.
fn rules_drag_preview_origin(
    original: Bounds<Pixels>,
    dy: Pixels,
    page: Bounds<Pixels>,
) -> Point<Pixels> {
    let max_top = (page.bottom() - original.size.height).max(page.top());
    let max_left = (page.right() - original.size.width).max(page.left());
    point(
        original.left().max(page.left()).min(max_left),
        (original.top() + dy).max(page.top()).min(max_top),
    )
}
/// Source `cubic-bezier(0.34, 1.32, 0.64, 1)` for the drop settle.
fn rules_spring(t: f32) -> f32 {
    if t <= 0. {
        return 0.;
    }
    if t >= 1. {
        return 1.;
    }
    let point_at = |s: f32| {
        let u = 1. - s;
        let x = 3. * u * u * s * 0.34 + 3. * u * s * s * 0.64 + s * s * s;
        let y = 3. * u * u * s * 1.32 + 3. * u * s * s + s * s * s;
        (x, y)
    };
    let (mut low, mut high) = (0., 1.);
    for _ in 0..20 {
        let mid = (low + high) / 2.;
        if point_at(mid).0 < t {
            low = mid;
        } else {
            high = mid;
        }
    }
    point_at((low + high) / 2.).1
}
fn rules_drag_bounds(window: &Window) -> Bounds<Pixels> {
    let area = window.viewport_size();
    let z = |n| crate::size_ui::pixels(n, window);
    let width = z(780.).min(area.width * 0.96);
    let height = z(640.).min(area.height * 0.94);
    Bounds::new(
        point(
            (area.width - width) / 2. + z(188.),
            (area.height - height) / 2. + z(8.),
        ),
        size((width - z(196.)).max(px(0.)), (height - z(16.)).max(px(0.))),
    )
}
impl RulesViewState {
    fn focus(&self, key: &str, cx: &App) -> FocusHandle {
        self.focus
            .borrow_mut()
            .entry(key.to_owned())
            .or_insert_with(|| cx.focus_handle())
            .clone()
    }
}

/// Called by the controller when it creates/synchronizes a real input, never in paint.
pub(super) fn configure_rule_input(key: &str, input: &mut TextInput, cx: &mut Context<TextInput>) {
    let code = key.ends_with("-command")
        || key.ends_with("-url")
        || key.ends_with("-mcpTool")
        || matches!(key, "rules-matcher" | "rules-ccIf");
    let (size, line) = if key == "rules-name" {
        (15., 22.5)
    } else if key == "rules-ask" {
        (14.5, 18.)
    } else if key == "rules-revise" {
        (14., 18.)
    } else if code {
        if input.is_multiline() {
            (12.5, 20.)
        } else {
            (13., 19.5)
        }
    } else if key.ends_with("-prompt") {
        (13.5, 20.25)
    } else {
        (14., 21.)
    };
    input.set_typography(size, line, code, cx);
    let candidates: &[&str] = if code {
        if cfg!(target_os = "linux") {
            &["DejaVu Sans Mono", "Liberation Mono"]
        } else if cfg!(target_os = "windows") {
            &["Consolas", "Cascadia Mono", "Cascadia Code"]
        } else {
            &["Menlo", "SF Mono", "Monaco"]
        }
    } else if cfg!(target_os = "linux") {
        &["Noto Sans"]
    } else if cfg!(target_os = "windows") {
        &["Segoe UI"]
    } else {
        &[".SystemUIFont"]
    };
    let names = cx.text_system().all_font_names();
    if !code {
        input.set_font_family(SharedString::from(candidates[0].to_owned()), cx);
    }
    if let Some(family) = candidates
        .iter()
        .find(|family| names.iter().any(|name| name.eq_ignore_ascii_case(family)))
    {
        input.set_font_family(SharedString::from((*family).to_owned()), cx);
    }
    input.set_font_weight(
        FontWeight(if key == "rules-name" {
            650.
        } else if key == "rules-ask" || key == "rules-revise" {
            400.
        } else {
            500.
        }),
        cx,
    );
    if key == "rules-name" {
        input.set_centered(cx);
    }
    if key == "rules-ask" || key == "rules-revise" {
        input.set_auto_height(Some(if key == "rules-ask" { 144. } else { 124. }), cx);
    } else if key.ends_with("-prompt") || key.ends_with("-command") {
        input.set_auto_height(None, cx);
    }
}

#[derive(Clone, Copy)]
struct Ink {
    fg: u32,
    primary: f32,
    light: bool,
    accent: u32,
    on: u32,
}
impl Ink {
    fn fg(self, a: f32) -> Hsla {
        rgb(self.fg).opacity(a).into()
    }
}
fn rules_theme(choice: &str, dark: bool) -> &'static str {
    match choice {
        "light" => "light",
        "dark" => "dark",
        "system" => {
            if dark {
                "dark"
            } else {
                "light"
            }
        }
        _ => "basalt",
    }
}
fn glyph(name: &str, size: f32) -> Svg {
    svg()
        .path(format!("rules/{name}.svg"))
        .size(design(size))
        .text_color(white())
        .flex_shrink_0()
}
fn color(kind: &str) -> u32 {
    match kind {
        "when" | "allow" | "context" => 0x0a84ff,
        "if" | "log" => 0x8e8e96,
        "ask" => 0xf78f2e,
        "deny" | "stop" => 0xee485c,
        "check" | "keepGoing" => 0x28b260,
        "notify" => 0x1aaae6,
        _ => 0x6254e8,
    }
}
fn icon_box(name: &str, kind: &str, size: f32) -> Div {
    let name = if ed::glyph(name).is_some() {
        name
    } else {
        "bolt"
    };
    div()
        .size(design(size))
        .flex_shrink_0()
        .rounded(design(7.))
        .bg(rgb(color(kind)))
        .flex()
        .items_center()
        .justify_center()
        .text_color(rgb(0xffffff))
        .child(glyph(name, size * 2. / 3.))
}
fn list(value: &Value) -> impl Iterator<Item = &Value> {
    value.as_array().into_iter().flatten()
}
fn s(value: &Value) -> &str {
    value.as_str().unwrap_or_default()
}
fn capital(text: String) -> String {
    let mut chars = text.chars();
    match chars.next() {
        Some(c) => c.to_uppercase().collect::<String>() + chars.as_str(),
        None => text,
    }
}
fn short_model(text: &str) -> String {
    if text.encode_utf16().count() > 20 {
        let mut units = 0;
        let head: String = text
            .chars()
            .take_while(|c| {
                units += c.len_utf16();
                units <= 19
            })
            .collect();
        format!("{}…", head.trim_end())
    } else {
        text.to_owned()
    }
}

impl Scoria {
    pub(super) fn cancel_rules_drag(&mut self, cx: &mut Context<Self>) {
        let gesture = self.rules_ui.view.gesture.borrow_mut().take().is_some();
        let settle = self.rules_ui.view.settle.borrow_mut().take().is_some();
        if gesture || settle {
            cx.notify();
        }
    }
    fn rules_drag_move(
        &mut self,
        event: &MouseMoveEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.settings.as_deref() != Some("rules")
            || event.pressed_button != Some(MouseButton::Left)
        {
            self.cancel_rules_drag(cx);
            return;
        }
        if self
            .rules_ui
            .view
            .gesture
            .borrow()
            .as_ref()
            .is_some_and(|gesture| gesture.payload.epoch != self.rules_ui.edit_epoch)
        {
            self.cancel_rules_drag(cx);
            return;
        }
        let mut gesture = self.rules_ui.view.gesture.borrow_mut();
        let Some(gesture) = gesture.as_mut() else {
            return;
        };
        let was_lifted = gesture.lifted;
        let dy = event.position.y - gesture.down.y;
        if !gesture.lifted && rules_drag_ready(dy, gesture.threshold) {
            gesture.lifted = true;
        }
        gesture.at = event.position;
        if gesture.lifted {
            gesture.to = rules_drag_destination(gesture.payload.index, &gesture.boxes, dy);
        }
        if gesture.lifted || was_lifted {
            window.prevent_default();
            cx.stop_propagation();
            cx.notify();
        }
    }
    fn rules_drag_release(
        &mut self,
        event: &MouseUpEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if event.button != MouseButton::Left {
            return;
        }
        let Some(gesture) = self.rules_ui.view.gesture.borrow_mut().take() else {
            return;
        };
        cx.notify();
        if !gesture.lifted || self.settings.as_deref() != Some("rules") {
            return;
        }
        let dy = gesture.at.y - gesture.down.y;
        let original = gesture
            .boxes
            .iter()
            .find(|(index, _)| *index == gesture.payload.index)
            .map(|(_, bounds)| *bounds);
        let drag = gesture.payload;
        let Some(edit) = &self.rules_ui.editing else {
            return;
        };
        if drag.owner != cx.entity_id()
            || drag.epoch != self.rules_ui.edit_epoch
            || drag.snapshot.as_ref() != ed::serialize(&edit.rule[&drag.part])
        {
            return;
        }
        let to = gesture.to;
        let lifted_top = original
            .map(|bounds| rules_drag_preview_origin(bounds, dy, rules_drag_bounds(window)).y);
        let moved = to != drag.index;
        let snapshot = drag.snapshot.clone();
        let mut placed_top = None;
        if moved {
            self.rules_command(RC::Move(drag.part.clone(), drag.index, to), window, cx);
            let changed = self
                .rules_ui
                .editing
                .as_ref()
                .is_some_and(|edit| ed::serialize(&edit.rule[&drag.part]) != snapshot.as_ref());
            if changed {
                placed_top = rules_drag_placed_top(
                    &gesture.boxes,
                    drag.index,
                    to,
                    crate::size_ui::pixels(14., window),
                );
            }
        } else {
            placed_top = original.map(|bounds| bounds.top());
        }
        // Source settles the placed block from the lifted point with the original
        // 420ms spring. The copied clone is replaced by the real block at drop.
        if let (Some(lifted_top), Some(placed_top)) = (lifted_top, placed_top)
            && !cx.reduce_motion()
            && self.rules_ui.editing.is_some()
        {
            let token = self.rules_ui.view.settle_serial.get().wrapping_add(1);
            self.rules_ui.view.settle_serial.set(token);
            *self.rules_ui.view.settle.borrow_mut() = Some(RuleDropSettle {
                part: drag.part.clone(),
                index: to,
                offset: lifted_top - placed_top,
                token,
            });
            let part = drag.part.clone();
            cx.spawn(async move |this, cx| {
                cx.background_executor()
                    .timer(Duration::from_millis(440))
                    .await;
                let _ = this.update(cx, |this, cx| {
                    let clear = {
                        let mut settle = this.rules_ui.view.settle.borrow_mut();
                        if settle.as_ref().is_some_and(|settle| {
                            settle.token == token && settle.part == part && settle.index == to
                        }) {
                            settle.take();
                            true
                        } else {
                            false
                        }
                    };
                    if clear {
                        cx.notify();
                    }
                });
            })
            .detach();
        }
        window.prevent_default();
        cx.stop_propagation();
    }
    fn rules_ink(&self) -> Ink {
        let theme = rules_theme(&self.prefs.theme, self.system_dark);
        let colors = scoria::theme_preview::colors(theme).expect("resolved application theme");
        Ink {
            fg: colors.foreground,
            primary: if theme == "basalt" { 0.92 } else { 0.85 },
            light: theme == "light",
            accent: colors.accent,
            on: match theme {
                "basalt" => 0x0e1114,
                "light" => 0xffffff,
                _ => 0x0f0f0f,
            },
        }
    }
    fn rule_control(
        &self,
        id: String,
        label: String,
        command: RC,
        enabled: bool,
        cx: &Context<Self>,
    ) -> Stateful<Div> {
        let ink = self.rules_ink();
        let primary = matches!(&command, RC::Trust | RC::Adapt);
        self.rule_control_base(id, label, command, enabled, cx)
            .when(enabled, |s| {
                s.hover(move |s| {
                    s.bg(if primary {
                        rgb(ink.accent).opacity(0.9).into()
                    } else {
                        ink.fg(0.12)
                    })
                })
            })
    }
    fn rule_control_base(
        &self,
        id: String,
        label: String,
        command: RC,
        enabled: bool,
        cx: &Context<Self>,
    ) -> Stateful<Div> {
        let ink = self.rules_ink();
        let keyboard = command.clone();
        let primary = matches!(&command, RC::Trust | RC::Adapt);
        let focus = self.rules_ui.view.focus(&id, cx);
        div()
            .id(SharedString::from(id))
            .track_focus(&focus)
            .tab_stop(enabled)
            .role(Role::Button)
            .aria_label(label.clone())
            .cursor(if enabled {
                CursorStyle::PointingHand
            } else {
                CursorStyle::Arrow
            })
            .flex()
            .items_center()
            .justify_center()
            .gap(design(7.))
            .min_h(design(32.))
            .px(design(12.))
            .rounded(design(16.))
            .text_size(design(13.5))
            .font_weight(FontWeight::SEMIBOLD)
            .text_color(ink.fg(ink.primary))
            .bg(ink.fg(0.07))
            .when(primary, |s| s.bg(rgb(ink.accent)).text_color(rgb(ink.on)))
            .when(!enabled, |s| s.opacity(0.4))
            .focus_visible(move |s| s.border_2().border_color(ink.fg(0.35)).opacity(1.))
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .on_click(cx.listener(move |this, _, window, cx| {
                cx.stop_propagation();
                if enabled {
                    this.rules_command(command.clone(), window, cx)
                }
            }))
            .on_key_down(cx.listener(move |this, event: &KeyDownEvent, window, cx| {
                if enabled && matches!(event.keystroke.key.as_str(), "enter" | "space") {
                    this.rules_command(keyboard.clone(), window, cx);
                    window.prevent_default();
                    cx.stop_propagation();
                }
            }))
    }
    fn rule_button(
        &self,
        id: &str,
        label: &str,
        command: RC,
        enabled: bool,
        cx: &Context<Self>,
    ) -> AnyElement {
        let import = matches!(&command, RC::Import);
        let footer = matches!(&command, RC::Import | RC::Folder);
        let ink = self.rules_ink();
        self.rule_control(id.to_owned(), label.to_owned(), command, enabled, cx)
            .when(footer, |s| {
                s.text_size(design(12.5)).text_color(ink.fg(0.65))
            })
            .when(import, |s| {
                s.text_size(design(12.5))
                    .child(glyph("reply", 12.).text_color(ink.fg(0.6)))
            })
            .child(label.to_owned())
            .into_any_element()
    }
    fn rule_words(&self, text: String) -> AnyElement {
        div().child(text).into_any_element()
    }
    fn rule_token(&self, pick: Pick, text: String, cx: &Context<Self>) -> AnyElement {
        let ink = self.rules_ink();
        let key = format!("{pick:?}");
        let anchors = self.rules_ui.view.anchors.clone();
        let anchor_key = key.clone();
        let focus = self.rules_ui.view.focus("menu", cx);
        self.rule_control(
            format!("rules-token-{key}"),
            text.clone(),
            RC::Menu(pick.clone()),
            true,
            cx,
        )
        .h(design(28.))
        .min_h(design(28.))
        .px(design(if pick == Pick::Model { 11. } else { 10. }))
        .rounded(design(if pick == Pick::Model { 14. } else { 8. }))
        .text_size(design(if pick == Pick::Model { 12.5 } else { 14. }))
        .font_weight(if pick == Pick::Model {
            FontWeight::SEMIBOLD
        } else {
            FontWeight::MEDIUM
        })
        .text_color(ink.fg(0.66))
        .bg(ink.fg(0.08))
        .when(pick == Pick::Model, |s| s.mb(design(3.)))
        .when(self.rules_ui.menu.as_ref() == Some(&pick), |s| {
            s.opacity(0.)
        })
        .on_click(cx.listener(move |_, _, window, cx| focus.focus(window, cx)))
        .child(text)
        .child(glyph("arrows", 8.).h(design(12.)).text_color(ink.fg(0.45)))
        .child(
            canvas(
                move |bounds, _, _| {
                    anchors.borrow_mut().insert(anchor_key.clone(), bounds);
                },
                |_, _, _, _| {},
            )
            .absolute()
            .inset_0(),
        )
        .into_any_element()
    }
    fn rule_input_view(
        &self,
        key: &str,
        _text: &str,
        code: bool,
        wide: bool,
        window: &Window,
        cx: &Context<Self>,
    ) -> AnyElement {
        let ink = self.rules_ink();
        let width = if wide {
            48.
        } else {
            self.inputs
                .get(key)
                .map(|input| f32::from(input.read(cx).design_ink_width(window)).ceil() + 23.)
                .unwrap_or(48.)
                .max(48.)
        };
        div()
            .when(!wide, |s| {
                s.w(design(width))
                    .max_w_full()
                    .h(design(28.))
                    .rounded(design(8.))
                    .px(design(10.))
                    .py(design(if code { 4.25 } else { 3.5 }))
                    .bg(ink.fg(0.08))
            })
            .when(wide, |s| {
                s.w_full()
                    .min_h(design(if code { 42. } else { 64. }))
                    .mt(design(10.))
                    .mb(design(2.))
                    .px(design(13.))
                    .py(design(11.))
                    .rounded(design(10.))
                    .bg(if ink.light {
                        rgba(0x141e3c0d).into()
                    } else {
                        black().opacity(0.28)
                    })
            })
            .when(wide, |s| s.h_auto())
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .when_some(self.inputs.get(key).cloned(), |s, input| s.child(input))
            .into_any_element()
    }
    fn rule_model_title(&self) -> String {
        let models = self.offered_models();
        models
            .iter()
            .find(|model| model["id"] == self.rules_ui.model)
            .cloned()
            .or_else(|| self.resolved_model())
            .or_else(|| models.first().cloned())
            .and_then(|model| model["name"].as_str().map(str::to_owned))
            .unwrap_or_else(|| self.rule_t("noModelShort"))
    }
    fn rule_ask(&self, revise: bool, cx: &Context<Self>) -> AnyElement {
        let ink = self.rules_ink();
        let key = if revise { "rules-revise" } else { "rules-ask" };
        let busy = self.rules_ui.authoring.is_some();
        let ghost = if busy && !cx.reduce_motion() {
            glyph("ghost", 20.)
                .mb(design(7.))
                .text_color(ink.fg(0.42))
                .with_animation(
                    SharedString::from(format!("rules-{key}-ghost")),
                    Animation::new(Duration::from_millis(1800)).repeat(),
                    |el, t| el.mt(design(-3. * (t * std::f32::consts::TAU).sin())),
                )
                .into_any_element()
        } else {
            glyph("ghost", 20.)
                .mb(design(7.))
                .text_color(ink.fg(0.42))
                .into_any_element()
        };
        let mut row = div()
            .relative()
            .flex()
            .items_end()
            .gap(design(10.))
            .pl(design(15.))
            .pr(design(6.))
            .py(design(5.))
            .min_h(design(46.))
            .rounded(design(23.))
            .border_1()
            .border_color(ink.fg(if busy { 0.25 } else { 0.07 }))
            .bg(ink.fg(0.06));
        row = row
            .child(ghost)
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .min_h(design(34.))
                    .py(design(8.))
                    .when_some(self.inputs.get(key).cloned(), |s, input| s.child(input)),
            )
            .child(self.rule_token(Pick::Model, short_model(&self.rule_model_title()), cx))
            .child(
                self.rule_control(
                    format!("{key}-send"),
                    self.rule_t(if revise { "reviseGo" } else { "make" }),
                    if revise { RC::Revise } else { RC::Ask },
                    !busy,
                    cx,
                )
                .size(design(34.))
                .min_h(design(34.))
                .p_0()
                .rounded_full()
                .bg(ink.fg(0.12))
                .text_color(ink.fg(ink.primary))
                .child(glyph("up", 18.).text_color(ink.fg(ink.primary))),
            );
        row.into_any_element()
    }
    pub(super) fn rules_settings(&self, window: &Window, cx: &Context<Self>) -> Vec<AnyElement> {
        let ink = self.rules_ink();
        let mut out = Vec::new();
        if self.rules_ui.editing.is_some() {
            out.push(self.rules_editor(window, cx));
        } else {
            out.push(
                div()
                    .text_size(design(14.))
                    .line_height(relative(1.45))
                    .text_color(ink.fg(0.6))
                    .mb(design(16.))
                    .child(self.rule_t("lead"))
                    .into_any_element(),
            );
            if let Some(project) = &self.rules_ui.project {
                let title = self.rule_t("project").replace(
                    "{name}",
                    project
                        .file_name()
                        .unwrap_or_default()
                        .to_string_lossy()
                        .as_ref(),
                );
                out.push(
                    div()
                        .flex()
                        .mb(design(14.))
                        .child(
                            div()
                                .flex()
                                .gap(design(3.))
                                .p(design(3.))
                                .rounded(design(12.))
                                .bg(ink.fg(0.07))
                                .child(
                                    self.rule_control(
                                        "rules-mine".into(),
                                        self.rule_t("mine"),
                                        RC::Scope(false),
                                        true,
                                        cx,
                                    )
                                    .flex_none()
                                    .h(design(28.))
                                    .min_h(design(28.))
                                    .bg(ink.fg(if !self.rules_ui.project_scope {
                                        0.14
                                    } else {
                                        0.
                                    }))
                                    .child(self.rule_t("mine")),
                                )
                                .child(
                                    self.rule_control(
                                        "rules-project".into(),
                                        title.clone(),
                                        RC::Scope(true),
                                        true,
                                        cx,
                                    )
                                    .flex_none()
                                    .h(design(28.))
                                    .min_h(design(28.))
                                    .bg(ink.fg(if self.rules_ui.project_scope {
                                        0.14
                                    } else {
                                        0.
                                    }))
                                    .child(title),
                                ),
                        )
                        .into_any_element(),
                );
            }
            if self.rules_ui.project_scope
                && !self.rules_ui.trusted
                && !self.rules_ui.rules.is_empty()
            {
                let samples: Vec<String> = self
                    .rules_ui
                    .rules
                    .iter()
                    .flat_map(|r| list(&r["then"]))
                    .filter_map(|a| a["command"].as_str().or_else(|| a["url"].as_str()))
                    .map(|v| {
                        v.split_whitespace()
                            .collect::<Vec<_>>()
                            .join(" ")
                            .chars()
                            .take(90)
                            .collect()
                    })
                    .take(4)
                    .collect();
                out.push(
                    div()
                        .flex()
                        .items_start()
                        .gap(design(10.))
                        .p(design(12.))
                        .mb(design(14.))
                        .rounded(design(12.))
                        .bg(rgb(ink.accent).opacity(0.12))
                        .text_size(design(13.))
                        .text_color(ink.fg(0.75))
                        .child(glyph("warn", 16.).text_color(rgb(ink.accent)))
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .child(
                                    div()
                                        .font_weight(FontWeight::SEMIBOLD)
                                        .child(self.rule_t("heldTitle")),
                                )
                                .child(div().mt(design(5.)).child(self.rule_t("heldText")))
                                .children(samples.into_iter().map(|v| {
                                    div()
                                        .font_family("DejaVu Sans Mono")
                                        .text_size(design(12.))
                                        .mt(design(4.))
                                        .child(format!("•  {v}"))
                                })),
                        )
                        .child(self.rule_button(
                            "rules-trust",
                            &self.rule_t("trust"),
                            RC::Trust,
                            !self.read_only,
                            cx,
                        ))
                        .into_any_element(),
                );
            }
            out.push(self.rule_ask(false, cx));
            out.push(
                div()
                    .min_h(design(13.))
                    .mt(design(6.))
                    .text_size(design(12.5))
                    .text_color(ink.fg(0.55))
                    .child(self.rules_ui.status.clone())
                    .into_any_element(),
            );
            out.push(
                div()
                    .mt(design(14.))
                    .mb(design(12.))
                    .text_size(design(22.))
                    .font_weight(FontWeight::BOLD)
                    .text_color(ink.fg(ink.primary))
                    .child(self.rule_t("all"))
                    .into_any_element(),
            );
            let mut grid = div().grid().grid_cols(3).gap(design(10.));
            for (index, rule) in self.rules_ui.rules.iter().enumerate() {
                grid = grid.child(self.rule_card(index, rule, cx));
            }
            grid = grid.child(
                self.rule_control(
                    "rules-new".into(),
                    self.rule_t("new"),
                    RC::New,
                    !self.rules_ui.loading,
                    cx,
                )
                .h(design(108.))
                .flex_col()
                .border_1()
                .border_color(ink.fg(0.10))
                .bg(transparent_black())
                .text_color(ink.fg(0.5))
                .rounded(design(18.))
                .child(glyph("plus", 24.).text_color(ink.fg(0.5)))
                .child(self.rule_t("new")),
            );
            out.push(grid.into_any_element());
            out.push(
                div()
                    .flex()
                    .flex_wrap()
                    .gap(design(8.))
                    .mt(design(18.))
                    .child(self.rule_button(
                        "rules-import",
                        &self.rule_t("fromClaude"),
                        RC::Import,
                        !self.rules_ui.loading,
                        cx,
                    ))
                    .child(self.rule_button(
                        "rules-folder",
                        &self.rule_t("file"),
                        RC::Folder,
                        self.rules_ui.file.is_some(),
                        cx,
                    ))
                    .into_any_element(),
            );
        }
        out
    }
    fn rule_card(&self, index: usize, rule: &Value, cx: &Context<Self>) -> AnyElement {
        // Validated wall kinds are populated off the UI thread by the controller.
        let kind = self
            .rules_ui
            .wall_kinds
            .get(index)
            .map(String::as_str)
            .unwrap_or("off");
        let (a, b) = match kind {
            "ask" => (0xffb04a, 0xf78f2e),
            "block" => (0xff6670, 0xee485c),
            "check" => (0x4acd78, 0x28b260),
            "script" => (0x8070ff, 0x6254e8),
            "notify" => (0x40c8f5, 0x1aaae6),
            "tell" => (0x468cff, 0x2c70f0),
            "log" => (0x787c88, 0x606470),
            _ => (0x96969e, 0x7a7a82),
        };
        let name = if scoria::localization::js_truthy(&rule["name"]) {
            ed::display(&rule["name"])
        } else {
            self.rule_t("untitled")
        };
        let when = list(&ed::editor_spec()["when"]).find(|w| w["event"] == rule["event"]);
        let icon = if kind == "wrong" {
            "warn"
        } else if kind == "off" {
            when.and_then(|w| w["icon"].as_str()).unwrap_or("bolt")
        } else {
            ed::editor_spec()["icons"][kind].as_str().unwrap_or("bolt")
        };
        let enabled = rule["on"] != false;
        self.rule_control_base(
            format!("rules-card-{index}"),
            name.clone(),
            RC::Edit(index),
            !self.rules_ui.loading,
            cx,
        )
        .relative()
        .h(design(108.))
        .pl(design(15.))
        .pr(design(13.))
        .pt(design(13.))
        .pb(design(15.))
        .rounded(design(18.))
        .flex_col()
        .items_start()
        .justify_between()
        .text_color(white())
        .bg(linear_gradient(
            160.,
            linear_color_stop(rgb(a), 0.),
            linear_color_stop(rgb(b), 1.),
        ))
        .hover(move |s| {
            s.bg(linear_gradient(
                160.,
                linear_color_stop(rgb(a), 0.),
                linear_color_stop(rgb(b), 1.),
            ))
        })
        .child(glyph(icon, 22.))
        .child(
            div()
                .w_full()
                .text_size(design(15.5))
                .line_height(relative(1.2))
                .font_weight(FontWeight::SEMIBOLD)
                .child(name),
        )
        .when(kind != "wrong", |s| {
            s.child(
                self.rule_control(
                    format!("rules-switch-{index}"),
                    self.rule_t("on"),
                    RC::Toggle(index),
                    !self.read_only,
                    cx,
                )
                .absolute()
                .top(design(10.))
                .right(design(10.))
                .size(design(28.))
                .min_h(design(28.))
                .p_0()
                .rounded_full()
                .bg(white().opacity(if enabled { 0.24 } else { 0.12 }))
                .text_color(white())
                .when(enabled, |s| s.child(glyph("tick", 13.))),
            )
        })
        .when(kind == "wrong", |s| {
            s.child(
                div()
                    .absolute()
                    .top(design(13.))
                    .right(design(13.))
                    .h(design(22.))
                    .px(design(9.))
                    .flex()
                    .items_center()
                    .rounded(design(11.))
                    .bg(white().opacity(0.24))
                    .text_size(design(12.))
                    .child(self.rule_t("needsAdapt")),
            )
        })
        .into_any_element()
    }
    fn rules_editor(&self, window: &Window, cx: &Context<Self>) -> AnyElement {
        self.rules_ui.view.targets.borrow_mut().clear();
        let edit = self.rules_ui.editing.as_ref().expect("editor");
        for part in ["if", "then"] {
            self.rules_ui
                .view
                .snapshots
                .borrow_mut()
                .insert(part.to_owned(), Rc::from(ed::serialize(&edit.rule[part])));
        }
        let rule = &edit.rule;
        let ink = self.rules_ink();
        let valid = !self.rules_ui.validating
            && self.rules_ui.checked_rule == ed::serialize(rule)
            && self.rules_ui.validation_error.is_none()
            && self.rules_ui.issues.is_empty();
        let mut body = div()
            .text_color(ink.fg(ink.primary))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(design(10.))
                    .mb(design(16.))
                    .child(
                        div().flex_1().min_w_0().flex().items_center().child(
                            self.rule_control(
                                "rules-back".into(),
                                self.rule_t("all"),
                                RC::Back,
                                true,
                                cx,
                            )
                            .h(design(30.))
                            .min_h(design(30.))
                            .pl(design(8.))
                            .pr(design(12.))
                            .rounded(design(15.))
                            .child(glyph("back", 12.).text_color(ink.fg(ink.primary)))
                            .child(self.rule_t("all")),
                        ),
                    )
                    .child(
                        div()
                            .flex_1()
                            .flex_grow(2.)
                            .min_w_0()
                            .h(design(30.))
                            .px(design(8.))
                            .py(design(3.75))
                            .when_some(self.inputs.get("rules-name").cloned(), |s, input| {
                                s.child(input)
                            }),
                    )
                    .child(div().flex_1().flex().justify_end().child(if edit.draft {
                        div().w(design(32.)).into_any_element()
                    } else {
                        self.rule_control(
                            "rules-done".into(),
                            self.rule_t("done"),
                            RC::Save,
                            !self.read_only,
                            cx,
                        )
                        .size(design(32.))
                        .min_h(design(32.))
                        .p_0()
                        .rounded_full()
                        .bg(rgb(0x0a84ff))
                        .text_color(white())
                        .child(glyph("tick", 17.))
                        .into_any_element()
                    })),
            )
            .child(self.rule_ask(true, cx));
        if !self.rules_ui.status.is_empty() {
            body = body.child(
                div()
                    .mt(design(8.))
                    .text_size(design(12.5))
                    .text_color(ink.fg(0.6))
                    .child(self.rules_ui.status.clone()),
            );
        }
        if let Some(note) = &self.rules_ui.authoring_note {
            body = body.child(
                div()
                    .flex()
                    .items_center()
                    .gap(design(10.))
                    .mt(design(14.))
                    .px(design(12.))
                    .py(design(10.))
                    .rounded(design(12.))
                    .bg(rgb(0x6254e8).opacity(0.12))
                    .text_color(ink.fg(0.78))
                    .text_size(design(13.5))
                    .line_height(design(18.))
                    .child(glyph("prompt", 16.).text_color(rgb(0x8070ff)))
                    .child(div().flex_1().min_w_0().child(note.clone())),
            );
        } else if !self.rules_ui.issues.is_empty() || self.rules_ui.validation_error.is_some() {
            body =
                body.child(
                    div()
                        .flex()
                        .items_start()
                        .gap(design(10.))
                        .p(design(12.))
                        .mt(design(14.))
                        .rounded(design(12.))
                        .bg(rgb(ink.accent).opacity(0.12))
                        .text_size(design(13.))
                        .child(glyph("warn", 20.).text_color(rgb(0xffb340)))
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .child(
                                    div()
                                        .font_weight(FontWeight::SEMIBOLD)
                                        .child(self.rule_t("cannotRun")),
                                )
                                .children(self.rules_ui.issues.iter().map(|issue| {
                                    div().mt(design(4.)).child(self.rule_issue(issue))
                                }))
                                .when_some(self.rules_ui.validation_error.clone(), |s, error| {
                                    s.child(div().mt(design(4.)).child(error))
                                }),
                        )
                        .child(self.rule_button(
                            "rules-adapt",
                            &self.rule_t(if self.rules_ui.authoring.is_some() {
                                "adapting"
                            } else {
                                "adapt"
                            }),
                            RC::Adapt,
                            self.rules_ui.authoring.is_none(),
                            cx,
                        )),
                );
        } else if !edit.words.is_empty() || !edit.pasted.is_empty() {
            let text = if !edit.words.is_empty() {
                self.rule_t("fromWords").replace("{words}", &edit.words)
            } else {
                self.rule_t(if edit.pasted == "claude" {
                    "fromClaudeCode"
                } else {
                    "fromPaste"
                })
            };
            body = body.child(
                div()
                    .flex()
                    .gap(design(10.))
                    .items_center()
                    .mt(design(14.))
                    .p(design(12.))
                    .rounded(design(12.))
                    .bg(ink.fg(0.04))
                    .text_size(design(13.))
                    .text_color(ink.fg(0.6))
                    .child(glyph(
                        if !edit.words.is_empty() {
                            "ghost"
                        } else {
                            "reply"
                        },
                        22.,
                    ))
                    .child(text),
            );
        }
        let mut chain = div().mt(design(14.));
        let event = s(&rule["event"]);
        let moment = list(&ed::editor_spec()["when"]).find(|w| {
            w["event"] == rule["event"]
                && (w.get("matcher").is_none() || w["matcher"] == rule["matcher"])
        });
        let tool = list(&ed::editor_spec()["toolEvents"]).any(|v| v == event);
        let step = list(&ed::editor_spec()["steps"]).find(|v| {
            v["matcher"] == rule["matcher"] || v["matcher"] == "" && rule.get("matcher").is_none()
        });
        let mut words = Vec::new();
        let icon;
        if tool {
            icon = step.and_then(|v| v["icon"].as_str()).unwrap_or("bolt");
            words.push(self.rule_token(Pick::When, self.rule_t(&format!("moment.{event}")), cx));
            words.push(if let Some(step) = step {
                self.rule_token(
                    Pick::Step,
                    self.rule_t(&format!(
                        "{}.{}",
                        if event == "PostToolUse" {
                            "did"
                        } else {
                            "does"
                        },
                        s(&step["key"])
                    )),
                    cx,
                )
            } else {
                self.rule_input_view(
                    "rules-matcher",
                    s(&rule["matcher"]),
                    true,
                    false,
                    window,
                    cx,
                )
            });
        } else if let Some(moment) = moment {
            icon = s(&moment["icon"]);
            words.push(self.rule_words(self.rule_t("whenAgent")));
            words.push(self.rule_token(
                Pick::When,
                self.rule_t(&format!("when.{}", s(&moment["key"]))),
                cx,
            ));
        } else {
            icon = "bolt";
            words.push(self.rule_words(self.rule_t("whenRaw")));
            words.push(self.rule_token(Pick::When, event.to_owned(), cx));
            if !s(&rule["matcher"]).is_empty() {
                words.push(self.rule_words(self.rule_t("matching")));
                words.push(self.rule_input_view(
                    "rules-matcher",
                    s(&rule["matcher"]),
                    true,
                    false,
                    window,
                    cx,
                ));
            }
        }
        chain = chain.child(self.rule_block(
            "when",
            0,
            icon,
            (words, None, Vec::new()),
            false,
            window,
            cx,
        ));
        if !s(&rule["ccIf"]).is_empty() {
            chain = chain.child(self.rule_block(
                "ccif",
                0,
                "if",
                (
                    vec![
                        self.rule_words("If it matches".into()),
                        self.rule_input_view(
                            "rules-ccIf",
                            s(&rule["ccIf"]),
                            true,
                            false,
                            window,
                            cx,
                        ),
                    ],
                    None,
                    Vec::new(),
                ),
                false,
                window,
                cx,
            ));
        }
        for (index, condition) in list(&rule["if"]).enumerate() {
            let field = s(&condition["field"]);
            let mut words = vec![
                self.rule_words(self.rule_t("if")),
                self.rule_token(
                    Pick::Field(index),
                    self.rule_t(&format!("field.{field}")),
                    cx,
                ),
            ];
            if field != "risky" {
                words.push(self.rule_token(
                    Pick::Op(index),
                    self.rule_t(&format!("op.{}", s(&condition["op"]))),
                    cx,
                ));
                words.push(self.rule_input_view(
                    &format!("rules-if-{index}-value"),
                    s(&condition["value"]),
                    false,
                    false,
                    window,
                    cx,
                ));
            }
            chain = chain.child(self.rule_block(
                "if",
                index,
                "if",
                (words, None, Vec::new()),
                false,
                window,
                cx,
            ));
        }
        let inside = list(&rule["if"]).next().is_some() || !s(&rule["ccIf"]).is_empty();
        for (index, action) in list(&rule["then"]).enumerate() {
            chain = chain.child(self.rule_action(index, action, event, inside, window, cx));
        }
        if inside {
            chain = chain.child(
                div()
                    .mt(design(10.))
                    .ml(design(14.))
                    .text_size(design(13.))
                    .text_color(ink.fg(0.4))
                    .child(self.rule_t("endIf")),
            );
        }
        body = body.child(chain);
        if let Some(conditions) = self.rules_ui.library {
            body = body.child(self.rule_library(rule, conditions, cx));
        } else {
            body = body.child(
                self.rule_control(
                    "rules-add".into(),
                    self.rule_t("addStep"),
                    RC::Library(false),
                    true,
                    cx,
                )
                .w_full()
                .h(design(40.))
                .mt(design(18.))
                .rounded(design(12.))
                .child(glyph("plus", 18.).text_color(ink.fg(ink.primary)))
                .child(self.rule_t("addStep")),
            );
        }
        body = body.child(
            div()
                .flex()
                .items_start()
                .mt(design(18.))
                .child(self.rule_button(
                    "rules-try",
                    &self.rule_t("try"),
                    RC::Try,
                    !self.rules_ui.loading,
                    cx,
                )),
        );
        if let Some(status) = &self.rules_ui.past_status {
            body = body.child(
                div()
                    .mt(design(10.))
                    .text_size(design(14.))
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(status.clone()),
            );
        }
        for item in self.rules_ui.past.iter().take(6) {
            let at = item["at"]
                .as_i64()
                .filter(|at| *at != 0)
                .and_then(chrono::DateTime::from_timestamp_millis)
                .map(|at| {
                    at.with_timezone(&chrono::Local)
                        .format("%a %H:%M")
                        .to_string()
                })
                .unwrap_or_default();
            body = body.child(
                div()
                    .flex()
                    .gap(design(12.))
                    .py(design(4.))
                    .text_size(design(13.))
                    .child(
                        div()
                            .w(design(88.))
                            .flex_shrink_0()
                            .text_color(ink.fg(0.4))
                            .child(at),
                    )
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .child(
                                div()
                                    .font_family("monospace")
                                    .text_size(design(12.))
                                    .child(s(&item["what"]).chars().take(90).collect::<String>()),
                            )
                            .child(format!(" · {}", s(&item["chat"]))),
                    ),
            );
        }
        let mut actions = div().flex().gap(design(8.)).mt(design(24.));
        if edit.draft {
            actions = actions
                .child(
                    self.rule_control(
                        "rules-save".into(),
                        self.rule_t("turnOn"),
                        RC::Save,
                        valid && !self.read_only,
                        cx,
                    )
                    .bg(rgb(ink.accent))
                    .text_color(rgb(ink.on))
                    .child(self.rule_t("turnOn")),
                )
                .child(self.rule_button(
                    "rules-discard",
                    &self.rule_t("discard"),
                    RC::Discard,
                    true,
                    cx,
                ));
        } else {
            let sure = self
                .rules_ui
                .delete_until
                .is_some_and(|deadline| deadline > std::time::Instant::now());
            actions = actions.child(
                self.rule_control(
                    "rules-delete".into(),
                    self.rule_t(if sure { "deleteSure" } else { "delete" }),
                    RC::Delete,
                    !self.read_only,
                    cx,
                )
                .text_color(rgb(0xee485c))
                .bg(rgb(0xee485c).opacity(if sure { 0.2 } else { 0.08 }))
                .child(self.rule_t(if sure { "deleteSure" } else { "delete" })),
            );
        }
        let weak = cx.weak_entity();
        body.child(actions)
            .child(
                canvas(
                    |_, _, _| {},
                    move |_, _, window, _| {
                        let moved = weak.clone();
                        window.on_mouse_event(move |event: &MouseMoveEvent, phase, window, cx| {
                            if phase == DispatchPhase::Bubble {
                                let _ = moved
                                    .update(cx, |this, cx| this.rules_drag_move(event, window, cx));
                            }
                        });
                        let released = weak.clone();
                        window.on_mouse_event(move |event: &MouseUpEvent, phase, window, cx| {
                            if phase == DispatchPhase::Bubble {
                                let _ = released.update(cx, |this, cx| {
                                    this.rules_drag_release(event, window, cx)
                                });
                            }
                        });
                    },
                )
                .absolute()
                .inset_0(),
            )
            .into_any_element()
    }
    fn rule_issue(&self, issue: &Value) -> String {
        let key = format!("problem.{}", s(&issue["code"]));
        let mut text = self.rule_t(&key);
        if text == format!("rules.{key}") {
            return s(&issue["text"]).to_owned();
        }
        if let Some(object) = issue.as_object() {
            for (key, value) in object {
                text = text.replace(&format!("{{{key}}}"), &ed::display(value));
            }
        }
        text
    }
    #[allow(clippy::too_many_arguments)]
    fn rule_block(
        &self,
        part: &str,
        index: usize,
        icon: &str,
        content: (Vec<AnyElement>, Option<String>, Vec<AnyElement>),
        inside: bool,
        window: &Window,
        cx: &Context<Self>,
    ) -> AnyElement {
        let (words, sub, extra) = content;
        let ink = self.rules_ink();
        let removable = matches!(part, "if" | "then");
        let group = SharedString::from(format!("rules-block-{part}-{index}"));
        let (drag_hidden, drag_shift, settle) = {
            let gesture = self.rules_ui.view.gesture.borrow();
            let active = gesture.as_ref().filter(|gesture| {
                gesture.lifted
                    && gesture.payload.part == part
                    && gesture.payload.epoch == self.rules_ui.edit_epoch
            });
            let hidden = active.is_some_and(|gesture| gesture.payload.index == index);
            let shift = active.map_or(px(0.), |gesture| {
                rules_drag_shift(gesture.shift, gesture.payload.index, gesture.to, index)
            });
            drop(gesture);
            let settle = self
                .rules_ui
                .view
                .settle
                .borrow()
                .as_ref()
                .filter(|settle| settle.part == part && settle.index == index)
                .map(|settle| (settle.offset, settle.token));
            (hidden, shift, settle)
        };
        let mut block = div()
            .id(group.clone())
            .group(group.clone())
            .relative()
            .mt(design(if part == "when" { 0. } else { 14. }))
            .when(inside, |s| s.ml(design(28.)))
            .when(removable, |s| s.cursor(CursorStyle::OpenHand))
            .when(drag_shift != px(0.), |s| s.top(drag_shift))
            .when(drag_hidden, |s| s.opacity(0.))
            .px(design(13.))
            .py(design(11.))
            .rounded(design(16.))
            .bg(if ink.light { white() } else { ink.fg(0.055) })
            .border_1()
            .border_color(if ink.light {
                rgba(0x141e3c14).into()
            } else {
                ink.fg(0.06)
            })
            .when(part != "when", |s| {
                s.child(
                    div()
                        .absolute()
                        .top(design(-15.))
                        .left(relative(0.5))
                        .ml(design(-1.))
                        .w(design(2.))
                        .h(design(14.))
                        .bg(ink.fg(0.14)),
                )
            })
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .items_center()
                    .gap(design(6.))
                    .min_h(design(28.))
                    .when(removable, |s| s.pr(design(19.)))
                    .text_size(design(14.5))
                    .line_height(relative(1.5))
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(icon_box(
                        icon,
                        if part == "then" {
                            icon
                        } else if part == "when" {
                            "when"
                        } else {
                            "if"
                        },
                        24.,
                    ))
                    .children(words),
            )
            .when_some(sub, |s, text| {
                s.child(
                    div()
                        .mt(design(6.))
                        .min_h(design(28.))
                        .text_size(design(13.))
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(ink.fg(0.55))
                        .child(text),
                )
            })
            .children(extra);
        if removable {
            let part = part.to_owned();
            let drag = RuleBlockDrag {
                owner: cx.entity_id(),
                epoch: self.rules_ui.edit_epoch,
                part: part.clone(),
                index,
                snapshot: self
                    .rules_ui
                    .view
                    .snapshots
                    .borrow()
                    .get(&part)
                    .cloned()
                    .unwrap_or_else(|| Rc::from("null")),
            };
            let targets = self.rules_ui.view.targets.clone();
            let target = (part.clone(), index);
            block = block
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(move |this, event: &MouseDownEvent, window, cx| {
                        this.cancel_rules_drag(cx);
                        let boxes: Vec<_> = this
                            .rules_ui
                            .view
                            .targets
                            .borrow()
                            .iter()
                            .filter(|((part, _), _)| part == &drag.part)
                            .map(|((_, index), bounds)| (*index, *bounds))
                            .collect();
                        if boxes.len() < 2 {
                            return;
                        }
                        let dragged = boxes
                            .iter()
                            .find(|(index, _)| *index == drag.index)
                            .map(|(_, bounds)| bounds.size.height)
                            .unwrap_or(px(0.));
                        let shift = dragged + crate::size_ui::pixels(14., window);
                        *this.rules_ui.view.gesture.borrow_mut() = Some(RuleGesture {
                            payload: drag.clone(),
                            down: event.position,
                            at: event.position,
                            threshold: crate::size_ui::pixels(5., window),
                            lifted: false,
                            boxes,
                            to: drag.index,
                            shift,
                        });
                    }),
                )
                .child(
                    canvas(
                        move |bounds, _, _| {
                            targets.borrow_mut().insert(target.clone(), bounds);
                        },
                        |_, _, _, _| {},
                    )
                    .absolute()
                    .inset_0(),
                )
                .child(
                    self.rule_control(
                        format!("rules-remove-{part}-{index}"),
                        self.rule_t("remove"),
                        RC::Remove(part, index),
                        true,
                        cx,
                    )
                    .absolute()
                    .top(design(14.))
                    .right(design(10.))
                    .size(design(24.))
                    .min_h(design(24.))
                    .p_0()
                    .bg(transparent_black())
                    .text_color(ink.fg(0.4))
                    .opacity(0.)
                    .group_hover(group, |s| s.opacity(1.))
                    .child(glyph("cross", 12.).text_color(ink.fg(0.4))),
                );
        }
        if let Some((offset, token)) = settle {
            let shadow_y = crate::size_ui::pixels(12., window);
            let shadow_blur = crate::size_ui::pixels(30., window);
            block
                .with_animation(
                    SharedString::from(format!("rules-settle-{part}-{index}-{token}")),
                    Animation::new(Duration::from_millis(420)).with_easing(rules_spring),
                    move |block, t| {
                        let rest = (1. - t).clamp(0., 1.);
                        block
                            .top(px(f32::from(offset) * (1. - t)))
                            .shadow(vec![BoxShadow {
                                color: black().opacity(0.25 * rest),
                                offset: point(px(0.), px(f32::from(shadow_y) * rest)),
                                blur_radius: px(f32::from(shadow_blur) * rest),
                                spread_radius: px(0.),
                                inset: false,
                            }])
                    },
                )
                .into_any_element()
        } else {
            block.into_any_element()
        }
    }
    fn rule_action(
        &self,
        index: usize,
        action: &Value,
        event: &str,
        inside: bool,
        window: &Window,
        cx: &Context<Self>,
    ) -> AnyElement {
        let kind = s(&action["type"]);
        let mut words = Vec::new();
        let mut extra = Vec::new();
        let mut sub = None;
        let label = if kind == "deny" && event == "UserPromptSubmit" {
            "denyMessage"
        } else if kind == "mcp_tool" {
            "mcp"
        } else {
            kind
        };
        words.push(self.rule_words(self.rule_t(&format!("act.{label}"))));
        let part = match kind {
            "deny" | "stop" | "keepGoing" => Some("reason"),
            "context" | "notify" => Some("text"),
            "check" => Some("command"),
            "http" => Some("url"),
            "mcp_tool" => Some("mcpTool"),
            _ => None,
        };
        if matches!(kind, "deny" | "stop") {
            words.push(self.rule_words(self.rule_t("saying")));
        }
        if let Some(part) = part {
            words.push(self.rule_input_view(
                &format!("rules-then-{index}-{part}"),
                s(&action[part]),
                matches!(part, "command" | "url" | "mcpTool"),
                false,
                window,
                cx,
            ));
        }
        if kind == "ask" {
            sub = Some(self.rule_t("act.askSub"));
        }
        if kind == "check" {
            sub = Some(self.rule_t(if matches!(event, "Stop" | "SubagentStop") {
                "act.checkStop"
            } else if event == "PreToolUse" {
                "act.checkBefore"
            } else {
                "act.checkAfter"
            }));
        }
        if kind == "command" {
            let shell = if action["shell"] == "powershell" {
                "PowerShell"
            } else if action["shell"] == "bash" {
                "Bash"
            } else if cfg!(windows) {
                "PowerShell"
            } else {
                "Bash"
            };
            words.push(self.rule_token(Pick::Shell(index), shell.to_owned(), cx));
            extra.push(self.rule_input_view(
                &format!("rules-then-{index}-command"),
                s(&action["command"]),
                true,
                true,
                window,
                cx,
            ));
            let ink = self.rules_ink();
            extra.push(
                div()
                    .flex()
                    .flex_wrap()
                    .gap(design(5.))
                    .mt(design(8.))
                    .children(["gets", "zero", "two"].into_iter().map(|key| {
                        div()
                            .px(design(7.))
                            .py(design(3.))
                            .rounded(design(5.))
                            .bg(ink.fg(0.05))
                            .text_color(ink.fg(0.45))
                            .text_size(design(12.))
                            .font_weight(FontWeight::SEMIBOLD)
                            .child(self.rule_t(&format!("io.{key}")))
                    }))
                    .into_any_element(),
            );
        } else if kind == "prompt" || kind == "agent" && !s(&action["prompt"]).is_empty() {
            extra.push(self.rule_input_view(
                &format!("rules-then-{index}-prompt"),
                s(&action["prompt"]),
                false,
                true,
                window,
                cx,
            ));
        }
        self.rule_block("then", index, kind, (words, sub, extra), inside, window, cx)
    }
    fn rule_clone_text(&self, text: String) -> AnyElement {
        div().child(text).into_any_element()
    }
    fn rule_clone_token(&self, text: String) -> AnyElement {
        let ink = self.rules_ink();
        div()
            .flex()
            .items_center()
            .justify_center()
            .gap(design(7.))
            .h(design(28.))
            .min_h(design(28.))
            .px(design(10.))
            .rounded(design(8.))
            .text_size(design(14.))
            .font_weight(FontWeight::MEDIUM)
            .text_color(ink.fg(0.66))
            .bg(ink.fg(0.08))
            .child(text)
            .child(glyph("arrows", 8.).h(design(12.)).text_color(ink.fg(0.45)))
            .into_any_element()
    }
    fn rule_clone_input(
        &self,
        key: &str,
        fallback: &str,
        code: bool,
        wide: bool,
        window: &Window,
        cx: &Context<Self>,
    ) -> AnyElement {
        let ink = self.rules_ink();
        let live = self.inputs.get(key);
        let text = match live {
            Some(input) => input.read(cx).text().to_owned(),
            None if fallback.is_empty() => String::new(),
            None => ed::display(&json!(fallback)),
        };
        let width = if wide {
            48.
        } else {
            live.map(|input| f32::from(input.read(cx).design_ink_width(window)).ceil() + 23.)
                .unwrap_or(48.)
                .max(48.)
        };
        let family = if code {
            if cfg!(target_os = "linux") {
                "DejaVu Sans Mono"
            } else if cfg!(target_os = "windows") {
                "Consolas"
            } else {
                "Menlo"
            }
        } else if cfg!(target_os = "linux") {
            "Noto Sans"
        } else if cfg!(target_os = "windows") {
            "Segoe UI"
        } else {
            ".SystemUIFont"
        };
        let size = if code {
            if wide { 12.5 } else { 13. }
        } else if wide {
            13.5
        } else {
            14.
        };
        let line = if code && wide { 1.6 } else { 1.5 };
        let mut field = div()
            .when(!wide, |s| {
                s.w(design(width))
                    .max_w_full()
                    .h(design(28.))
                    .rounded(design(8.))
                    .px(design(10.))
                    .py(design(if code { 4.25 } else { 3.5 }))
                    .bg(ink.fg(0.08))
                    .overflow_hidden()
                    .whitespace_nowrap()
            })
            .when(wide, |s| {
                s.w_full()
                    .min_h(design(if code { 42. } else { 64. }))
                    .mt(design(10.))
                    .mb(design(2.))
                    .px(design(13.))
                    .py(design(11.))
                    .rounded(design(10.))
                    .bg(if ink.light {
                        rgba(0x141e3c0d).into()
                    } else {
                        black().opacity(0.28)
                    })
                    .whitespace_normal()
            })
            .text_size(design(size))
            .line_height(relative(line))
            .font_family(family)
            .font_weight(FontWeight::MEDIUM)
            .text_color(ink.fg(ink.primary));
        if wide {
            field = field.child(div().child(text));
        } else {
            field = field
                .flex()
                .items_center()
                .child(div().whitespace_nowrap().child(text));
        }
        field.into_any_element()
    }
    fn rule_clone_condition_parts(
        &self,
        index: usize,
        condition: &Value,
        window: &Window,
        cx: &Context<Self>,
    ) -> Vec<AnyElement> {
        let field = s(&condition["field"]);
        let mut words = vec![
            self.rule_clone_text(self.rule_t("if")),
            self.rule_clone_token(self.rule_t(&format!("field.{field}"))),
        ];
        if field != "risky" {
            words.push(self.rule_clone_token(self.rule_t(&format!("op.{}", s(&condition["op"])))));
            let fallback = if scoria::localization::js_truthy(&condition["value"]) {
                ed::display(&condition["value"])
            } else {
                String::new()
            };
            words.push(self.rule_clone_input(
                &format!("rules-if-{index}-value"),
                &fallback,
                false,
                false,
                window,
                cx,
            ));
        }
        words
    }
    fn rule_clone_action_parts(
        &self,
        index: usize,
        action: &Value,
        event: &str,
        window: &Window,
        cx: &Context<Self>,
    ) -> (String, Vec<AnyElement>, Option<String>, Vec<AnyElement>) {
        let kind = s(&action["type"]).to_owned();
        let mut words = Vec::new();
        let mut extra = Vec::new();
        let mut sub = None;
        let label = if kind == "deny" && event == "UserPromptSubmit" {
            "denyMessage"
        } else if kind == "mcp_tool" {
            "mcp"
        } else {
            kind.as_str()
        };
        words.push(self.rule_clone_text(self.rule_t(&format!("act.{label}"))));
        let part = match kind.as_str() {
            "deny" | "stop" | "keepGoing" => Some("reason"),
            "context" | "notify" => Some("text"),
            "check" => Some("command"),
            "http" => Some("url"),
            "mcp_tool" => Some("mcpTool"),
            _ => None,
        };
        if matches!(kind.as_str(), "deny" | "stop") {
            words.push(self.rule_clone_text(self.rule_t("saying")));
        }
        if let Some(part) = part {
            let fallback = if part == "mcpTool" {
                let label = [&action["server"], &action["tool"]]
                    .into_iter()
                    .filter(|value| scoria::localization::js_truthy(value))
                    .map(ed::display)
                    .collect::<Vec<_>>()
                    .join(" · ");
                if label.is_empty() {
                    "MCP".to_owned()
                } else {
                    label
                }
            } else if scoria::localization::js_truthy(&action[part]) {
                ed::display(&action[part])
            } else {
                String::new()
            };
            words.push(self.rule_clone_input(
                &format!("rules-then-{index}-{part}"),
                &fallback,
                matches!(part, "command" | "url" | "mcpTool"),
                false,
                window,
                cx,
            ));
        }
        if kind == "ask" {
            sub = Some(self.rule_t("act.askSub"));
        }
        if kind == "check" {
            sub = Some(self.rule_t(if matches!(event, "Stop" | "SubagentStop") {
                "act.checkStop"
            } else if event == "PreToolUse" {
                "act.checkBefore"
            } else {
                "act.checkAfter"
            }));
        }
        if kind == "command" {
            let shell = if action["shell"] == "powershell" {
                "PowerShell"
            } else if action["shell"] == "bash" {
                "Bash"
            } else if cfg!(windows) {
                "PowerShell"
            } else {
                "Bash"
            };
            words.push(self.rule_clone_token(shell.to_owned()));
            let fallback = if scoria::localization::js_truthy(&action["command"]) {
                ed::display(&action["command"])
            } else {
                String::new()
            };
            extra.push(self.rule_clone_input(
                &format!("rules-then-{index}-command"),
                &fallback,
                true,
                true,
                window,
                cx,
            ));
            let ink = self.rules_ink();
            extra.push(
                div()
                    .flex()
                    .flex_wrap()
                    .gap(design(5.))
                    .mt(design(8.))
                    .children(["gets", "zero", "two"].into_iter().map(|key| {
                        div()
                            .px(design(7.))
                            .py(design(3.))
                            .rounded(design(5.))
                            .bg(ink.fg(0.05))
                            .text_color(ink.fg(0.45))
                            .text_size(design(12.))
                            .font_weight(FontWeight::SEMIBOLD)
                            .child(self.rule_t(&format!("io.{key}")))
                    }))
                    .into_any_element(),
            );
        } else if kind == "prompt" || kind == "agent" && !s(&action["prompt"]).is_empty() {
            let fallback = if scoria::localization::js_truthy(&action["prompt"]) {
                ed::display(&action["prompt"])
            } else {
                String::new()
            };
            extra.push(self.rule_clone_input(
                &format!("rules-then-{index}-prompt"),
                &fallback,
                false,
                true,
                window,
                cx,
            ));
        }
        (kind, words, sub, extra)
    }
    fn rule_drag_clone(
        &self,
        gesture: &RuleGesture,
        window: &Window,
        cx: &Context<Self>,
    ) -> Option<AnyElement> {
        let rule = &self.rules_ui.editing.as_ref()?.rule;
        let original = gesture
            .boxes
            .iter()
            .find(|(index, _)| *index == gesture.payload.index)?
            .1;
        let part = gesture.payload.part.as_str();
        let index = gesture.payload.index;
        let event = s(&rule["event"]);
        let (icon, kind, words, sub, extra) = match part {
            "if" => {
                let condition = list(&rule["if"]).nth(index)?;
                let words = self.rule_clone_condition_parts(index, condition, window, cx);
                ("if".to_owned(), "if".to_owned(), words, None, Vec::new())
            }
            "then" => {
                let action = list(&rule["then"]).nth(index)?;
                let (kind, words, sub, extra) =
                    self.rule_clone_action_parts(index, action, event, window, cx);
                (kind.clone(), kind, words, sub, extra)
            }
            _ => return None,
        };
        let ink = self.rules_ink();
        let dy = gesture.at.y - gesture.down.y;
        let origin = rules_drag_preview_origin(original, dy, rules_drag_bounds(window));
        let shadow_y = crate::size_ui::pixels(14., window);
        let shadow_blur = crate::size_ui::pixels(34., window);
        Some(
            div()
                .id("rules-drag-clone")
                .absolute()
                .left(origin.x)
                .top(origin.y)
                .w(original.size.width)
                .min_h(original.size.height)
                .px(design(13.))
                .py(design(11.))
                .rounded(design(16.))
                .bg(if ink.light { white() } else { ink.fg(0.055) })
                .border_1()
                .border_color(if ink.light {
                    rgba(0x141e3c14).into()
                } else {
                    ink.fg(0.06)
                })
                .shadow(vec![
                    BoxShadow {
                        color: ink.fg(0.1),
                        offset: point(px(0.), px(0.)),
                        blur_radius: px(0.),
                        spread_radius: crate::size_ui::pixels(1., window),
                        inset: true,
                    },
                    BoxShadow {
                        color: black().opacity(0.28),
                        offset: point(px(0.), shadow_y),
                        blur_radius: shadow_blur,
                        spread_radius: px(0.),
                        inset: false,
                    },
                ])
                .cursor(CursorStyle::ClosedHand)
                .occlude()
                .text_color(ink.fg(ink.primary))
                .child(
                    div()
                        .absolute()
                        .top(design(-15.))
                        .left(relative(0.5))
                        .ml(design(-1.))
                        .w(design(2.))
                        .h(design(14.))
                        .bg(ink.fg(0.14)),
                )
                .child(
                    div()
                        .flex()
                        .flex_wrap()
                        .items_center()
                        .gap(design(6.))
                        .min_h(design(28.))
                        .pr(design(19.))
                        .text_size(design(14.5))
                        .line_height(relative(1.5))
                        .font_weight(FontWeight::SEMIBOLD)
                        .child(icon_box(
                            icon.as_str(),
                            if part == "then" { kind.as_str() } else { "if" },
                            24.,
                        ))
                        .children(words),
                )
                .when_some(sub, |s, text| {
                    s.child(
                        div()
                            .mt(design(6.))
                            .min_h(design(28.))
                            .text_size(design(13.))
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(ink.fg(0.55))
                            .child(text),
                    )
                })
                .children(extra)
                .child(
                    div()
                        .absolute()
                        .top(design(14.))
                        .right(design(10.))
                        .size(design(24.))
                        .flex()
                        .items_center()
                        .justify_center()
                        .rounded_full()
                        .child(glyph("cross", 12.).text_color(ink.fg(0.4))),
                )
                .into_any_element(),
        )
    }
    fn rule_library(&self, rule: &Value, conditions: bool, cx: &Context<Self>) -> AnyElement {
        let ink = self.rules_ink();
        let fields = ed::fields(rule);
        let conditions = conditions && !fields.is_empty();
        let mut head = div()
            .flex()
            .items_center()
            .justify_between()
            .mb(design(10.));
        if fields.is_empty() {
            head = head.child(
                div()
                    .text_size(design(13.5))
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(self.rule_t("actions")),
            );
        } else {
            head = head.child(
                div()
                    .flex()
                    .gap(design(3.))
                    .p(design(3.))
                    .rounded(design(12.))
                    .bg(ink.fg(0.07))
                    .children([(false, "actions"), (true, "conditions")].into_iter().map(
                        |(part, label)| {
                            let focus = self
                                .rules_ui
                                .view
                                .focus(&format!("rules-library-{label}"), cx);
                            div()
                                .id(SharedString::from(format!("rules-library-{label}")))
                                .track_focus(&focus)
                                .tab_stop(true)
                                .role(Role::Tab)
                                .cursor_pointer()
                                .px(design(12.))
                                .h(design(28.))
                                .flex()
                                .items_center()
                                .justify_center()
                                .rounded(design(9.))
                                .text_size(design(13.))
                                .font_weight(FontWeight::SEMIBOLD)
                                .bg(ink.fg(if conditions == part { 0.14 } else { 0. }))
                                .child(self.rule_t(label))
                                .on_click(cx.listener(move |this, _, window, cx| {
                                    if this.rules_ui.library != Some(part) {
                                        this.rules_command(RC::Library(part), window, cx)
                                    }
                                }))
                                .on_key_down(cx.listener(
                                    move |this, event: &KeyDownEvent, window, cx| {
                                        if matches!(event.keystroke.key.as_str(), "enter" | "space")
                                        {
                                            if this.rules_ui.library != Some(part) {
                                                this.rules_command(RC::Library(part), window, cx)
                                            }
                                            window.prevent_default();
                                            cx.stop_propagation();
                                        }
                                    },
                                ))
                        },
                    )),
            );
        }
        head = head.child(
            self.rule_control(
                "rules-library-close".into(),
                self.rule_t("remove"),
                RC::Library(conditions),
                true,
                cx,
            )
            .size(design(28.))
            .min_h(design(28.))
            .p_0()
            .child(glyph("cross", 13.).text_color(ink.fg(0.5))),
        );
        let choices: Vec<String> = if conditions {
            fields.into_iter().map(str::to_owned).collect()
        } else {
            list(&scoria::rules::schema()["can"][s(&rule["event"])])
                .chain(list(&ed::editor_spec()["handlers"]))
                .filter_map(Value::as_str)
                .map(str::to_owned)
                .collect()
        };
        div()
            .mt(design(18.))
            .p(design(10.))
            .pb(design(12.))
            .rounded(design(16.))
            .border_1()
            .border_color(ink.fg(0.07))
            .bg(ink.fg(0.05))
            .child(head)
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .gap(design(6.))
                    .children(choices.into_iter().map(|key| {
                        let part = if conditions { "if" } else { "then" };
                        let label = self.rule_t(&format!(
                            "{}.{key}",
                            if conditions { "field" } else { "add" }
                        ));
                        self.rule_control(
                            format!("rules-add-{part}-{key}"),
                            label.clone(),
                            RC::Add(part.to_owned(), key.clone()),
                            true,
                            cx,
                        )
                        .h(design(34.))
                        .min_h(design(34.))
                        .pl(design(5.))
                        .pr(design(12.))
                        .rounded(design(17.))
                        .child(
                            icon_box(
                                if conditions { "if" } else { &key },
                                if conditions { "if" } else { &key },
                                24.,
                            )
                            .rounded_full(),
                        )
                        .child(label)
                    })),
            )
            .into_any_element()
    }
    pub(super) fn rules_popover(&self, window: &Window, cx: &Context<Self>) -> Option<AnyElement> {
        if let Some(gesture) = self
            .rules_ui
            .view
            .gesture
            .borrow()
            .as_ref()
            .filter(|gesture| gesture.lifted)
        {
            return self.rule_drag_clone(gesture, window, cx);
        }
        let Some(pick) = self.rules_ui.menu.clone() else {
            self.rules_ui.view.menu_key.borrow_mut().clear();
            return None;
        };
        let ink = self.rules_ink();
        let key = format!("{pick:?}");
        let spec = ed::editor_spec();
        let rule = self
            .rules_ui
            .editing
            .as_ref()
            .map(|edit| &edit.rule)
            .unwrap_or(&Value::Null);
        let current = match &pick {
            Pick::When => list(&spec["when"])
                .find(|item| {
                    item["event"] == rule["event"]
                        && (item.get("matcher").is_none() || item["matcher"] == rule["matcher"])
                })
                .map(|item| s(&item["key"]).to_owned())
                .unwrap_or_default(),
            Pick::Step => list(&spec["steps"])
                .find(|item| item["matcher"] == rule["matcher"])
                .map(|item| s(&item["key"]).to_owned())
                .unwrap_or_default(),
            Pick::Field(index) => s(&rule["if"][index]["field"]).to_owned(),
            Pick::Op(index) => s(&rule["if"][index]["op"]).to_owned(),
            Pick::Shell(index) => rule["then"][index]["shell"]
                .as_str()
                .unwrap_or("powershell")
                .to_owned(),
            Pick::Model => {
                let models = self.offered_models();
                models
                    .iter()
                    .find(|model| model["id"] == self.rules_ui.model)
                    .cloned()
                    .or_else(|| self.resolved_model())
                    .or_else(|| models.first().cloned())
                    .map(|model| s(&model["id"]).to_owned())
                    .unwrap_or_default()
            }
        };
        let opened = *self.rules_ui.view.menu_key.borrow() != key;
        if opened {
            *self.rules_ui.view.menu_key.borrow_mut() = key.clone();
            *self.rules_ui.view.group.borrow_mut() = list(&spec["when"])
                .find(|item| item["key"] == current)
                .map(|item| s(&item["group"]).to_owned())
                .unwrap_or_else(|| "step".into());
            *self.rules_ui.view.pointed.borrow_mut() = 0;
        }
        let group = self.rules_ui.view.group.borrow().clone();
        // (value, localized label, optional glyph). Source tables are shared with the controller.
        let rows: Vec<(String, String, String)> = match &pick {
            Pick::When => list(&spec["when"])
                .filter(|item| item["group"] == group)
                .map(|item| {
                    (
                        s(&item["key"]).to_owned(),
                        self.rule_t(&format!("when.{}", s(&item["key"]))),
                        s(&item["icon"]).to_owned(),
                    )
                })
                .collect(),
            Pick::Step => list(&spec["steps"])
                .map(|item| {
                    (
                        s(&item["key"]).to_owned(),
                        self.rule_t(&format!("does.{}", s(&item["key"]))),
                        s(&item["icon"]).to_owned(),
                    )
                })
                .chain(std::iter::once((
                    "custom".into(),
                    self.rule_t("customTools"),
                    String::new(),
                )))
                .collect(),
            Pick::Field(_) => ed::fields(rule)
                .into_iter()
                .map(|key| {
                    (
                        key.to_owned(),
                        self.rule_t(&format!("field.{key}")),
                        String::new(),
                    )
                })
                .collect(),
            Pick::Op(index) => std::iter::once("inFolder")
                .filter(|_| rule["if"][index]["field"] == "path")
                .chain(list(&spec["ops"]).filter_map(Value::as_str))
                .map(|key| {
                    (
                        key.to_owned(),
                        self.rule_t(&format!("op.{key}")),
                        String::new(),
                    )
                })
                .collect(),
            Pick::Shell(_) => vec![
                ("powershell".into(), "PowerShell".into(), String::new()),
                ("bash".into(), "Bash".into(), String::new()),
            ],
            Pick::Model => self
                .offered_models()
                .iter()
                .map(|model| {
                    (
                        s(&model["id"]).to_owned(),
                        if scoria::localization::js_truthy(&model["name"]) {
                            ed::display(&model["name"])
                        } else {
                            s(&model["id"]).to_owned()
                        },
                        String::new(),
                    )
                })
                .collect(),
        };
        let viewport = window.viewport_size();
        let z = |v| crate::size_ui::pixels(v, window);
        let dialog_w = z(780.).min(viewport.width * 0.96);
        let dialog_h = z(640.).min(viewport.height * 0.94);
        let left = (viewport.width - dialog_w) / 2. + z(180.);
        let right = (viewport.width + dialog_w) / 2.;
        let top = (viewport.height - dialog_h) / 2.;
        let mut font = window.text_style().font();
        font.family = if cfg!(target_os = "linux") {
            "Noto Sans"
        } else if cfg!(target_os = "windows") {
            "Segoe UI"
        } else {
            ".SystemUIFont"
        }
        .into();
        font.weight = FontWeight(550.);
        let intrinsic = rows
            .iter()
            .map(|(value, label, icon)| {
                window
                    .text_system()
                    .shape_line(
                        SharedString::from(capital(label.clone())),
                        z(14.),
                        &[TextRun {
                            len: capital(label.clone()).len(),
                            font: font.clone(),
                            color: ink.fg(ink.primary),
                            background_color: None,
                            underline: None,
                            strikethrough: None,
                        }],
                        None,
                    )
                    .width()
                    + z(24.
                        + if icon.is_empty() { 0. } else { 32. }
                        + if value == &current { 22. } else { 0. })
            })
            .max_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal))
            .unwrap_or(z(218.));
        let width = (if pick == Pick::When {
            z(300.)
        } else {
            z(218.).max(intrinsic)
        })
        .min((right - left - z(16.)).max(z(80.)));
        let step_menu = pick == Pick::Step;
        let row_height = |row: &(String, String, String)| {
            if step_menu && row.0 == "custom" {
                45.
            } else if row.2.is_empty() {
                36.
            } else {
                38.
            }
        };
        let header = if pick == Pick::When { z(42.) } else { px(0.) };
        let height =
            (z(rows.iter().map(row_height).sum::<f32>() + 12.) + header).min(dialog_h - z(16.));
        let anchor = self
            .rules_ui
            .view
            .anchors
            .borrow()
            .get(&key)
            .copied()
            .unwrap_or(Bounds::new(
                point(left + z(24.), top + z(90.)),
                size(z(80.), z(28.)),
            ));
        let selected = rows.iter().position(|(value, _, _)| value == &current);
        if opened {
            *self.rules_ui.view.pointed.borrow_mut() = selected.unwrap_or(0);
        }
        let wanted = if let Some(selected) = selected {
            // Source offsetTop is relative to its positioned list; the tab header is excluded.
            let preceding = rows.iter().take(selected).map(row_height).sum::<f32>();
            anchor.origin.y
                + anchor.size.height / 2.
                + if pick == Pick::When { z(5.) } else { px(0.) }
                - z(preceding + row_height(&rows[selected]) / 2. + 5.)
        } else if anchor.bottom() + z(6.) + height > top + dialog_h - z(8.) {
            anchor.origin.y - z(6.) - height
        } else {
            anchor.bottom() + z(6.)
        };
        let x = (anchor.origin.x - z(8.))
            .max(left + z(8.))
            .min(right - z(8.) - width);
        let y = wanted.max(top + z(8.)).min(top + dialog_h - z(8.) - height);
        let focus = self.rules_ui.view.focus("menu", cx);
        let key_rows = rows.clone();
        let key_pick = pick.clone();
        let mut menu = div()
            .id("rules-popup")
            .track_focus(&focus)
            .key_context("RulesMenu")
            .absolute()
            .left(x)
            .top(y)
            .w(width)
            .max_h(height)
            .p(design(5.))
            .rounded(design(20.))
            .border_1()
            .border_color(if ink.light {
                rgba(0x141e3c17).into()
            } else {
                white().opacity(0.1)
            })
            // GPUI has no backdrop-filter surface. An opaque, readable fallback
            // is explicit until a real compositor-backed blur implementation exists.
            .bg(rgb(
                match rules_theme(&self.prefs.theme, self.system_dark) {
                    "basalt" => 0x4d555b,
                    "light" => 0xf3f3f3,
                    _ => 0x494949,
                },
            ))
            .occlude()
            .text_color(ink.fg(ink.primary))
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .on_key_down(cx.listener(move |this, event: &KeyDownEvent, window, cx| {
                if key_rows.is_empty() {
                    return;
                }
                let mut at = *this.rules_ui.view.pointed.borrow();
                match event.keystroke.key.as_str() {
                    "down" => at = (at + 1) % key_rows.len(),
                    "up" => at = (at + key_rows.len() - 1) % key_rows.len(),
                    "enter" => {
                        this.rules_command(
                            RC::Choose(
                                key_pick.clone(),
                                key_rows[at.min(key_rows.len() - 1)].0.clone(),
                            ),
                            window,
                            cx,
                        );
                    }
                    _ => return,
                }
                *this.rules_ui.view.pointed.borrow_mut() = at;
                window.prevent_default();
                cx.stop_propagation();
                cx.notify();
            }));
        if pick == Pick::When {
            menu = menu.child(
                div()
                    .flex()
                    .p(design(3.))
                    .mb(design(7.))
                    .rounded(design(12.))
                    .bg(ink.fg(0.07))
                    .children(["step", "talk", "more"].into_iter().map(|tab| {
                        let label = self.rule_t(&format!("tab.{tab}"));
                        let focus = self.rules_ui.view.focus(&format!("rules-group-{tab}"), cx);
                        div()
                            .id(SharedString::from(format!("rules-menu-tab-{tab}")))
                            .track_focus(&focus)
                            .tab_stop(true)
                            .role(Role::Tab)
                            .flex_1()
                            .h(design(28.))
                            .flex()
                            .items_center()
                            .justify_center()
                            .rounded(design(9.))
                            .text_size(design(13.))
                            .font_weight(FontWeight::SEMIBOLD)
                            .cursor_pointer()
                            .bg(ink.fg(if group == tab { 0.14 } else { 0. }))
                            .child(label)
                            .on_click(cx.listener(move |this, _, _, cx| {
                                *this.rules_ui.view.group.borrow_mut() = tab.to_owned();
                                *this.rules_ui.view.pointed.borrow_mut() = 0;
                                cx.notify();
                            }))
                    })),
            );
        }
        let pointed = *self.rules_ui.view.pointed.borrow();
        menu = menu.child(
            div()
                .id("rules-menu-list")
                .max_h(height - header - z(10.))
                .overflow_y_scroll()
                .children(
                    rows.into_iter()
                        .enumerate()
                        .map(|(index, (value, label, icon))| {
                            let selected = value == current;
                            let choice = pick.clone();
                            let keyboard = choice.clone();
                            let keyboard_value = value.clone();
                            let focus = self
                                .rules_ui
                                .view
                                .focus(&format!("rules-row-{key}-{value}"), cx);
                            div()
                                .id(SharedString::from(format!("rules-choice-{index}")))
                                .track_focus(&focus)
                                .tab_stop(true)
                                .role(Role::Button)
                                .aria_label(label.clone())
                                .cursor_pointer()
                                .flex()
                                .items_center()
                                .gap(design(10.))
                                .min_h(design(36.))
                                .pl(design(12.))
                                .pr(design(10.))
                                .py(design(8.))
                                .rounded(design(14.))
                                .text_size(design(14.))
                                .font_weight(FontWeight(550.))
                                .line_height(relative(1.25))
                                .bg(ink.fg(if pointed == index { 0.09 } else { 0. }))
                                .hover(move |s| s.bg(ink.fg(0.09)))
                                .when(!icon.is_empty(), |s| s.child(icon_box(&icon, "when", 22.)))
                                .when(step_menu && value == "custom", |s| {
                                    s.mt(design(8.)).border_t_1().border_color(ink.fg(0.12))
                                })
                                .child(div().min_w_0().child(capital(label)))
                                .when(selected, |s| {
                                    s.child(
                                        glyph("menu-check", 12.).text_color(ink.fg(ink.primary)),
                                    )
                                })
                                .on_click(cx.listener(move |this, _, window, cx| {
                                    this.rules_command(
                                        RC::Choose(choice.clone(), value.clone()),
                                        window,
                                        cx,
                                    )
                                }))
                                .on_key_down(cx.listener(
                                    move |this, event: &KeyDownEvent, window, cx| {
                                        if matches!(event.keystroke.key.as_str(), "enter" | "space")
                                        {
                                            this.rules_command(
                                                RC::Choose(
                                                    keyboard.clone(),
                                                    keyboard_value.clone(),
                                                ),
                                                window,
                                                cx,
                                            );
                                            window.prevent_default();
                                            cx.stop_propagation();
                                        }
                                    },
                                ))
                        }),
                ),
        );
        let close = pick;
        Some(
            div()
                .absolute()
                .inset_0()
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(move |this, _, window, cx| {
                        this.rules_command(RC::Menu(close.clone()), window, cx);
                        cx.stop_propagation();
                    }),
                )
                .child(menu)
                .into_any_element(),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::{capital, short_model};
    #[core::prelude::v1::test]
    fn drag_threshold_and_frozen_centers_match_unchanged_source_pointer_method() {
        use std::io::Write;
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        let moves = [
            vec![(0., 4.)],
            vec![(0., 5.)],
            vec![(0., -4.)],
            vec![(0., -5.)],
            vec![(0., -84.)],
            vec![(300., 0.)],
            vec![(0., 85.), (0., 0.)],
        ];
        let cases:Vec<_>=moves.iter().map(|moves|serde_json::json!({"from":1,"heights":[52,86,52],"moves":moves.iter().map(|(dx,dy)|serde_json::json!({"dx":dx,"dy":dy})).collect::<Vec<_>>()})).collect();
        let mut child = std::process::Command::new("node")
            .arg(root.join("rust/app/tests/support/rules-gesture.cjs"))
            .arg(&root)
            .stdin(std::process::Stdio::piped())
            .stdout(std::process::Stdio::piped())
            .stderr(std::process::Stdio::piped())
            .spawn()
            .unwrap();
        child
            .stdin
            .take()
            .unwrap()
            .write_all(serde_json::to_string(&cases).unwrap().as_bytes())
            .unwrap();
        let output = child.wait_with_output().unwrap();
        assert!(
            output.status.success(),
            "{}",
            String::from_utf8_lossy(&output.stderr)
        );
        let source: Vec<serde_json::Value> = serde_json::from_slice(&output.stdout).unwrap();
        let mut y = 0.;
        let boxes: Vec<_> = [52., 86., 52.]
            .into_iter()
            .enumerate()
            .map(|(index, height)| {
                let bounds = gpui::Bounds::new(
                    gpui::point(gpui::px(0.), gpui::px(y)),
                    gpui::size(gpui::px(544.), gpui::px(height)),
                );
                y += height + 14.;
                (index, bounds)
            })
            .collect();
        for (moves, source) in moves.iter().zip(source) {
            let mut lifted = false;
            let mut flags = Vec::new();
            let mut to = 1;
            for (_, dy) in moves {
                lifted |= super::rules_drag_ready(gpui::px(*dy), gpui::px(5.));
                flags.push(lifted);
                if lifted {
                    to = super::rules_drag_destination(1, &boxes, gpui::px(*dy));
                }
            }
            let mut order = vec![0, 1, 2];
            if lifted {
                let moved = order.remove(1);
                order.insert(to, moved);
            }
            assert_eq!(
                serde_json::json!({"order":order,"lifted":flags,"listeners":0}),
                source
            );
        }
    }
    #[core::prelude::v1::test]
    fn basalt_rules_palette_is_not_the_look_swatch_dark_alias() {
        assert_eq!(super::rules_theme("basalt", true), "basalt");
        assert_eq!(
            scoria::theme_preview::colors(super::rules_theme("basalt", false))
                .unwrap()
                .accent,
            0xff7a3d
        );
        assert_eq!(super::rules_theme("system", false), "light");
        assert_eq!(super::rules_theme("system", true), "dark");
    }
    #[core::prelude::v1::test]
    fn model_pill_uses_source_utf16_limit_without_splitting_surrogates() {
        assert_eq!(short_model("12345678901234567890"), "12345678901234567890");
        assert_eq!(short_model("123456789012345678901"), "1234567890123456789…");
        assert_eq!(short_model("123456789012345678😀x"), "123456789012345678…");
    }
    #[core::prelude::v1::test]
    fn menu_capitalization_keeps_the_rest() {
        assert_eq!(capital("ßeta choice".into()), "SSeta choice");
        assert_eq!(capital(String::new()), "");
    }
    #[core::prelude::v1::test]
    fn drag_sibling_shifts_match_source_translate_and_gap() {
        use gpui::{Bounds, point, px, size};
        let boxes = [52., 86., 52.]
            .into_iter()
            .enumerate()
            .scan(0., |top, (index, height)| {
                let bounds = Bounds::new(point(px(0.), px(*top)), size(px(544.), px(height)));
                *top += height + 14.;
                Some((index, bounds))
            })
            .collect::<Vec<_>>();
        let shift = boxes[0].1.size.height + px(14.);
        assert_eq!(super::rules_drag_shift(shift, 0, 1, 0), px(0.));
        assert_eq!(super::rules_drag_shift(shift, 0, 1, 1), px(-66.));
        assert_eq!(super::rules_drag_shift(shift, 0, 1, 2), px(0.));
        assert_eq!(super::rules_drag_shift(shift, 2, 0, 0), px(66.));
        assert_eq!(super::rules_drag_shift(shift, 2, 0, 1), px(66.));
        assert_eq!(super::rules_drag_shift(shift, 2, 0, 2), px(0.));
        let shift = boxes[1].1.size.height + px(14.);
        assert_eq!(super::rules_drag_shift(shift, 1, 2, 2), px(-100.));
        assert_eq!(super::rules_drag_shift(shift, 1, 2, 0), px(0.));
        assert_eq!(super::rules_drag_shift(shift, 1, 2, 1), px(0.));
    }
    #[core::prelude::v1::test]
    fn drag_placed_top_matches_source_reordered_dom_geometry() {
        use gpui::{Bounds, point, px, size};
        let boxes = [52., 86., 52.]
            .into_iter()
            .enumerate()
            .scan(0., |top, (index, height)| {
                let bounds = Bounds::new(point(px(0.), px(*top)), size(px(544.), px(height)));
                *top += height + 14.;
                Some((index, bounds))
            })
            .collect::<Vec<_>>();
        assert_eq!(
            super::rules_drag_placed_top(&boxes, 1, 1, px(14.)),
            Some(px(66.))
        );
        assert_eq!(
            super::rules_drag_placed_top(&boxes, 1, 0, px(14.)),
            Some(px(0.))
        );
        assert_eq!(
            super::rules_drag_placed_top(&boxes, 1, 2, px(14.)),
            Some(px(132.))
        );
        assert_eq!(
            super::rules_drag_placed_top(&boxes, 0, 2, px(14.)),
            Some(px(166.))
        );
        assert_eq!(
            super::rules_drag_placed_top(&boxes, 2, 0, px(14.)),
            Some(px(0.))
        );
    }
    #[core::prelude::v1::test]
    fn drag_preview_is_bounded_to_the_rules_page_and_keeps_grab_offset() {
        use gpui::{Bounds, point, px, size};
        let page = Bounds::new(point(px(10.), px(20.)), size(px(300.), px(200.)));
        let original = Bounds::new(point(px(100.), px(-50.)), size(px(200.), px(100.)));
        assert_eq!(
            super::rules_drag_preview_origin(original, px(-100.), page),
            point(px(100.), px(20.))
        );
        assert_eq!(
            super::rules_drag_preview_origin(original, px(400.), page),
            point(px(100.), px(120.))
        );
        let wide = Bounds::new(point(px(100.), px(30.)), size(px(500.), px(40.)));
        assert_eq!(
            super::rules_drag_preview_origin(wide, px(5.), page),
            point(px(10.), px(35.))
        );
    }
    #[core::prelude::v1::test]
    fn source_drop_spring_overshoots_before_resting() {
        assert_eq!(super::rules_spring(0.), 0.);
        assert_eq!(super::rules_spring(1.), 1.);
        assert!(super::rules_spring(0.7) > 1.02);
        assert!((super::rules_spring(0.5) - 1.0).abs() < 0.01);
    }
}
