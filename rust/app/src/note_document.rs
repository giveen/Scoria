//! Safe native representation of the original notepad's deliberately small HTML vocabulary.
//!
//! HTML5 parsing normalizes pasted/malformed markup; no DOM, script, URLs, CSS or event handlers
//! are exposed to the native renderer. Nodes live in an arena so deeply nested notes do not
//! recurse while parsing, serializing, extracting text or dropping the document.
use scraper::{Html, Node as HtmlNode};
use serde_json::Value;

pub const HTML_MAX: usize = 60_000;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tag {
    Title,
    Heading,
    Paragraph,
    Pre,
    Quote,
    Bullets,
    Numbers,
    Item,
    Bold,
    Italic,
    Underline,
    Strike,
    Break,
    Mark,
}
impl Tag {
    fn from_name(name: &str) -> Option<Self> {
        Some(match name {
            "h1" => Self::Title,
            "h2" | "h3" | "h4" => Self::Heading,
            "p" | "div" => Self::Paragraph,
            "pre" => Self::Pre,
            "blockquote" => Self::Quote,
            "ul" => Self::Bullets,
            "ol" => Self::Numbers,
            "li" => Self::Item,
            "b" | "strong" => Self::Bold,
            "i" | "em" => Self::Italic,
            "u" => Self::Underline,
            "s" | "strike" | "del" => Self::Strike,
            "br" => Self::Break,
            "mark" => Self::Mark,
            _ => return None,
        })
    }
    fn name(self) -> &'static str {
        match self {
            Self::Title => "h1",
            Self::Heading => "h2",
            Self::Paragraph => "p",
            Self::Pre => "pre",
            Self::Quote => "blockquote",
            Self::Bullets => "ul",
            Self::Numbers => "ol",
            Self::Item => "li",
            Self::Bold => "b",
            Self::Italic => "i",
            Self::Underline => "u",
            Self::Strike => "s",
            Self::Break => "br",
            Self::Mark => "mark",
        }
    }
    fn inline(self) -> bool {
        matches!(
            self,
            Self::Bold | Self::Italic | Self::Underline | Self::Strike | Self::Break | Self::Mark
        )
    }
}

pub const TONES: [&str; 7] = [
    "lilac",
    "turquoise",
    "blue",
    "pink",
    "yellow",
    "orange",
    "green",
];

