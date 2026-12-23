use super::*;

impl Scoria {
    pub(super) fn normalize_model_options(&mut self) {
        if let Some(model) = self.resolved_model() {
            if let Some(levels) = model["efforts"]
                .as_array()
                .filter(|levels| !levels.is_empty())
                && !levels.iter().any(|level| level == &self.pane_effort)
            {
                self.pane_effort = model["defaultEffort"]
                    .as_str()
                    .filter(|default| levels.iter().any(|level| level == default))
                    .or_else(|| {
                        levels
                            .iter()
                            .filter_map(Value::as_str)
                            .find(|level| *level == "high")
                    })
                    .or_else(|| levels.iter().find_map(Value::as_str))
                    .unwrap_or("none")
                    .into();
            }
            if model["fast"] != true {
                self.pane_speed = "standard".into();
            }
        }
    }
    pub(super) fn effort_levels(&self) -> Vec<String> {
        let resolved = self.resolved_model();
        if let Some(levels) = resolved
            .as_ref()
            .and_then(|model| model["efforts"].as_array())
        {
            let levels: Vec<_> = levels
                .iter()
                .filter_map(Value::as_str)
                .map(str::to_owned)
                .collect();
            if !levels.is_empty() {
                return levels;
            }
        }
        if self.pane_provider == "openai" {
            vec!["low".into(), "medium".into(), "high".into()]
        } else {
            vec!["none".into(), "low".into(), "high".into(), "max".into()]
        }
    }
    pub(super) fn effort_view(&self, cx: &Context<Self>) -> AnyElement {
        let p = self.palette();
        let levels = self.effort_levels();
        let name = self.t(&format!("effort.{}", self.pane_effort));
        let hint = self.t(&format!("effort.{}.hint", self.pane_effort));
        let fast = self
            .models
            .iter()
            .find(|model| model["id"] == self.pane_model)
            .is_some_and(|model| model["fast"] == true);
        div()
            .absolute()
            .inset_0()
            .pl(design(if self.sidebar_shown() {
                self.sidebar_width()
            } else {
                0.
            }))
            .pr(design(8.))
            .pb(design(78.))
            .flex()
            .items_end()
            .justify_center()
            .bg(rgba(0x00000012))
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, _, _, cx| {
                    this.overlay = None;
                    cx.notify();
                }),
            )
            .child(
                div()
                    .w_full()
                    .max_w(design(if self.prefs.width == "narrow" {
                        680.
                    } else {
                        1320.
                    }))
                    .flex()
                    .justify_end()
                    .pr(design(32.))
                    .child(
                        div()
                            .w(design(300.))
                            .flex()
                            .flex_col()
                            .items_end()
                            .gap(design(10.))
                            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                            .child(
                                div()
                                    .text_size(design(44.))
                                    .font_weight(FontWeight::BOLD)
                                    .text_color(rgb(p.accent))
                                    .child(name),
                            )
                            .child(self.hint(hint))
                            .when(fast, |s| {
                                let fast_on = self.pane_speed == "fast";
                                let fast_label = self.t(if fast_on {
                                    "effort.fast.disable"
                                } else {
                                    "effort.fast.enable"
                                });
                                let fast_cost = self.t(if self.pane_provider == "chatgpt" {
                                    "effort.fast.chatgpt"
                                } else {
                                    "effort.fast.cost"
                                });
                                s.child(
                                    div()
                                        .flex()
                                        .flex_col()
                                        .items_end()
                                        .gap(design(2.))
                                        .child(
                                            div()
                                                .id("fast-speed")
                                                .focusable()
                                                .tab_stop(true)
                                                .role(Role::Button)
                                                .aria_label(fast_label.clone())
                                                .flex()
                                                .items_center()
                                                .gap(design(6.))
                                                .px(design(12.))
                                                .h(design(30.))
                                                .rounded(design(15.))
                                                .cursor_pointer()
                                                .text_size(design(13.5))
                                                .text_color(rgb(if fast_on {
                                                    p.accent
                                                } else {
                                                    p.muted
                                                }))
                                                .hover(move |s| {
                                                    s.bg(rgb(p.raised)).text_color(rgb(p.text))
                                                })
                                                .on_click(cx.listener(|this, _, window, cx| {
                                                    this.command(Command::Speed, window, cx)
                                                }))
                                                .child(
                                                    svg()
                                                        .path("sidebar-bolt.svg")
                                                        .size(design(13.))
                                                        .text_color(rgb(if fast_on {
                                                            p.accent
                                                        } else {
                                                            p.muted
                                                        })),
                                                )
                                                .child(fast_label),
                                        )
                                        .child(self.hint(fast_cost)),
                                )
                            })
                            .child(
                                div()
                                    .relative()
                                    .w_full()
                                    .h(design(44.))
                                    .rounded_full()
                                    .bg(rgb(p.accent))
                                    .flex()
                                    .items_center()
                                    .px(design(16.))
                                    .child(
                                        div()
                                            .w_full()
                                            .h(design(5.))
                                            .rounded_full()
                                            .bg(rgb(0x141416))
                                            .flex()
                                            .items_center()
                                            .justify_between()
                                            .children(levels.iter().enumerate().map(
                                                |(index, effort)| {
                                                    let active = *effort == self.pane_effort;
                                                    let ef = effort.clone();
                                                    div()
                                                        .id(SharedString::from(format!(
                                                            "effort-level-{index}"
                                                        )))
                                                        .role(Role::Button)
                                                        .cursor_pointer()
                                                        .flex()
                                                        .items_center()
                                                        .justify_center()
                                                        .when(active, |s| {
                                                            s.w(design(34.))
                                                                .h(design(22.))
                                                                .rounded_full()
                                                                .border(design(2.))
                                                                .border_color(rgb(0x141416))
                                                                .bg(rgb(p.accent))
                                                        })
                                                        .when(!active, |s| {
                                                            s.size(design(14.))
                                                                .rounded_full()
                                                                .child(
                                                                    div()
                                                                        .size(design(5.))
                                                                        .rounded_full()
                                                                        .bg(rgb(p.accent)),
                                                                )
                                                        })
                                                        .on_click(cx.listener(
                                                            move |this, _, window, cx| {
                                                                this.command(
                                                                    Command::SelectEffort(
                                                                        ef.clone(),
                                                                    ),
                                                                    window,
                                                                    cx,
                                                                )
                                                            },
                                                        ))
                                                        .into_any_element()
                                                },
                                            )),
                                    ),
                            ),
                    ),
            )
            .into_any_element()
    }
}
