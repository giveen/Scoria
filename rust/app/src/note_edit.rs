//! Selection-aware rich-note edits, independent of GPUI and the platform IME.
//! All public ranges are UTF-8 byte ranges in `text()`, matching TextInput's internal indices.
use crate::note_document::{Document, Style, TONES, Tag};
use anyhow::{Result, bail};
use std::ops::Range;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ParagraphStyle {
    Title,
    Heading,
    Body,
    Mono,
    Quote,
    Bullets,
    Numbers,
    Checks,
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum InlineFormat {
    Bold,
    Italic,
    Underline,
    Strike,
    Tone(Option<String>),
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Run {
    pub text: String,
    pub style: Style,
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Paragraph {
    pub kind: ParagraphStyle,
    pub runs: Vec<Run>,
    pub indent: usize,
    pub checked: bool,
    pub quote: bool,
}
impl Paragraph {
    pub fn text(&self) -> String {
        self.runs.iter().map(|run| run.text.as_str()).collect()
    }
}
#[derive(Clone, Debug)]
pub struct EditDocument {
    paragraphs: Vec<Paragraph>,
    original_html: String,
    dirty: bool,
    save_requested: bool,
    typing: Option<(usize, Style)>,
}
impl EditDocument {
    pub fn new(document: &Document) -> Self {
        let mut paragraphs = document
            .blocks()
            .into_iter()
            .map(|block| Paragraph {
                kind: match block.tag {
                    Tag::Title => ParagraphStyle::Title,
                    Tag::Heading => ParagraphStyle::Heading,
                    Tag::Pre => ParagraphStyle::Mono,
                    Tag::Item if block.checkbox.is_some() => ParagraphStyle::Checks,
                    Tag::Item if block.number.is_some() => ParagraphStyle::Numbers,
                    Tag::Item => ParagraphStyle::Bullets,
                    _ if block.quote => ParagraphStyle::Quote,
                    _ => ParagraphStyle::Body,
                },
                runs: if block.spans.len() == 1 && block.spans[0].text == "\n" {
                    Vec::new()
                } else {
                    block
                        .spans
                        .into_iter()
                        .map(|span| Run {
                            text: span.text,
                            style: span.style,
                        })
                        .collect()
                },
                indent: block.indent,
                checked: block.done,
                quote: block.quote,
            })
            .collect::<Vec<_>>();
        if paragraphs.is_empty() {
            paragraphs.push(Paragraph {
                kind: ParagraphStyle::Body,
                runs: Vec::new(),
                indent: 0,
                checked: false,
                quote: false,
            });
        }
        Self {
            paragraphs,
            original_html: document.html().into(),
            dirty: false,
            save_requested: false,
            typing: None,
        }
    }
    pub fn text(&self) -> String {
        self.paragraphs
            .iter()
            .map(Paragraph::text)
            .collect::<Vec<_>>()
            .join("\n")
    }
    pub fn paragraphs(&self) -> &[Paragraph] {
        &self.paragraphs
    }
    pub fn paragraph_at(&self, at: usize) -> (usize, usize) {
        let (index, local) = self.location(at.min(self.text().len()));
        (index, at.min(self.text().len()) - local)
    }
    pub fn toggle_check(&mut self, index: usize) -> bool {
        let Some(paragraph) = self
            .paragraphs
            .get_mut(index)
            .filter(|paragraph| paragraph.kind == ParagraphStyle::Checks)
        else {
            return false;
        };
        paragraph.checked = !paragraph.checked;
        self.dirty = true;
        true
    }
    pub fn dirty(&self) -> bool {
        self.dirty || self.save_requested
    }
    pub fn request_save(&mut self) {
        self.save_requested = true;
    }
    pub fn html(&self) -> String {
        if !self.dirty {
            return self.original_html.clone();
        }
        let mut html = String::new();
        let mut lists: Vec<ParagraphStyle> = Vec::new();
        let mut quoted = false;
        for paragraph in &self.paragraphs {
            let is_list = matches!(
                paragraph.kind,
                ParagraphStyle::Bullets | ParagraphStyle::Numbers | ParagraphStyle::Checks
            );
            let quote = paragraph.quote || paragraph.kind == ParagraphStyle::Quote;
            if quote != quoted {
                close_lists(&mut lists, 0, &mut html);
                html.push_str(if quote {
                    "<blockquote>"
                } else {
                    "</blockquote>"
                });
                quoted = quote;
            }
            let depth = if is_list {
                paragraph.indent.saturating_sub(usize::from(quote)).max(1)
            } else {
                0
            };
            close_lists(&mut lists, depth, &mut html);
            if is_list {
                if lists.len() == depth && lists.last() != Some(&paragraph.kind) {
                    close_lists(&mut lists, depth - 1, &mut html);
                }
                if lists.len() == depth {
                    html.push_str("</li>");
                }
                while lists.len() < depth {
                    if !lists.is_empty() && lists.len() + 1 < depth {
                        html.push_str("<li>");
                    }
                    html.push_str(list_open(paragraph.kind));
                    lists.push(paragraph.kind);
                }
            }
            let (open, close) = match paragraph.kind {
                ParagraphStyle::Title => ("<h1>", "</h1>"),
                ParagraphStyle::Heading => ("<h2>", "</h2>"),
                ParagraphStyle::Body => ("<p>", "</p>"),
                ParagraphStyle::Mono => ("<pre>", "</pre>"),
                ParagraphStyle::Quote => ("<p>", "</p>"),
                ParagraphStyle::Checks if paragraph.checked => ("<li data-done=\"true\">", ""),
                _ => ("<li>", ""),
            };
            html.push_str(open);
            if paragraph.runs.is_empty() {
                html.push_str("<br>");
            }
            for run in &paragraph.runs {
                if paragraph.kind == ParagraphStyle::Mono {
                    html.push_str(&escape(&run.text));
                    continue;
                }
                let style = &run.style;
                for (on, tag) in [
                    (style.bold, "b"),
                    (style.italic, "i"),
                    (style.underline, "u"),
                    (style.strike, "s"),
                ] {
                    if on {
                        html.push_str(&format!("<{tag}>"));
                    }
                }
                if let Some(tone) = &style.tone {
                    html.push_str(&format!("<mark data-tone=\"{tone}\">"));
                }
                html.push_str(&escape(&run.text).replace('\n', "<br>"));
                if style.tone.is_some() {
                    html.push_str("</mark>");
                }
                for (on, tag) in [
                    (style.strike, "s"),
                    (style.underline, "u"),
                    (style.italic, "i"),
                    (style.bold, "b"),
                ] {
                    if on {
                        html.push_str(&format!("</{tag}>"));
                    }
                }
            }
            html.push_str(close);
        }
        close_lists(&mut lists, 0, &mut html);
        if quoted {
            html.push_str("</blockquote>");
        }
        Document::from_html(&html).html().into()
    }
    pub fn stored_text(&self) -> String {
        Document::from_html(&self.html()).text()
    }
    pub fn replace(&mut self, range: Range<usize>, replacement: &str) -> Result<()> {
        self.replace_internal(range, replacement, true)
    }
    pub fn soft_break(&mut self, range: Range<usize>) -> Result<()> {
        self.replace_internal(range, "\n", false)
    }
    fn replace_internal(
        &mut self,
        range: Range<usize>,
        replacement: &str,
        paragraphs: bool,
    ) -> Result<()> {
        self.validate(&range)?;
        let replacement = replacement.replace("\r\n", "\n").replace('\r', "\n");
        let (first, from) = self.location(range.start);
        let (last, to) = self.location(range.end);
        let mut style = self
            .typing
            .as_ref()
            .filter(|(at, _)| range.is_empty() && *at == range.start)
            .map(|(_, style)| style.clone())
            .unwrap_or_else(|| self.style_at_bias(range.start, !range.is_empty()));
        if self.paragraphs[first].kind == ParagraphStyle::Mono {
            style = Style::default();
        }
        let mut prefix = slice(&self.paragraphs[first].runs, 0..from);
        let suffix = slice(
            &self.paragraphs[last].runs,
            to..self.paragraphs[last].text().len(),
        );
        let pieces = if paragraphs {
            replacement.split('\n').collect::<Vec<_>>()
        } else {
            vec![replacement.as_str()]
        };
        let mut made = Vec::new();
        for (at, piece) in pieces.iter().enumerate() {
            let mut paragraph = self.paragraphs[first].clone();
            if at > 0 {
                paragraph.checked = false;
                if matches!(
                    paragraph.kind,
                    ParagraphStyle::Title | ParagraphStyle::Heading
                ) {
                    paragraph.kind = ParagraphStyle::Body;
                }
            }
            let mut runs = if at == 0 {
                std::mem::take(&mut prefix)
            } else {
                Vec::new()
            };
            if !piece.is_empty() {
                runs.push(Run {
                    text: (*piece).into(),
                    style: style.clone(),
                });
            }
            if at + 1 == pieces.len() {
                runs.extend(suffix.clone());
            }
            paragraph.runs = coalesce(runs);
            made.push(paragraph);
        }
        self.paragraphs.splice(first..=last, made);
        self.typing = Some((range.start + replacement.len(), style));
        self.dirty = true;
        Ok(())
    }
    pub fn format(&mut self, range: Range<usize>, format: InlineFormat) -> Result<()> {
        self.validate(&range)?;
        if let InlineFormat::Tone(Some(tone)) = &format
            && !TONES.contains(&tone.as_str())
        {
            bail!("Unknown note tone");
        }
        if range.is_empty() {
            let mut style = self
                .typing
                .as_ref()
                .filter(|(at, _)| *at == range.start)
                .map(|(_, style)| style.clone())
                .unwrap_or_else(|| self.style_at(range.start));
            let enabled = !has(&style, &format);
            apply(&mut style, &format, enabled);
            self.typing = Some((range.start, style));
            return Ok(());
        }
        let enabled = !self
            .runs_in(&range)
            .iter()
            .all(|run| has(&run.style, &format));
        let (first, from) = self.location(range.start);
        let (last, to) = self.location(range.end);
        for (at, paragraph) in self
            .paragraphs
            .iter_mut()
            .enumerate()
            .take(last + 1)
            .skip(first)
        {
            let start = if at == first { from } else { 0 };
            let end = if at == last {
                to
            } else {
                paragraph.text().len()
            };
            let runs = &paragraph.runs;
            let mut made = slice(runs, 0..start);
            made.extend(slice(runs, start..end).into_iter().map(|mut run| {
                apply(&mut run.style, &format, enabled);
                run
            }));
            made.extend(slice(runs, end..paragraph.text().len()));
            paragraph.runs = coalesce(made);
        }
        self.dirty = true;
        self.typing = None;
        Ok(())
    }
    pub fn paragraph_style(&mut self, range: Range<usize>, kind: ParagraphStyle) -> Result<()> {
        self.validate(&range)?;
        let (first, _) = self.location(range.start);
        let (last, offset) = self.location(range.end);
        let last = if !range.is_empty() && offset == 0 {
            last.saturating_sub(1).max(first)
        } else {
            last
        };
        for paragraph in &mut self.paragraphs[first..=last] {
            paragraph.kind = kind;
            paragraph.quote = kind == ParagraphStyle::Quote;
            paragraph.indent = usize::from(matches!(
                kind,
                ParagraphStyle::Bullets | ParagraphStyle::Numbers | ParagraphStyle::Checks
            ));
        }
        self.dirty = true;
        Ok(())
    }
    pub fn set_caret(&mut self, at: usize) {
        if self.typing.as_ref().is_some_and(|(old, _)| *old != at) {
            self.typing = None;
        }
    }
    pub fn style_at(&self, at: usize) -> Style {
        self.style_at_bias(at, false)
    }
    fn style_at_bias(&self, at: usize, right: bool) -> Style {
        let (paragraph, offset) = self.location(at.min(self.text().len()));
        let mut seen = 0;
        for run in &self.paragraphs[paragraph].runs {
            seen += run.text.len();
            if offset < seen || (!right && offset == seen) {
                return run.style.clone();
            }
        }
        Style::default()
    }
    fn runs_in(&self, range: &Range<usize>) -> Vec<Run> {
        let (first, from) = self.location(range.start);
        let (last, to) = self.location(range.end);
        (first..=last)
            .flat_map(|at| {
                slice(
                    &self.paragraphs[at].runs,
                    if at == first { from } else { 0 }..if at == last {
                        to
                    } else {
                        self.paragraphs[at].text().len()
                    },
                )
            })
            .collect()
    }
    fn validate(&self, range: &Range<usize>) -> Result<()> {
        let text = self.text();
        if range.start > range.end
            || range.end > text.len()
            || !text.is_char_boundary(range.start)
            || !text.is_char_boundary(range.end)
        {
            bail!("Note selection is not a valid UTF-8 range");
        }
        Ok(())
    }
    fn location(&self, at: usize) -> (usize, usize) {
        let mut remaining = at;
        for (index, paragraph) in self.paragraphs.iter().enumerate() {
            let len = paragraph.text().len();
            if remaining <= len || index + 1 == self.paragraphs.len() {
                return (index, remaining.min(len));
            }
            remaining -= len + 1;
        }
        (0, 0)
    }
}
fn slice(runs: &[Run], range: Range<usize>) -> Vec<Run> {
    let mut offset = 0;
    let mut out = Vec::new();
    for run in runs {
        let start = range.start.saturating_sub(offset).min(run.text.len());
        let end = range.end.saturating_sub(offset).min(run.text.len());
        if start < end {
            out.push(Run {
                text: run.text[start..end].into(),
                style: run.style.clone(),
            });
        }
        offset += run.text.len();
    }
    out
}
fn coalesce(runs: Vec<Run>) -> Vec<Run> {
    let mut out: Vec<Run> = Vec::new();
    for run in runs {
        if run.text.is_empty() {
            continue;
        }
        if let Some(last) = out.last_mut()
            && last.style == run.style
        {
            last.text.push_str(&run.text);
        } else {
            out.push(run);
        }
    }
    out
}
fn has(style: &Style, format: &InlineFormat) -> bool {
    match format {
        InlineFormat::Bold => style.bold,
        InlineFormat::Italic => style.italic,
        InlineFormat::Underline => style.underline,
        InlineFormat::Strike => style.strike,
        InlineFormat::Tone(tone) => style.tone == *tone,
    }
}
fn apply(style: &mut Style, format: &InlineFormat, enabled: bool) {
    match format {
        InlineFormat::Bold => style.bold = enabled,
        InlineFormat::Italic => style.italic = enabled,
        InlineFormat::Underline => style.underline = enabled,
        InlineFormat::Strike => style.strike = enabled,
        InlineFormat::Tone(tone) => style.tone = tone.clone(),
    }
}
fn escape(text: &str) -> String {
    text.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('\u{a0}', "&nbsp;")
}
fn list_open(kind: ParagraphStyle) -> &'static str {
    match kind {
        ParagraphStyle::Numbers => "<ol>",
        ParagraphStyle::Checks => "<ul class=\"notepad-checks\">",
        _ => "<ul>",
    }
}
fn close_lists(lists: &mut Vec<ParagraphStyle>, depth: usize, html: &mut String) {
    while lists.len() > depth {
        if let Some(kind) = lists.pop() {
            html.push_str("</li>");
            html.push_str(if kind == ParagraphStyle::Numbers {
                "</ol>"
            } else {
                "</ul>"
            });
        }
    }
}