#[derive(Clone, Debug)]
pub enum Kind {
    Text(String),
    Element {
        tag: Tag,
        tone: Option<String>,
        checks: bool,
        done: bool,
    },
}
#[derive(Clone, Debug)]
pub struct Node {
    pub kind: Kind,
    pub children: Vec<usize>,
}
#[derive(Clone, Debug, Default)]
pub struct Document {
    pub nodes: Vec<Node>,
    pub roots: Vec<usize>,
    html: String,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Style {
    pub bold: bool,
    pub italic: bool,
    pub underline: bool,
    pub strike: bool,
    pub tone: Option<String>,
}
#[derive(Clone, Debug)]
pub struct Span {
    pub text: String,
    pub style: Style,
}
#[derive(Clone, Debug)]
pub struct Block {
    pub tag: Tag,
    pub spans: Vec<Span>,
    pub indent: usize,
    pub number: Option<usize>,
    pub checkbox: Option<usize>,
    pub done: bool,
    pub heading: usize,
    pub quote: bool,
}

impl Document {
    pub fn from_note(note: &Value) -> Self {
        if let Some(html) = note["html"].as_str().filter(|s| !s.is_empty()) {
            Self::from_html(html)
        } else {
            Self::from_text(note["text"].as_str().unwrap_or(""))
        }
    }
    pub fn from_text(text: &str) -> Self {
        let html = text
            .split('\n')
            .map(|line| {
                format!(
                    "<p>{}</p>",
                    if line.is_empty() {
                        "<br>".into()
                    } else {
                        escape(line, true)
                    }
                )
            })
            .collect::<String>();
        // As htmlOf in the original, legacy plain notes become paragraphs before sanitizing.
        let mut document = Self::parse(&html);
        document.html = html;
        document
    }
    pub fn from_html(html: &str) -> Self {
        let mut document = Self::parse(html);
        let serialized = document.serialize();
        document.html = utf16_prefix(&serialized, HTML_MAX).to_owned();
        if document.html.len() != serialized.len() {
            let saved = document.html;
            document = Self::parse(&saved);
            document.html = saved;
        }
        document
    }
    fn parse(html: &str) -> Self {
        let fragment = Html::parse_fragment(html);
        let mut result = Self::default();
        let mut pending: Vec<_> = fragment
            .root_element()
            .children()
            .map(|node| (node, None::<usize>))
            .collect();
        pending.reverse();
        while let Some((node, parent)) = pending.pop() {
            let made = match node.value() {
                HtmlNode::Text(text) => Some(Kind::Text(text.text.replace('\u{200b}', ""))),
                HtmlNode::Element(element) => Tag::from_name(element.name()).and_then(|tag| {
                    let tone = element
                        .attr("data-tone")
                        .filter(|_| tag == Tag::Mark)
                        .filter(|tone| TONES.contains(tone))
                        .map(str::to_owned);
                    if tag == Tag::Mark && tone.is_none() {
                        return None;
                    }
                    Some(Kind::Element {
                        tag,
                        tone,
                        checks: tag == Tag::Bullets
                            && element.attr("class").is_some_and(|classes| {
                                classes
                                    .split_ascii_whitespace()
                                    .any(|c| c == "notepad-checks")
                            }),
                        done: tag == Tag::Item && element.attr("data-done") == Some("true"),
                    })
                }),
                _ => continue,
            };
            let mut next_parent = parent;
            if let Some(kind) = made {
                let pre = matches!(kind, Kind::Element { tag: Tag::Pre, .. });
                let br = matches!(
                    kind,
                    Kind::Element {
                        tag: Tag::Break,
                        ..
                    }
                );
                let index = result.nodes.len();
                result.nodes.push(Node {
                    kind,
                    children: Vec::new(),
                });
                if let Some(parent) = parent {
                    result.nodes[parent].children.push(index);
                } else {
                    result.roots.push(index);
                }
                next_parent = Some(index);
                if pre {
                    let text = node
                        .descendants()
                        .filter_map(|child| child.value().as_text())
                        .map(|text| text.text.as_ref())
                        .collect::<String>();
                    let child = result.nodes.len();
                    result.nodes.push(Node {
                        kind: Kind::Text(text),
                        children: Vec::new(),
                    });
                    result.nodes[index].children.push(child);
                    continue;
                }
                if br {
                    continue;
                }
            }
            let children: Vec<_> = node.children().collect();
            pending.extend(children.into_iter().rev().map(|child| (child, next_parent)));
        }
        result
    }
    pub fn html(&self) -> &str {
        &self.html
    }
    fn serialize(&self) -> String {
        let mut out = String::new();
        let mut pending: Vec<_> = self.roots.iter().rev().map(|&id| (id, false)).collect();
        while let Some((id, closing)) = pending.pop() {
            match &self.nodes[id].kind {
                Kind::Text(text) => out.push_str(&escape(text, false)),
                Kind::Element {
                    tag,
                    tone,
                    checks,
                    done,
                } => {
                    if closing {
                        out.push_str(&format!("</{}>", tag.name()));
                        continue;
                    }
                    out.push('<');
                    out.push_str(tag.name());
                    if let Some(tone) = tone {
                        out.push_str(&format!(" data-tone=\"{tone}\""));
                    }
                    if *checks {
                        out.push_str(" class=\"notepad-checks\"");
                    }
                    if *done {
                        out.push_str(" data-done=\"true\"");
                    }
                    out.push('>');
                    if *tag != Tag::Break {
                        pending.push((id, true));
                        pending.extend(
                            self.nodes[id]
                                .children
                                .iter()
                                .rev()
                                .map(|&child| (child, false)),
                        );
                    }
                }
            }
        }
        out
    }
    fn inner_text(&self, root: usize) -> String {
        let mut out = String::new();
        let mut pending = vec![(root, false)];
        while let Some((id, closing)) = pending.pop() {
            if closing {
                out.push('\n');
                continue;
            }
            match &self.nodes[id].kind {
                Kind::Text(text) => out.push_str(text),
                Kind::Element {
                    tag: Tag::Break, ..
                } => out.push('\n'),
                Kind::Element { tag, .. } => {
                    if !tag.inline() {
                        out.push('\n');
                        pending.push((id, true));
                    }
                    pending.extend(
                        self.nodes[id]
                            .children
                            .iter()
                            .rev()
                            .map(|&child| (child, false)),
                    );
                }
            }
        }
        out
    }
    /// The original textOf contract: direct element children, list/quote recursion, collapsed words.
    pub fn text(&self) -> String {
        let mut lines = Vec::new();
        let mut pending: Vec<_> = self.roots.iter().rev().map(|&id| (id, false)).collect();
        while let Some((id, checks)) = pending.pop() {
            let Kind::Element {
                tag,
                checks: own_checks,
                done,
                ..
            } = &self.nodes[id].kind
            else {
                continue;
            };
            if matches!(tag, Tag::Bullets | Tag::Numbers | Tag::Quote) {
                pending.extend(
                    self.nodes[id]
                        .children
                        .iter()
                        .rev()
                        .map(|&child| (child, *own_checks)),
                );
            } else {
                let words = collapse(&self.inner_text(id).replace('\u{200b}', ""));
                if words.is_empty() {
                    continue;
                }
                lines.push(format!(
                    "{}{words}",
                    if *tag == Tag::Item {
                        if checks {
                            if *done { "[x] " } else { "[ ] " }
                        } else {
                            "- "
                        }
                    } else {
                        ""
                    }
                ));
            }
        }
        lines.join("\n")
    }
    pub fn toggle_check(&mut self, id: usize) -> bool {
        if !self.nodes.iter().any(|node| {
            matches!(
                node.kind,
                Kind::Element {
                    tag: Tag::Bullets,
                    checks: true,
                    ..
                }
            ) && node.children.contains(&id)
        }) {
            return false;
        }
        let Some(Node {
            kind:
                Kind::Element {
                    tag: Tag::Item,
                    done,
                    ..
                },
            ..
        }) = self.nodes.get_mut(id)
        else {
            return false;
        };
        *done = !*done;
        *self = Self::from_html(&self.serialize());
        true
    }
    pub fn blocks(&self) -> Vec<Block> {
        let first = self
            .roots
            .iter()
            .copied()
            .find(|&id| matches!(self.nodes[id].kind, Kind::Element { .. }));
        let mut pending: Vec<_> = self
            .roots
            .iter()
            .rev()
            .map(|&id| (id, 0, false, None, false))
            .collect();
        let mut blocks = Vec::new();
        let mut heading = 0;
        while let Some((id, indent, checks, number, quote)) = pending.pop() {
            let Kind::Element {
                tag,
                checks: own_checks,
                done,
                ..
            } = &self.nodes[id].kind
            else {
                continue;
            };
            if matches!(tag, Tag::Bullets | Tag::Numbers | Tag::Quote) {
                let children = &self.nodes[id].children;
                for (at, &child) in children.iter().enumerate().rev() {
                    pending.push((
                        child,
                        indent + 1,
                        *own_checks,
                        (*tag == Tag::Numbers).then_some(at + 1),
                        quote || *tag == Tag::Quote,
                    ));
                }
                continue;
            }
            if tag.inline() {
                continue;
            }
            let display_tag = if Some(id) == first && *tag == Tag::Paragraph {
                Tag::Title
            } else {
                *tag
            };
            let spans = self.spans(id);
            blocks.push(Block {
                tag: display_tag,
                spans,
                indent,
                number,
                checkbox: (*tag == Tag::Item && checks).then_some(id),
                done: *done,
                heading,
                quote,
            });
            if *tag == Tag::Heading {
                heading += 1;
            }
            for &child in self.nodes[id].children.iter().rev() {
                if matches!(
                    self.nodes[child].kind,
                    Kind::Element {
                        tag: Tag::Bullets | Tag::Numbers | Tag::Quote,
                        ..
                    }
                ) {
                    pending.push((child, indent, false, None, quote));
                }
            }
        }
        blocks
    }
    fn spans(&self, root: usize) -> Vec<Span> {
        let mut spans = Vec::new();
        let mut pending = vec![(root, Style::default())];
        while let Some((id, mut style)) = pending.pop() {
            match &self.nodes[id].kind {
                Kind::Text(text) => spans.push(Span {
                    text: text.clone(),
                    style,
                }),
                Kind::Element { tag, tone, .. } => {
                    if id != root && matches!(tag, Tag::Bullets | Tag::Numbers | Tag::Quote) {
                        continue;
                    }
                    match tag {
                        Tag::Bold => style.bold = true,
                        Tag::Italic => style.italic = true,
                        Tag::Underline => style.underline = true,
                        Tag::Strike => style.strike = true,
                        Tag::Mark => style.tone = tone.clone(),
                        Tag::Break => {
                            spans.push(Span {
                                text: "\n".into(),
                                style,
                            });
                            continue;
                        }
                        _ => {}
                    }
                    pending.extend(
                        self.nodes[id]
                            .children
                            .iter()
                            .rev()
                            .map(|&child| (child, style.clone())),
                    );
                }
            }
        }
        spans
    }
}

fn escape(text: &str, quotes: bool) -> String {
    let mut escaped = String::new();
    for c in text.chars() {
        match c {
            '&' => escaped.push_str("&amp;"),
            '<' => escaped.push_str("&lt;"),
            '>' => escaped.push_str("&gt;"),
            '"' if quotes => escaped.push_str("&quot;"),
            '\u{a0}' if !quotes => escaped.push_str("&nbsp;"),
            _ => escaped.push(c),
        }
    }
    escaped
}
fn utf16_prefix(text: &str, limit: usize) -> &str {
    let mut units = 0;
    for (at, c) in text.char_indices() {
        units += c.len_utf16();
        if units > limit {
            return &text[..at];
        }
    }
    text
}
fn collapse(text: &str) -> String {
    text.split(|c: char| matches!(c, '\u{9}'..='\u{d}' | ' ' | '\u{a0}' | '\u{1680}' | '\u{2000}'..='\u{200a}' | '\u{2028}' | '\u{2029}' | '\u{202f}' | '\u{205f}' | '\u{3000}' | '\u{feff}'))
        .filter(|word| !word.is_empty())
        .collect::<Vec<_>>()
        .join(" ")
}
