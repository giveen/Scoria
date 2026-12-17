use super::*;
use gpui::{Font, FontStyle, FontWeight, StrikethroughStyle, UnderlineStyle};
use scoria::note_edit::{EditDocument, InlineFormat, ParagraphStyle};

pub(super) struct LineStyle {
    pub font_size: Pixels,
    pub height: Pixels,
    pub inset: Pixels,
    pub margin: Pixels,
    pub runs: Vec<TextRun>,
    pub marker: Option<String>,
}
impl TextInput {
    pub(super) fn format_shortcut(
        &mut self,
        format: InlineFormat,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.rich.is_some() {
            self.format_selection(format, window, cx);
        } else {
            cx.propagate();
        }
    }
    pub(super) fn toggle_rich_marker(
        &mut self,
        position: Point<Pixels>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some(bounds) = self.last_bounds else {
            return false;
        };
        let Some(document) = self.rich.as_ref() else {
            return false;
        };
        let Some(row) = self.rows.iter().find(|row| {
            row.marker.is_some()
                && position.y >= bounds.top() + row.top
                && position.y < bounds.top() + row.top + row.height
                && position.x >= bounds.left() + row.inset - px(26.)
                && position.x < bounds.left() + row.inset
        }) else {
            return false;
        };
        let (index, _) = document.paragraph_at(row.start);
        if document.paragraphs()[index].kind != ParagraphStyle::Checks {
            return false;
        }
        self.record_undo();
        if let Some(document) = &mut self.rich {
            document.toggle_check(index);
        }
        self.is_selecting = false;
        self.changed(window, cx);
        true
    }
    pub fn rich_document(&self) -> Option<&EditDocument> {
        self.rich.as_ref()
    }
    pub fn set_rich_document(
        &mut self,
        document: EditDocument,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.content = document.text().into();
        self.selected_range = self.content.len()..self.content.len();
        self.selection_reversed = false;
        self.marked_range = None;
        self.composition_before = None;
        self.undo.clear();
        self.redo.clear();
        self.rich = Some(document);
        self.changed(window, cx);
    }
    pub fn format_selection(
        &mut self,
        format: InlineFormat,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.rich.is_none() {
            return;
        }
        self.record_undo();
        if let Some(document) = &mut self.rich
            && let Err(error) = document.format(self.selected_range.clone(), format)
        {
            eprintln!("Note formatting: {error}");
            return;
        }
        self.changed(window, cx);
    }
    pub fn set_paragraph_style(
        &mut self,
        style: ParagraphStyle,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.rich.is_none() {
            return;
        }
        self.record_undo();
        if let Some(document) = &mut self.rich
            && let Err(error) = document.paragraph_style(self.selected_range.clone(), style)
        {
            eprintln!("Note paragraph: {error}");
            return;
        }
        self.changed(window, cx);
    }
    pub fn toggle_current_check(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(document) = self.rich.as_ref() else {
            return;
        };
        let (index, _) = document.paragraph_at(self.selected_range.start);
        self.record_undo();
        if let Some(document) = &mut self.rich
            && document.toggle_check(index)
        {
            self.changed(window, cx);
        }
    }
    pub(super) fn replace_content(&mut self, range: Range<usize>, text: &str) -> bool {
        if let Some(document) = &mut self.rich {
            let result = if self.rich_soft_break && text == "\n" {
                document.soft_break(range)
            } else {
                document.replace(range, text)
            };
            if let Err(error) = result {
                eprintln!("Note edit: {error}");
                return false;
            }
            self.content = document.text().into();
        } else {
            self.content = format!(
                "{}{}{}",
                &self.content[..range.start],
                text,
                &self.content[range.end..]
            )
            .into();
        }
        true
    }
    pub(super) fn line_style(
        &self,
        offset: usize,
        text: &str,
        font: Font,
        font_size: Pixels,
        empty: bool,
    ) -> LineStyle {
        let plain = || LineStyle {
            font_size,
            height: self.line_height,
            inset: px(0.),
            margin: px(0.),
            marker: None,
            runs: vec![TextRun {
                len: text.len(),
                font: font.clone(),
                color: rgb(if empty {
                    self.muted_color
                } else {
                    self.text_color
                })
                .into(),
                background_color: None,
                underline: None,
                strikethrough: None,
            }],
        };
        let Some(document) = self.rich.as_ref().filter(|_| !empty) else {
            return plain();
        };
        let (index, start) = document.paragraph_at(offset);
        let paragraph = &document.paragraphs()[index];
        let size = match paragraph.kind {
            ParagraphStyle::Title => 24.,
            ParagraphStyle::Heading => 18.,
            ParagraphStyle::Mono => 13.,
            _ => 15.,
        };
        let height = px(size
            * if paragraph.kind == ParagraphStyle::Title {
                1.2
            } else if paragraph.kind == ParagraphStyle::Heading {
                1.3
            } else {
                1.5
            });
        let light = self.text_color < 0x808080;
        let tones = if light {
            [
                0x8054e2, 0x009280, 0x246ee2, 0xd8307c, 0xde9c00, 0xe66a14, 0x1e9646,
            ]
        } else {
            [
                0xbea0ff, 0x48dec8, 0x70acff, 0xff86c0, 0xffd460, 0xffa262, 0x80da86,
            ]
        };
        let mut runs = Vec::new();
        let mut run_start = start;
        for run in &paragraph.runs {
            let from = offset.max(run_start);
            let to = (offset + text.len()).min(run_start + run.text.len());
            if from < to {
                let mut font = font.clone();
                font.weight = if run.style.bold
                    || matches!(
                        paragraph.kind,
                        ParagraphStyle::Title | ParagraphStyle::Heading
                    ) {
                    FontWeight::BOLD
                } else {
                    FontWeight::NORMAL
                };
                if run.style.italic {
                    font.style = FontStyle::Italic;
                }
                if paragraph.kind == ParagraphStyle::Mono {
                    font.family = "DejaVu Sans Mono".into();
                }
                let tone = run
                    .style
                    .tone
                    .as_deref()
                    .and_then(|tone| {
                        scoria::note_document::TONES
                            .iter()
                            .position(|name| *name == tone)
                    })
                    .map(|at| tones[at]);
                let heading_tone = (paragraph.kind == ParagraphStyle::Heading).then(|| {
                    tones[document.paragraphs()[..index]
                        .iter()
                        .filter(|paragraph| paragraph.kind == ParagraphStyle::Heading)
                        .count()
                        % tones.len()]
                });
                let color = if paragraph.checked || run.style.strike || paragraph.quote {
                    self.muted_color
                } else {
                    tone.or(heading_tone).unwrap_or(self.text_color)
                };
                runs.push(TextRun {
                    len: to - from,
                    font,
                    color: rgb(color).into(),
                    background_color: tone.map(|tone| rgba((tone << 8) | 43).into()),
                    underline: run.style.underline.then_some(UnderlineStyle {
                        thickness: px(1.5),
                        color: Some(rgb(color).into()),
                        wavy: false,
                    }),
                    strikethrough: (run.style.strike || paragraph.checked).then_some(
                        StrikethroughStyle {
                            thickness: px(1.),
                            color: Some(rgb(color).into()),
                        },
                    ),
                });
            }
            run_start += run.text.len();
        }
        if runs.is_empty() {
            runs = plain().runs;
        }
        let listed = matches!(
            paragraph.kind,
            ParagraphStyle::Bullets | ParagraphStyle::Numbers | ParagraphStyle::Checks
        );
        let marker = (offset == start && listed).then(|| match paragraph.kind {
            ParagraphStyle::Checks => {
                if paragraph.checked {
                    "✓".into()
                } else {
                    "○".into()
                }
            }
            ParagraphStyle::Numbers => {
                let preceding = document.paragraphs()[..index]
                    .iter()
                    .rev()
                    .take_while(|other| {
                        other.kind == ParagraphStyle::Numbers && other.indent == paragraph.indent
                    })
                    .count();
                format!("{}.", preceding + 1)
            }
            _ => "•".into(),
        });
        LineStyle {
            font_size: px(size),
            height,
            inset: px(if listed {
                26. + paragraph.indent.saturating_sub(1) as f32 * 20.
            } else if paragraph.quote {
                14.
            } else {
                0.
            }),
            margin: if offset + text.len() == start + paragraph.text().len() {
                px(6.)
            } else {
                px(0.)
            },
            runs,
            marker,
        }
    }
}

#[cfg(test)]
#[path = "rich_tests.rs"]
mod tests;
