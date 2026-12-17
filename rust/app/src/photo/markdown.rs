//! The source only promotes paragraphs made entirely of media to a photo stack.
use super::Item;
use crate::project_guide::javascript_space;
use pulldown_cmark::{Event, Tag, TagEnd};
use regex::Regex;
use std::sync::OnceLock;

fn trim(text: &str) -> &str {
    text.trim_matches(javascript_space)
}

fn tokens() -> &'static Regex {
    static TOKEN: OnceLock<Regex> = OnceLock::new();
    TOKEN.get_or_init(|| {
        let address = r"<?([^\s<>()]*(?:\([^\s<>()]*\)[^\s<>()]*)*)>?";
        let name = r#"(?:\s+(?:"[^"]*"|'[^']*'))?"#;
        let pattern = format!(
            r#"^(?:\[!\[([^\]]*)\]\(\s*{address}{name}\s*\)\]\(\s*{address}\s*\)|!\[([^\]]*)\]\(\s*{address}{name}\s*\)|\[([^\]]+)\]\(\s*{address}\s*\)|(https?://[^\s<>"'`]+))"#
        );
        // ECMAScript whitespace differs from Rust's Unicode White_Space property.
        let pattern = pattern.replace(r"\s", r"[\x09-\x0d\x20\u{a0}\u{1680}\u{2000}-\u{200a}\u{2028}\u{2029}\u{202f}\u{205f}\u{3000}\u{feff}]");
        Regex::new(&pattern).expect("source media token")
    })
}

fn is_video(url: &str) -> bool {
    static VIDEO: OnceLock<Regex> = OnceLock::new();
    let pattern = VIDEO.get_or_init(|| Regex::new(r"(?i)^https?://(?:www\.|m\.|music\.)?(?:youtube\.com/(?:watch\?(?:[^#\s]*&)?v=|shorts/|live/|embed/)|youtu\.be/)[a-z0-9_-]{11}").expect("source video address"));
    pattern.find(url).is_some_and(|matched| {
        url[matched.end()..]
            .chars()
            .next()
            .is_none_or(|ch| !ch.is_ascii_alphanumeric() && ch != '_' && ch != '-')
    })
}

fn paragraph(text: &str) -> Option<Vec<Item>> {
    let mut rest = trim(text);
    let mut items = Vec::new();
    let mut count = 0;
    while !rest.is_empty() {
        let token = tokens().captures(rest)?;
        if rest.starts_with("[![") && token.get(2).is_none() {
            return None;
        }
        if let Some(url) = token.get(2).or_else(|| token.get(5)) {
            let address = url.as_str();
            let lower = address.to_ascii_lowercase();
            if !["http://", "https://", "ogpic://chat/"]
                .iter()
                .any(|prefix| lower.starts_with(prefix))
            {
                return None;
            }
            let href = token.get(3).map_or("", |value| value.as_str());
            let scheme = href.to_ascii_lowercase();
            items.push(Item {
                url: address.into(),
                name: trim(
                    token
                        .get(1)
                        .or_else(|| token.get(4))
                        .map_or("", |value| value.as_str()),
                )
                .into(),
                href: if ["http:", "https:", "mailto:"]
                    .iter()
                    .any(|prefix| scheme.starts_with(prefix))
                {
                    href.into()
                } else {
                    String::new()
                },
                width: 400.,
                height: 300.,
            });
        } else {
            let mut url = token.get(7).or_else(|| token.get(8))?.as_str();
            if token.get(8).is_some() {
                url = url.trim_end_matches([
                    '.', ',', ';', ':', '!', '?', '»', '"', '\'', '…', '*', '_', '~', ')',
                ]);
            }
            if !is_video(url) {
                return None;
            }
        }
        count += 1;
        rest = rest[token.get(0)?.end()..].trim_start_matches(javascript_space);
    }
    (count > 0).then_some(items)
}

pub(super) fn items(text: &str) -> Vec<Item> {
    let mut items = Vec::new();
    let mut stack = Vec::new();
    let mut lists: Vec<Vec<Option<Vec<Item>>>> = Vec::new();
    for (event, range) in pulldown_cmark::Parser::new(text).into_offset_iter() {
        match event {
            Event::Start(tag) => {
                if stack.is_empty() {
                    match &tag {
                        Tag::Paragraph => {
                            // Original parse() splits media-only lines away from adjacent prose.
                            let raw = &text[range.clone()];
                            if !trim(raw).starts_with("$$") && !trim(raw).starts_with("\\[") {
                                for line in raw.lines() {
                                    if let Some(shown) = paragraph(line) {
                                        items.extend(shown);
                                    }
                                }
                            }
                        }
                        Tag::CodeBlock(pulldown_cmark::CodeBlockKind::Indented) => {
                            // The source block parser only fences code; indentation alone is prose.
                            for line in text[range.clone()].lines() {
                                if let Some(shown) = paragraph(line) {
                                    items.extend(shown);
                                }
                            }
                        }
                        _ => {}
                    }
                }
                if matches!(tag, Tag::List(_)) {
                    lists.push(Vec::new());
                } else if matches!(tag, Tag::Item)
                    && let Some(list) = lists.last_mut()
                {
                    let raw = trim(&text[range]);
                    let body = raw.find([' ', '\t']).map(|index| trim(&raw[index..]));
                    list.push(body.and_then(paragraph));
                }
                stack.push(tag.to_end());
            }
            Event::End(end) => {
                stack.pop();
                if matches!(end, TagEnd::List(_))
                    && let Some(list) = lists
                        .pop()
                        .filter(|list| !list.is_empty() && list.iter().all(Option::is_some))
                {
                    items.extend(list.into_iter().flatten().flatten());
                }
            }
            Event::Html(raw) if stack.is_empty() || stack == [TagEnd::HtmlBlock] => {
                // Source escapes HTML as prose and still separates media-only lines.
                for line in raw.lines() {
                    if let Some(shown) = paragraph(line) {
                        items.extend(shown);
                    }
                }
            }
            _ => {}
        }
    }
    items
}
