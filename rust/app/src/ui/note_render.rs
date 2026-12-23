use super::*;
use gpui::{FontStyle, HighlightStyle, StrikethroughStyle, StyledText, UnderlineStyle};
use scoria::note_document::{Block, Document, TONES, Tag};

fn tone(name: &str, light: bool) -> u32 {
    let colors = if light {
        [
            0x8054e2, 0x009280, 0x246ee2, 0xd8307c, 0xde9c00, 0xe66a14, 0x1e9646,
        ]
    } else {
        [
            0xbea0ff, 0x48dec8, 0x70acff, 0xff86c0, 0xffd460, 0xffa262, 0x80da86,
        ]
    };
    colors[TONES.iter().position(|value| *value == name).unwrap_or(0)]
}
fn styled(block: &Block, p: Palette, scale: f32) -> StyledText {
    let light = p.background > 0x808080;
    let heading =
        (block.tag == Tag::Heading).then(|| tone(TONES[block.heading % TONES.len()], light));
    let mut text = String::new();
    let mut highlights = Vec::new();
    for span in &block.spans {
        let start = text.len();
        text.push_str(&span.text);
        let color = span
            .style
            .tone
            .as_deref()
            .map(|name| tone(name, light))
            .or(heading)
            .unwrap_or(if span.style.strike || block.done || block.quote {
                p.muted
            } else {
                p.text
            });
        highlights.push((
            start..text.len(),
            HighlightStyle {
                color: Some(rgb(color).into()),
                font_weight: span.style.bold.then_some(FontWeight::BOLD),
                font_style: span.style.italic.then_some(FontStyle::Italic),
                underline: span.style.underline.then_some(UnderlineStyle {
                    thickness: px(1.5 * scale),
                    color: Some(rgb(color).into()),
                    wavy: false,
                }),
                strikethrough: (span.style.strike || block.done).then_some(StrikethroughStyle {
                    thickness: px(scale),
                    color: Some(rgb(color).into()),
                }),
                background_color: span
                    .style
                    .tone
                    .as_ref()
                    .map(|_| rgba((color << 8) | 43).into()),
                ..Default::default()
            },
        ));
    }
    StyledText::new(text).with_highlights(highlights)
}

