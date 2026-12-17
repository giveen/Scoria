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
                                s.child(self.button(
                                    "fast-speed",
                                    if self.pane_speed == "fast" {
                                        "⚡ Fast enabled"
                                    } else {
                                        "⚡ Enable fast"
                                    },
                                    Command::Speed,
                                    cx,
                                ))
                            })
                            .child(
                                div()
                                    .w_full()
                                    .h(design(52.))
                                    .rounded_full()
                                    .bg(rgb(p.accent))
                                    .text_color(rgb(p.on_accent))
                                    .flex()
                                    .items_center()
                                    .justify_between()
                                    .px(design(8.))
                                    .children(levels.iter().enumerate().map(|(index, effort)| {
                                        div()
                                            .flex_1()
                                            .min_w_0()
                                            .rounded_full()
                                            .when(*effort == self.pane_effort, |s| {
                                                s.border(design(2.)).border_color(rgb(p.on_accent))
                                            })
                                            .child(self.button_colored(
                                                format!("effort-level-{index}"),
                                                self.t(&format!("effort.{effort}")),
                                                Command::SelectEffort(effort.clone()),
                                                p.on_accent,
                                                cx,
                                            ))
                                            .into_any_element()
                                    })),
                            ),
                    ),
            )
            .into_any_element()
    }
}
