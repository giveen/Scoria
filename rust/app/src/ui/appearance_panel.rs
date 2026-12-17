use super::*;
// Exact palette values from src/core/look.js; Basalt shares the dark picks there.
const BUBBLES: [(&str, u32, u32); 18] = [
    ("ink", 0x211e1c, 0xf7eee9),
    ("graphite", 0x45484b, 0xeaf1f8),
    ("slate", 0x34454c, 0xe8f2f6),
    ("navy", 0x2c3a5a, 0xecf0f9),
    ("patina", 0x3a5454, 0xe7f3f3),
    ("pine", 0x2f4a3c, 0xeaf3ed),
    ("moss", 0x4a5236, 0xeff1e9),
    ("bordeaux", 0x662e33, 0xf8eded),
    ("aubergine", 0x4d3548, 0xf5edf3),
    ("tobacco", 0x5e4432, 0xf7eee9),
    ("terracotta", 0x744234, 0xf8eeeb),
    ("bone", 0xe3dccf, 0x241e14),
    ("sand", 0xd2c4ac, 0x241e14),
    ("plaster", 0xdfc2af, 0x271d16),
    ("roseash", 0xd9c4c5, 0x281b1c),
    ("celadon", 0xc5d2c6, 0x19221a),
    ("mist", 0xbccad2, 0x162127),
    ("wisteria", 0xcbc1d4, 0x221d27),
];
const DARK: [(&str, u32); 9] = [
    ("ink", 0x1a1816),
    ("graphite", 0x1f1f21),
    ("slate", 0x1a1f23),
    ("navy", 0x161a24),
    ("iron", 0x171d1b),
    ("pine", 0x161c17),
    ("aubergine", 0x1e181d),
    ("bordeaux", 0x1f1719),
    ("espresso", 0x1e1915),
];
const LIGHT: [(&str, u32); 8] = [
    ("porcelain", 0xf5f5f2),
    ("paper", 0xfaf7f1),
    ("linen", 0xf3eee3),
    ("stone", 0xeeece7),
    ("plaster", 0xf6ede7),
    ("celadon", 0xedf1ec),
    ("mist", 0xecf0f1),
    ("wisteria", 0xf1eff4),
];
fn lift(color: u32, by: u32) -> u32 {
    let r = ((color >> 16) & 255).saturating_add(by).min(255);
    let g = ((color >> 8) & 255).saturating_add(by).min(255);
    let b = (color & 255).saturating_add(by).min(255);
    (r << 16) | (g << 8) | b
}
impl Scoria {
    pub(super) fn preview_bubble(&self) -> Option<u32> {
        BUBBLES
            .iter()
            .find(|(id, _, _)| *id == self.look_pick("bubble"))
            .map(|(_, bg, _)| *bg)
    }
    fn look_theme(&self) -> &str {
        if self.prefs.theme == "light" || (self.prefs.theme == "system" && !self.system_dark) {
            "light"
        } else {
            "dark"
        }
    }
    fn look_pick(&self, part: &str) -> &str {
        self.prefs
            .extra
            .get("look")
            .and_then(|v| v.get(self.look_theme()))
            .and_then(|v| v.get(part))
            .and_then(Value::as_str)
            .unwrap_or("stock")
    }
    fn look_options(&self, part: &str) -> Vec<(&'static str, u32, u32)> {
        let p = self.palette();
        let mut values = vec![(
            "stock",
            if part == "bubble" {
                p.accent
            } else {
                p.surface
            },
            if part == "bubble" {
                p.on_accent
            } else {
                p.text
            },
        )];
        if part == "bubble" {
            values.extend(BUBBLES);
        } else {
            values.extend(
                if self.look_theme() == "light" {
                    LIGHT.as_slice()
                } else {
                    DARK.as_slice()
                }
                .iter()
                .map(|(id, bg)| (*id, *bg, p.text)),
            );
        }
        values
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
                self.block(vec![
                    div()
                        .flex()
                        .justify_between()
                        .items_center()
                        .child(self.label(self.t(&format!("settings.look.{part}"))))
                        .child(self.hint(format!(
                            "{} · {}",
                            self.t(&format!("settings.look.{}", self.prefs.theme)),
                            self.t(&format!("look.{selected}"))
                        )))
                        .into_any_element(),
                    div()
                        .flex()
                        .flex_wrap()
                        .gap(px(10.))
                        .mt(px(12.))
                        .children(self.look_options(part).into_iter().map(|(id, bg, fg)| {
                            let choice = id.to_owned();
                            let name = part.to_owned();
                            div()
                                .id(SharedString::from(format!("look-{part}-{id}")))
                                .w(px(if part == "bubble" { 42. } else { 28. }))
                                .h(px(28.))
                                .rounded_full()
                                .flex()
                                .items_center()
                                .justify_center()
                                .bg(rgb(bg))
                                .text_color(rgb(fg))
                                .text_size(px(12.))
                                .font_weight(FontWeight::SEMIBOLD)
                                .border_2()
                                .border_color(rgb(if selected == id { p.text } else { p.border }))
                                .cursor_pointer()
                                .role(Role::RadioButton)
                                .aria_label(self.t(&format!("look.{id}")))
                                .aria_toggled(if selected == id {
                                    Toggled::True
                                } else {
                                    Toggled::False
                                })
                                .on_click(cx.listener(move |this, _, window, cx| {
                                    this.command(
                                        Command::Look(name.clone(), choice.clone()),
                                        window,
                                        cx,
                                    )
                                }))
                                .child(if part == "bubble" { "Aa" } else { "" })
                                .into_any_element()
                        }))
                        .into_any_element(),
                ])
            })
            .collect()
    }
}