impl Scoria {
    pub(super) fn rich_note_toolbar(&self, cx: &Context<Self>) -> AnyElement {
        use scoria::note_edit::{InlineFormat, ParagraphStyle};
        let mut rows = Vec::new();
        rows.push(
            div()
                .flex()
                .flex_wrap()
                .children(
                    [
                        ("bold", "B", InlineFormat::Bold),
                        ("italic", "I", InlineFormat::Italic),
                        ("underline", "U", InlineFormat::Underline),
                        ("strike", "S", InlineFormat::Strike),
                    ]
                    .map(|(id, label, format)| {
                        self.button(
                            format!("note-format-{id}"),
                            label,
                            Command::Note(notes_panel::NoteCommand::Format(format)),
                            cx,
                        )
                    }),
                )
                .child(self.icon_button(
                    "note-check-current",
                    self.t("notes.title"),
                    "check.svg",
                    13.,
                    Command::Note(notes_panel::NoteCommand::CheckCurrent),
                    cx,
                ))
                .into_any_element(),
        );
        rows.push(
            div()
                .flex()
                .flex_wrap()
                .children(
                    [
                        ("title", ParagraphStyle::Title),
                        ("heading", ParagraphStyle::Heading),
                        ("body", ParagraphStyle::Body),
                        ("mono", ParagraphStyle::Mono),
                        ("bullets", ParagraphStyle::Bullets),
                        ("numbers", ParagraphStyle::Numbers),
                        ("checks", ParagraphStyle::Checks),
                        ("quote", ParagraphStyle::Quote),
                    ]
                    .map(|(id, style)| {
                        self.button(
                            format!("note-style-{id}"),
                            self.t(&format!("notes.style.{id}")),
                            Command::Note(notes_panel::NoteCommand::Paragraph(style)),
                            cx,
                        )
                    }),
                )
                .into_any_element(),
        );
        rows.push(
            div()
                .flex()
                .flex_wrap()
                .children(["lilac", "pink", "orange", "green", "blue"].map(|tone| {
                    self.button(
                        format!("note-tone-{tone}"),
                        self.t(&format!("notes.colour.{tone}")),
                        Command::Note(notes_panel::NoteCommand::Format(InlineFormat::Tone(Some(
                            tone.into(),
                        )))),
                        cx,
                    )
                }))
                .child(self.button(
                    "note-tone-clear",
                    self.t("notes.colour.none"),
                    Command::Note(notes_panel::NoteCommand::Format(InlineFormat::Tone(None))),
                    cx,
                ))
                .into_any_element(),
        );
        div()
            .flex()
            .flex_col()
            .gap(design(2.))
            .children(rows)
            .into_any_element()
    }
    pub(super) fn rich_note_page(
        &self,
        document: &Document,
        miniature: bool,
        note_id: &str,
        cx: &Context<Self>,
    ) -> AnyElement {
        let p = self.palette();
        let scale = if miniature { 0.6 } else { 1. };
        let mut page = div()
            .flex()
            .flex_col()
            .text_size(design(15. * scale))
            .line_height(design(22.5 * scale));
        for (at, block) in document.blocks().iter().enumerate() {
            let size = match block.tag {
                Tag::Title => 24.,
                Tag::Heading => 18.,
                _ => 15.,
            } * scale;
            let mut words = div()
                .min_w_0()
                .when(block.tag != Tag::Heading, |s| s.flex_1())
                .text_size(design(size))
                .line_height(design(if block.tag == Tag::Title {
                    size * 1.2
                } else if block.tag == Tag::Heading {
                    size * 1.3
                } else {
                    size * 1.5
                }))
                .when(matches!(block.tag, Tag::Title | Tag::Heading), |s| {
                    s.font_weight(FontWeight::BOLD)
                })
                .when(block.tag == Tag::Pre, |s| {
                    s.font_family("DejaVu Sans Mono")
                        .text_size(design(13. * scale))
                        .p(design(10. * scale))
                        .rounded(design(8. * scale))
                        .bg(rgb(p.raised))
                })
                .when(block.quote, |s| {
                    s.border_l(design(2.))
                        .border_color(rgb(p.muted))
                        .pl(design(12. * scale))
                })
                .child(styled(block, p, scale * self.size_state.zoom));
            if block.tag == Tag::Heading {
                let color = tone(TONES[block.heading % TONES.len()], p.background > 0x808080);
                words = words
                    .px(design(size * 0.4))
                    .py(design(size * 0.06))
                    .rounded(design(size * 0.34))
                    .bg(rgba((color << 8) | 38));
            }
            let mut row = div()
                .flex()
                .gap(design(8. * scale))
                .mb(design(6. * scale))
                .pl(design(block.indent.saturating_sub(1) as f32 * 20. * scale));
            if let Some(node) = block.checkbox {
                let note = note_id.to_owned();
                row = row.child(
                    div()
                        .id(SharedString::from(format!("note-check-{note_id}-{at}")))
                        .size(design(18. * scale))
                        .mt(design(2. * scale))
                        .rounded_full()
                        .border(design(1.))
                        .border_color(rgb(if block.done { 0xffcc00 } else { p.muted }))
                        .when(block.done, |s| s.bg(rgb(0xffcc00)))
                        .text_color(rgb(p.on_accent))
                        .text_size(design(12. * scale))
                        .flex()
                        .items_center()
                        .justify_center()
                        .when(!miniature, |s| {
                            s.focusable()
                                .tab_stop(true)
                                .role(Role::CheckBox)
                                .aria_label(
                                    block
                                        .spans
                                        .iter()
                                        .map(|span| span.text.as_str())
                                        .collect::<String>(),
                                )
                                .aria_toggled(if block.done {
                                    Toggled::True
                                } else {
                                    Toggled::False
                                })
                                .cursor_pointer()
                                .on_click(cx.listener(move |this, _, window, cx| {
                                    this.note_command(
                                        notes_panel::NoteCommand::ToggleCheck(note.clone(), node),
                                        window,
                                        cx,
                                    )
                                }))
                        })
                        .when(block.done, |s| {
                            s.child(
                                svg()
                                    .path("check.svg")
                                    .size(design(11.))
                                    .text_color(rgb(p.accent)),
                            )
                        }),
                );
            } else if block.tag == Tag::Item {
                row = row.child(
                    div().text_color(rgb(p.muted)).child(
                        block
                            .number
                            .map(|n| format!("{n}."))
                            .unwrap_or_else(|| "•".into()),
                    ),
                );
            }
            page = page.child(row.when(block.done, |s| s.opacity(0.55)).child(words));
        }
        page.into_any_element()
    }
}
