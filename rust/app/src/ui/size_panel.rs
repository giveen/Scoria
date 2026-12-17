use super::*;
use scoria::app_size::{self, Choice};
fn focus_ring(p: Palette, ground: u32, zoom: f32) -> Vec<BoxShadow> {
    vec![
        BoxShadow::new(px(0.), px(0.), rgb(p.accent).into()).spread_radius(px(4. * zoom)),
        BoxShadow::new(px(0.), px(0.), rgb(ground).into()).spread_radius(px(2. * zoom)),
    ]
}

pub(super) struct Controls {
    auto: FocusHandle,
    smaller: FocusHandle,
    larger: FocusHandle,
}
impl Controls {
    pub(super) fn new(cx: &mut Context<Scoria>) -> Self {
        Self {
            auto: cx.focus_handle(),
            smaller: cx.focus_handle(),
            larger: cx.focus_handle(),
        }
    }
}
impl Scoria {
    pub(super) fn pick_size(&mut self, choice: Choice, cx: &mut Context<Self>) {
        if let Err(error) = size_ui::pick(choice, cx) {
            self.status = format!("App size could not be saved: {error}");
        }
        cx.notify();
    }
    pub(super) fn step_size(&mut self, direction: f64, window: &Window, cx: &mut Context<Self>) {
        if let Some(next) = app_size::step(f64::from(size_ui::resolved(window, cx)), direction) {
            self.pick_size(next, cx);
        }
    }
    fn size_step_button(&self, direction: f64, zoom: f64, cx: &Context<Self>) -> AnyElement {
        let p = self.palette();
        let (id, icon, title, focus) = if direction < 0. {
            (
                "size-smaller",
                "size-smaller.svg",
                "settings.size.smaller",
                &self.size_controls.smaller,
            )
        } else {
            (
                "size-larger",
                "size-larger.svg",
                "settings.size.larger",
                &self.size_controls.larger,
            )
        };
        let enabled = app_size::step(zoom, direction).is_some();
        let ground = self.chat_palette().surface;
        div()
            .id(id)
            .track_focus(focus)
            .tab_stop(enabled)
            .role(Role::Button)
            .aria_label(self.t(title))
            .size(design(34.))
            .rounded_full()
            .flex()
            .items_center()
            .justify_center()
            .bg(rgba((p.text << 8) | 18))
            .focus_visible(|s| s.shadow(focus_ring(p, ground, zoom as f32)))
            .opacity(if enabled { 1. } else { 0.35 })
            .when(enabled, |s| {
                s.cursor_pointer()
                    .hover(|s| s.bg(rgba((p.text << 8) | 28)))
                    .on_key_down(cx.listener(move |this, event: &KeyDownEvent, window, cx| {
                        if ["enter", "space"].contains(&event.keystroke.key.as_str()) {
                            window.prevent_default();
                            cx.stop_propagation();
                            this.step_size(direction, window, cx);
                        }
                    }))
                    .on_click(cx.listener(move |this, _, window, cx| {
                        window.focus(
                            if direction < 0. {
                                &this.size_controls.smaller
                            } else {
                                &this.size_controls.larger
                            },
                            cx,
                        );
                        this.step_size(direction, window, cx);
                    }))
            })
            .child(svg().path(icon).size(design(16.)).text_color(rgb(p.text)))
            .into_any_element()
    }
    pub(super) fn size_settings(&self, window: &Window, cx: &Context<Self>) -> AnyElement {
        let p = self.palette();
        let current = size_ui::choice(cx);
        let zoom = f64::from(size_ui::resolved(window, cx));
        let percent = format!("{}%", (zoom * 100.).round() as u32);
        let key = if cfg!(target_os = "macos") {
            "⌘"
        } else {
            "Ctrl"
        };
        let hint = self
            .t("settings.size.hint")
            .replace("{plus}", &format!("{key} +"))
            .replace("{minus}", &format!("{key} −"))
            .replace("{zero}", &format!("{key} 0"));
        let auto = div()
            .id("size-auto")
            .track_focus(&self.size_controls.auto)
            .tab_stop(true)
            .role(Role::Button)
            .aria_label(self.t("settings.size.auto"))
            .aria_toggled(if current == Choice::Auto {
                Toggled::True
            } else {
                Toggled::False
            })
            .px(design(16.))
            .mr(design(10.))
            .h(design(34.))
            .rounded_full()
            .flex()
            .items_center()
            .text_size(design(13.5))
            .font_weight(FontWeight::SEMIBOLD)
            .bg(if current == Choice::Auto {
                rgb(p.accent)
            } else {
                rgba((p.text << 8) | 18)
            })
            .text_color(rgb(if current == Choice::Auto {
                p.on_accent
            } else {
                p.text
            }))
            .cursor_pointer()
            .focus_visible(|s| s.shadow(focus_ring(p, self.chat_palette().surface, zoom as f32)))
            .when(current != Choice::Auto, |s| {
                s.hover(|s| s.bg(rgba((p.text << 8) | 28)))
            })
            .on_key_down(cx.listener(|this, event: &KeyDownEvent, window, cx| {
                if ["enter", "space"].contains(&event.keystroke.key.as_str()) {
                    window.prevent_default();
                    cx.stop_propagation();
                    if size_ui::choice(cx) != Choice::Auto {
                        this.pick_size(Choice::Auto, cx);
                    }
                }
            }))
            .on_click(cx.listener(|this, _, window, cx| {
                window.focus(&this.size_controls.auto, cx);
                if size_ui::choice(cx) != Choice::Auto {
                    this.pick_size(Choice::Auto, cx);
                }
            }))
            .child(self.t("settings.size.auto"));
        self.block(vec![
            div()
                .flex()
                .flex_wrap()
                .items_center()
                .justify_between()
                .gap(design(18.))
                .child(
                    div()
                        .flex_1()
                        .min_w(design(180.))
                        .child(self.label(self.t("settings.size")))
                        .child(self.hint(hint)),
                )
                .child(
                    div()
                        .id("size-controls")
                        .role(Role::Group)
                        .aria_label(self.t("settings.size"))
                        .flex()
                        .items_center()
                        .gap(design(4.))
                        .child(auto)
                        .child(self.size_step_button(-1., zoom, cx))
                        .child(
                            div()
                                .id("size-value")
                                .role(Role::Status)
                                .aria_label(percent.clone())
                                .min_w(design(58.))
                                .h(design(34.))
                                .flex()
                                .items_center()
                                .justify_center()
                                .text_size(design(14.))
                                .font_weight(FontWeight::SEMIBOLD)
                                .child(percent),
                        )
                        .child(self.size_step_button(1., zoom, cx)),
                )
                .into_any_element(),
        ])
    }
}
