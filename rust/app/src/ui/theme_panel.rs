use super::*;
use scoria::theme_preview::{self, CHOICES};
use std::cell::RefCell;

#[derive(Clone, Copy, PartialEq)]
struct Key {
    width: u32,
    scale: u32,
    bubble: Option<u32>,
    mark: Option<(u32, u32, u32)>,
}
type Preview = Option<(Key, Arc<RenderImage>)>;
pub(super) struct ThemeUi {
    focus: [FocusHandle; 4],
    images: RefCell<[Preview; 4]>,
}
impl ThemeUi {
    pub(super) fn new(cx: &mut Context<Scoria>) -> Self {
        Self {
            focus: std::array::from_fn(|_| cx.focus_handle()),
            images: RefCell::new(std::array::from_fn(|_| None)),
        }
    }
    fn image(&self, index: usize, key: Key, cx: &Context<Scoria>) -> Option<Arc<RenderImage>> {
        if let Some((saved, image)) = &self.images.borrow()[index]
            && *saved == key
        {
            return Some(image.clone());
        }
        let svg = theme_preview::svg(
            CHOICES[index],
            f32::from_bits(key.width),
            f32::from_bits(key.scale),
            key.bubble,
            key.mark,
        )?;
        let image = cx
            .svg_renderer()
            .render_single_frame(svg.as_bytes(), 1.)
            .ok()?;
        self.images.borrow_mut()[index] = Some((key, image.clone()));
        Some(image)
    }
}

impl Scoria {
    pub(super) fn theme_settings(&self, window: &Window, cx: &Context<Self>) -> AnyElement {
        let p = self.palette();
        // Settings cap780, nav180, right margin8, horizontal padding48, three gaps14.
        let width = ((780_f32
            .min((f32::from(window.viewport_size().width) / size_ui::zoom(window)) * 0.96)
            - 236.
            - 42.)
            / 4.)
            .max(20.);
        let scale = window.scale_factor();
        let bubble = self.preview_bubble();
        let theme = if self.prefs.theme == "system" {
            if self.system_dark { "dark" } else { "light" }
        } else {
            &self.prefs.theme
        };
        let shadow = theme_preview::colors(theme).map_or(1., |color| color.shadow);
        div()
            .id("theme-choices")
            .role(Role::RadioGroup)
            .aria_label(self.t("settings.theme"))
            .grid()
            .grid_cols(4)
            .gap(design(14.))
            .mt(design(22.))
            .mb(design(22.))
            .children(CHOICES.into_iter().enumerate().map(|(index, choice)| {
                let checked = self.prefs.theme == choice;
                let focus = self.theme_ui.focus[index].clone();
                let key = Key {
                    width: width.to_bits(),
                    scale: scale.to_bits(),
                    bubble,
                    mark: checked.then_some((p.surface, p.accent, p.on_accent)),
                };
                let focused = focus.is_focused(window);
                let ring = if checked {
                    vec![
                        BoxShadow::new(px(0.), px(0.), rgb(p.surface).into())
                            .spread_radius(size_ui::pixels(2., window)),
                        BoxShadow::new(px(0.), px(0.), rgb(p.accent).into())
                            .spread_radius(size_ui::pixels(4., window)),
                        BoxShadow::new(
                            px(0.),
                            size_ui::pixels(10., window),
                            rgba(((0.28 * shadow * 255.) as u32) & 255).into(),
                        )
                        .blur_radius(size_ui::pixels(24., window)),
                    ]
                } else if focused {
                    vec![
                        BoxShadow::new(px(0.), px(0.), rgb(p.surface).into())
                            .spread_radius(size_ui::pixels(2., window)),
                        BoxShadow::new(px(0.), px(0.), rgba((p.text << 8) | 89).into())
                            .spread_radius(size_ui::pixels(4., window)),
                    ]
                } else {
                    vec![
                        BoxShadow::new(px(0.), px(0.), rgba((p.text << 8) | 25).into())
                            .spread_radius(size_ui::pixels(1., window)),
                        BoxShadow::new(
                            px(0.),
                            size_ui::pixels(6., window),
                            rgba(((0.2 * shadow * 255.) as u32) & 255).into(),
                        )
                        .blur_radius(size_ui::pixels(16., window)),
                    ]
                };
                let mut frame = div()
                    .relative()
                    .w_full()
                    .aspect_ratio(16. / 10.5)
                    .rounded(design(12.))
                    .shadow(ring.into_iter().rev().collect::<Vec<_>>())
                    .group_hover("theme-choice", |style| style.top(design(-2.)));
                if let Some(image) = self.theme_ui.image(index, key, cx) {
                    frame = frame.child(
                        div()
                            .size_full()
                            .rounded(design(12.))
                            .overflow_hidden()
                            .child(
                                img(image)
                                    .size_full()
                                    .rounded(design(12.))
                                    .object_fit(ObjectFit::Fill),
                            ),
                    );
                } else {
                    frame = frame.bg(rgb(p.surface));
                }
                div()
                    .id(SharedString::from(format!("theme-{choice}")))
                    .group("theme-choice")
                    .track_focus(&focus)
                    .tab_stop(checked)
                    .role(Role::RadioButton)
                    .aria_label(self.t(&format!("settings.theme.{choice}")))
                    .aria_toggled(if checked {
                        Toggled::True
                    } else {
                        Toggled::False
                    })
                    .min_w_0()
                    .flex()
                    .flex_col()
                    .items_center()
                    .gap(design(11.))
                    .cursor_pointer()
                    .text_size(design(13.5))
                    .font_weight(FontWeight::MEDIUM)
                    .text_color(rgb(if checked { p.text } else { p.muted }))
                    .hover(|style| style.text_color(rgb(p.text)))
                    .on_click(cx.listener(move |this, _, window, cx| {
                        window.focus(&focus, cx);
                        if this.prefs.theme != choice {
                            this.command(Command::Theme(choice.into()), window, cx);
                        }
                    }))
                    .on_key_down(cx.listener(move |this, event: &KeyDownEvent, window, cx| {
                        let key = match event.keystroke.key.as_str() {
                            "right" => "ArrowRight",
                            "left" => "ArrowLeft",
                            "up" => "ArrowUp",
                            "down" => "ArrowDown",
                            _ => return,
                        };
                        if let Some(next) = theme_preview::arrow(&this.prefs.theme, key) {
                            let at = CHOICES
                                .iter()
                                .position(|choice| *choice == next)
                                .expect("source theme choice");
                            window.focus(&this.theme_ui.focus[at], cx);
                            this.command(Command::Theme(next.into()), window, cx);
                            cx.stop_propagation();
                        }
                    }))
                    .child(frame)
                    .child(self.t(&format!("settings.theme.{choice}")))
            }))
            .into_any_element()
    }
}
