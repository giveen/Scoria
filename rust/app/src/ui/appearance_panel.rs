use super::*;
use scoria::look;

pub(super) struct LookUi {
    focus: [Vec<FocusHandle>; 2],
}
impl LookUi {
    pub(super) fn new(cx: &mut Context<Scoria>) -> Self {
        Self {
            focus: std::array::from_fn(|part| {
                (0..look::options(if part == 0 { "bubble" } else { "ground" }, "dark").len())
                    .map(|_| cx.focus_handle())
                    .collect()
            }),
        }
    }
    fn focus(&self, part: &str, id: &str, theme: &str) -> FocusHandle {
        let index = look::options(part, theme)
            .iter()
            .position(|item| item.id == id)
            .unwrap_or(0);
        self.focus[usize::from(part != "bubble")][index].clone()
    }
}
fn lift(color: u32, by: u32) -> u32 {
    let r = ((color >> 16) & 255).saturating_add(by).min(255);
    let g = ((color >> 8) & 255).saturating_add(by).min(255);
    let b = (color & 255).saturating_add(by).min(255);
    (r << 16) | (g << 8) | b
}
impl Scoria {
    pub(super) fn preview_bubble(&self) -> Option<u32> {
        look::options("bubble", self.look_theme())
            .iter()
            .find(|item| item.id == self.look_pick("bubble"))
            .and_then(|item| item.bg)
            .map(look::rgb)
    }
    fn look_theme(&self) -> &str {
        look::theme(&self.prefs.theme, self.system_dark)
    }
    fn look_saved(&self) -> &Value {
        self.prefs.extra.get("look").unwrap_or(&Value::Null)
    }
    fn look_pick(&self, part: &str) -> &str {
        look::pick(self.look_saved(), self.look_theme(), part)
    }
    fn look_options(&self, part: &str) -> Vec<(&'static str, u32, u32)> {
        let p = self.palette();
        look::options(part, self.look_theme())
            .iter()
            .map(|item| {
                (
                    item.id.as_str(),
                    item.bg.map(look::rgb).unwrap_or(if part == "bubble" {
                        p.accent
                    } else {
                        p.surface
                    }),
                    item.fg.map(look::rgb).unwrap_or(if part == "bubble" {
                        p.on_accent
                    } else {
                        p.text
                    }),
                )
            })
            .collect()
    }
    pub(super) fn set_look(&mut self, part: &str, id: &str) {
        if !matches!(part, "bubble" | "ground")
            || !self
                .look_options(part)
                .iter()
                .any(|(name, _, _)| *name == id)
        {
            return;
        }
        let theme = self.look_theme().to_owned();
        let look = self
            .prefs
            .extra
            .entry("look".into())
            .or_insert_with(|| json!({}));
        if !look.is_object() {
            *look = json!({});
        }
        if !look[&theme].is_object() {
            look[&theme] = json!({});
        }
        look[&theme][part] = id.into();
        self.save_preferences();
    }
    pub(super) fn chat_palette(&self) -> Palette {
        let mut p = self.palette();
        let choice = self.look_pick("ground");
        if choice != "stock"
            && let Some((_, bg, _)) = self
                .look_options("ground")
                .into_iter()
                .find(|(id, _, _)| *id == choice)
        {
            p.surface = bg;
            if self.look_theme() == "dark" {
                p.raised = lift(bg, 5);
                p.border = lift(bg, 9);
            }
        }
        p
    }
    pub(super) fn bubble_palette(&self) -> Palette {
        let mut p = self.chat_palette();
        let choice = self.look_pick("bubble");
        if let Some((_, bg, fg)) = self
            .look_options("bubble")
            .into_iter()
            .find(|(id, _, _)| *id == choice)
        {
            p.accent = bg;
            p.on_accent = fg;
        }
        p
    }
    pub(super) fn look_settings(&self, cx: &Context<Self>) -> Vec<AnyElement> {
        let p = self.palette();
        ["bubble", "ground"]
            .into_iter()
            .map(|part| {
                let selected = self.look_pick(part);
                let theme = self.look_theme();
                let (ordered, forward) = look::order(self.look_saved(), theme, part);
                let mut swatches = vec![];
                for (index, item) in ordered.into_iter().enumerate() {
                    if forward > 0 && index == forward + 1 {
                        swatches.push(
                            div()
                                .w(design(1.))
                                .h(design(16.))
                                .mx(design(3.))
                                .flex_shrink_0()
                                .bg(rgba((p.text << 8) | 41))
                                .into_any_element(),
                        );
                    }
                    let checked = selected == item.id;
                    let focus = self.look_ui.focus(part, &item.id, theme);
                    let (bg, fg) = if let Some(bg) = item.bg {
                        (look::rgb(bg), item.fg.map(look::rgb).unwrap_or(p.text))
                    } else if part == "bubble" {
                        if theme == "light" {
                            (0x191919, 0xffffff)
                        } else {
                            (0xffffff, 0x191919)
                        }
                    } else {
                        (if theme == "light" { 0xffffff } else { 0x191919 }, p.text)
                    };
                    let shadow = if checked {
                        vec![
                            BoxShadow::new(px(0.), px(0.), rgb(p.accent).into())
                                .spread_radius(px(4. * self.size_state.zoom)),
                            BoxShadow::new(px(0.), px(0.), rgb(self.chat_palette().surface).into())
                                .spread_radius(px(2. * self.size_state.zoom)),
                        ]
                    } else {
                        vec![]
                    };
                    let choice = item.id.clone();
                    let name = part.to_owned();
                    swatches.push(
                        div()
                            .id(SharedString::from(format!("look-{part}-{}", item.id)))
                            .track_focus(&focus)
                            .tab_stop(checked)
                            .role(Role::RadioButton)
                            .aria_label(self.t(&format!("look.{}", item.id)))
                            .aria_toggled(if checked {
                                Toggled::True
                            } else {
                                Toggled::False
                            })
                            .w(design(if part == "bubble" { 42. } else { 28. }))
                            .h(design(28.))
                            .flex_shrink_0()
                            .rounded_full()
                            .flex()
                            .items_center()
                            .justify_center()
                            .bg(rgb(bg))
                            .text_color(rgb(fg))
                            .text_size(design(11.5))
                            .font_weight(FontWeight::SEMIBOLD)
                            .border(design(1.))
                            .border_color(rgba((p.text << 8) | 31))
                            .shadow(shadow)
                            .cursor_pointer()
                            .on_click(cx.listener(move |this, _, window, cx| {
                                window.focus(&focus, cx);
                                if this.look_pick(&name) != choice {
                                    this.command(
                                        Command::Look(name.clone(), choice.clone()),
                                        window,
                                        cx,
                                    );
                                }
                            }))
                            .on_key_down(cx.listener(
                                move |this, event: &KeyDownEvent, window, cx| {
                                    let key = match event.keystroke.key.as_str() {
                                        "right" => "ArrowRight",
                                        "left" => "ArrowLeft",
                                        "up" => "ArrowUp",
                                        "down" => "ArrowDown",
                                        _ => return,
                                    };
                                    if let Some(next) =
                                        look::arrow(this.look_saved(), this.look_theme(), part, key)
                                    {
                                        window.focus(
                                            &this.look_ui.focus(part, next, this.look_theme()),
                                            cx,
                                        );
                                        this.command(
                                            Command::Look(part.into(), next.into()),
                                            window,
                                            cx,
                                        );
                                        cx.stop_propagation();
                                    }
                                },
                            ))
                            .child(if part == "bubble" { "Aa" } else { "" })
                            .into_any_element(),
                    );
                }
                let on_theme = if self.prefs.theme == "basalt" {
                    "basalt"
                } else {
                    theme
                };
                self.block(vec![
                    div()
                        .flex()
                        .justify_between()
                        .items_baseline()
                        .gap(design(16.))
                        .child(self.label(self.t(&format!("settings.look.{part}"))))
                        .child(
                            div()
                                .flex()
                                .gap(design(6.))
                                .text_size(design(13.))
                                .child(self.hint(self.t(&format!("settings.look.{on_theme}"))))
                                .child(self.hint("·"))
                                .child(
                                    div()
                                        .text_color(rgb(p.text))
                                        .font_weight(FontWeight::MEDIUM)
                                        .child(self.t(&format!("look.{selected}"))),
                                ),
                        )
                        .into_any_element(),
                    div()
                        .id(SharedString::from(format!("look-{part}-choices")))
                        .role(Role::RadioGroup)
                        .aria_label(self.t(&format!("settings.look.{part}")))
                        .flex()
                        .flex_wrap()
                        .items_center()
                        .gap_x(design(10.))
                        .gap_y(design(12.))
                        .mt(design(8.))
                        .py(design(4.))
                        .children(swatches)
                        .into_any_element(),
                ])
            })
            .collect()
    }
}
