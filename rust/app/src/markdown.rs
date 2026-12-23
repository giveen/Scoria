//! Native Markdown: model text is never interpreted as HTML or executable code.
use crate::size_ui::design;
use crate::theme::Palette;
use gpui::{
    AnyElement, ClipboardItem, FontStyle, FontWeight, HighlightStyle, InteractiveText, Rgba,
    SharedString, StrikethroughStyle, StyledText, UnderlineStyle, div, prelude::*, px, rgb, rgba,
};
use pulldown_cmark::{
    Alignment, BlockQuoteKind, CodeBlockKind, Event, Options, Parser, Tag, TagEnd,
};
use std::{
    collections::{BTreeMap, VecDeque},
    ops::Range,
    sync::{Mutex, OnceLock},
};

fn slide_index_map() -> &'static Mutex<BTreeMap<String, usize>> {
    static MAP: OnceLock<Mutex<BTreeMap<String, usize>>> = OnceLock::new();
    MAP.get_or_init(|| Mutex::new(BTreeMap::new()))
}

fn get_slide_index(id: &str) -> usize {
    slide_index_map()
        .lock()
        .ok()
        .and_then(|m| m.get(id).copied())
        .unwrap_or(0)
}

fn step_slide_index(id: &str, delta: isize, total: usize) {
    if total == 0 {
        return;
    }
    if let Ok(mut map) = slide_index_map().lock() {
        let cur = map.get(id).copied().unwrap_or(0) as isize;
        let next = (cur + delta).rem_euclid(total as isize) as usize;
        map.insert(id.to_owned(), next);
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
struct Span {
    text: String,
    bold: bool,
    italic: bool,
    strike: bool,
    code: bool,
    link: Option<String>,
}
#[derive(Clone, Debug)]
enum Block {
    Paragraph(Vec<Span>),
    Heading(u32, Vec<Span>),
    Code {
        language: String,
        body: String,
    },
    Quote(Option<BlockQuoteKind>, Vec<Block>),
    List {
        start: Option<u64>,
        items: Vec<ListItem>,
    },
    Table {
        align: Vec<Alignment>,
        head: Vec<Vec<Span>>,
        rows: Vec<Vec<Vec<Span>>>,
    },
    Task(bool),
    Rule,
}
#[derive(Clone, Debug)]
struct ListItem {
    task: Option<bool>,
    blocks: Vec<Block>,
}

fn parse(source: &str) -> Vec<Block> {
    let options = Options::ENABLE_STRIKETHROUGH
        | Options::ENABLE_TABLES
        | Options::ENABLE_TASKLISTS
        | Options::ENABLE_MATH
        | Options::ENABLE_GFM;
    parse_blocks(
        &mut Parser::new_ext(source.trim_start_matches('\u{feff}'), options)
            .collect::<VecDeque<_>>(),
        None,
        0,
    )
}
fn parse_blocks(
    events: &mut VecDeque<Event<'_>>,
    stop: Option<TagEnd>,
    depth: usize,
) -> Vec<Block> {
    let mut blocks = Vec::new();
    while let Some(event) = events.pop_front() {
        if let Event::End(end) = event
            && Some(end) == stop
        {
            break;
        }
        match event {
            Event::Start(Tag::Paragraph) => {
                if let Some(Event::TaskListMarker(done)) = events.front() {
                    let done = *done;
                    events.pop_front();
                    blocks.push(Block::Task(done));
                }
                let spans = inlines(events, Some(TagEnd::Paragraph));
                if !spans.is_empty() {
                    blocks.push(Block::Paragraph(spans));
                }
            }
            Event::Start(Tag::Heading { level, .. }) => blocks.push(Block::Heading(
                level as u32,
                inlines(events, Some(TagEnd::Heading(level))),
            )),
            Event::Start(Tag::CodeBlock(kind)) => {
                let language = match kind {
                    CodeBlockKind::Indented => String::new(),
                    CodeBlockKind::Fenced(info) => {
                        info.split_whitespace().next().unwrap_or("").to_owned()
                    }
                };
                let mut body = String::new();
                while let Some(event) = events.pop_front() {
                    match event {
                        Event::End(TagEnd::CodeBlock) => break,
                        Event::Text(text)
                        | Event::Code(text)
                        | Event::Html(text)
                        | Event::InlineHtml(text) => body.push_str(&text),
                        Event::SoftBreak | Event::HardBreak => body.push('\n'),
                        _ => {}
                    }
                }
                blocks.push(Block::Code { language, body });
            }
            Event::Start(Tag::BlockQuote(kind)) => {
                if depth < 24 {
                    blocks.push(Block::Quote(
                        kind,
                        parse_blocks(events, Some(TagEnd::BlockQuote(kind)), depth + 1),
                    ));
                } else {
                    blocks.extend(parse_flat(events, TagEnd::BlockQuote(kind)));
                }
            }
            Event::Start(Tag::List(start)) => {
                if depth >= 24 {
                    blocks.extend(parse_flat(events, TagEnd::List(start.is_some())));
                    continue;
                }
                let mut items = Vec::new();
                while let Some(event) = events.pop_front() {
                    match event {
                        Event::End(TagEnd::List(_)) => break,
                        Event::Start(Tag::Item) => {
                            let mut body = parse_blocks(events, Some(TagEnd::Item), depth + 1);
                            let task = body.iter().find_map(|block| {
                                if let Block::Task(done) = block {
                                    Some(*done)
                                } else {
                                    None
                                }
                            });
                            body.retain(|block| !matches!(block, Block::Task(_)));
                            items.push(ListItem { task, blocks: body });
                        }
                        _ => {}
                    }
                }
                blocks.push(Block::List { start, items });
            }
            Event::Start(Tag::Table(align)) => blocks.push(parse_table(events, align)),
            Event::Start(Tag::HtmlBlock) => {
                let mut text = String::new();
                while let Some(event) = events.pop_front() {
                    match event {
                        Event::End(TagEnd::HtmlBlock) => break,
                        Event::Html(html) | Event::Text(html) | Event::InlineHtml(html) => {
                            text.push_str(&html)
                        }
                        _ => {}
                    }
                }
                blocks.push(Block::Paragraph(vec![Span {
                    text,
                    ..Default::default()
                }]));
            }
            Event::TaskListMarker(done) => blocks.push(Block::Task(done)),
            Event::Rule => blocks.push(Block::Rule),
            Event::Text(_)
            | Event::Code(_)
            | Event::InlineHtml(_)
            | Event::Html(_)
            | Event::Start(
                Tag::Strong
                | Tag::Emphasis
                | Tag::Strikethrough
                | Tag::Link { .. }
                | Tag::Image { .. },
            ) => {
                events.push_front(event);
                blocks.push(Block::Paragraph(inlines(events, None)));
            }
            Event::DisplayMath(body) => blocks.push(Block::Code {
                language: "math".into(),
                body: body.to_string(),
            }),
            _ => {}
        }
    }
    blocks
}
fn parse_flat(events: &mut VecDeque<Event<'_>>, stop: TagEnd) -> Vec<Block> {
    let mut depth = 1usize;
    let mut text = String::new();
    while let Some(event) = events.pop_front() {
        match event {
            Event::Start(ref tag) if tag.to_end() == stop => depth += 1,
            Event::End(end) if end == stop => {
                depth -= 1;
                if depth == 0 {
                    break;
                }
            }
            Event::Text(value)
            | Event::Code(value)
            | Event::Html(value)
            | Event::InlineHtml(value) => text.push_str(&value),
            Event::SoftBreak | Event::HardBreak | Event::End(TagEnd::Paragraph | TagEnd::Item) => {
                text.push('\n')
            }
            _ => {}
        }
    }
    vec![Block::Paragraph(vec![Span {
        text,
        ..Default::default()
    }])]
}
fn inlines(events: &mut VecDeque<Event<'_>>, stop: Option<TagEnd>) -> Vec<Span> {
    let mut spans = Vec::new();
    let (mut bold, mut italic, mut strike) = (0usize, 0usize, 0usize);
    let mut links: Vec<Option<String>> = Vec::new();
    while let Some(event) = events.pop_front() {
        if let Event::End(end) = event {
            if Some(end) == stop {
                break;
            }
            if stop.is_none()
                && !matches!(
                    end,
                    TagEnd::Strong
                        | TagEnd::Emphasis
                        | TagEnd::Strikethrough
                        | TagEnd::Link
                        | TagEnd::Image
                )
            {
                events.push_front(Event::End(end));
                break;
            }
        }
        let mut span = Span {
            bold: bold > 0,
            italic: italic > 0,
            strike: strike > 0,
            link: links.last().cloned().flatten(),
            ..Default::default()
        };
        match event {
            Event::Start(Tag::Strong) => bold += 1,
            Event::End(TagEnd::Strong) => bold = bold.saturating_sub(1),
            Event::Start(Tag::Emphasis) => italic += 1,
            Event::End(TagEnd::Emphasis) => italic = italic.saturating_sub(1),
            Event::Start(Tag::Strikethrough) => strike += 1,
            Event::End(TagEnd::Strikethrough) => strike = strike.saturating_sub(1),
            Event::Start(Tag::Link { dest_url, .. } | Tag::Image { dest_url, .. }) => {
                links.push(safe_link(&dest_url).then(|| dest_url.to_string()))
            }
            Event::End(TagEnd::Link | TagEnd::Image) => {
                links.pop();
            }
            Event::Text(text) | Event::Html(text) | Event::InlineHtml(text) => {
                span.text = text.to_string();
                append_span(&mut spans, span);
            }
            Event::Code(text) => {
                span.text = text.to_string();
                span.code = true;
                append_span(&mut spans, span);
            }
            Event::SoftBreak => {
                span.text = " ".into();
                append_span(&mut spans, span);
            }
            Event::HardBreak => {
                span.text = "\n".into();
                append_span(&mut spans, span);
            }
            Event::InlineMath(text) => {
                span.text = scoria::tex::render_unicode(&text);
                append_span(&mut spans, span);
            }
            Event::FootnoteReference(text) => {
                span.text = format!("[{text}]");
                append_span(&mut spans, span);
            }
            Event::TaskListMarker(done) => {
                events.push_front(Event::TaskListMarker(done));
                break;
            }
            Event::Start(_) | Event::Rule | Event::DisplayMath(_) => {
                events.push_front(event);
                break;
            }
            _ => {}
        }
    }
    spans
}
fn append_span(spans: &mut Vec<Span>, span: Span) {
    if span.text.is_empty() {
        return;
    }
    if let Some(last) = spans.last_mut()
        && last.bold == span.bold
        && last.italic == span.italic
        && last.strike == span.strike
        && last.code == span.code
        && last.link == span.link
    {
        last.text.push_str(&span.text);
        return;
    }
    spans.push(span);
}
fn parse_table(events: &mut VecDeque<Event<'_>>, align: Vec<Alignment>) -> Block {
    let (mut head, mut rows, mut row) = (Vec::new(), Vec::new(), Vec::new());
    let mut heading = false;
    while let Some(event) = events.pop_front() {
        match event {
            Event::End(TagEnd::Table) => break,
            Event::Start(Tag::TableHead) => heading = true,
            Event::End(TagEnd::TableHead) => heading = false,
            Event::Start(Tag::TableCell) => {
                let cell = inlines(events, Some(TagEnd::TableCell));
                if heading {
                    head.push(cell);
                } else {
                    row.push(cell);
                }
            }
            Event::End(TagEnd::TableRow) => rows.push(std::mem::take(&mut row)),
            _ => {}
        }
    }
    Block::Table { align, head, rows }
}
fn safe_link(url: &str) -> bool {
    if url.chars().any(|c| c.is_control()) {
        return false;
    }
    let Ok(parsed) = reqwest::Url::parse(url) else {
        return false;
    };
    matches!(parsed.scheme(), "http" | "https") && parsed.host_str().is_some()
        || parsed.scheme() == "mailto" && !parsed.path().is_empty()
}

#[derive(Clone, Copy)]
struct Paint {
    zoom: f32,
    palette: Palette,
    tone: u32,
    heading_tones: [u32; 7],
    user: bool,
    message: bool,
}
fn tint(color: u32, alpha: u8) -> Rgba {
    rgba((color << 8) | u32::from(alpha))
}
fn light(palette: Palette) -> bool {
    ((palette.surface >> 16) & 255) + ((palette.surface >> 8) & 255) + (palette.surface & 255) > 500
}
fn tones(palette: Palette) -> [u32; 7] {
    if light(palette) {
        [
            0x8054e2, 0x009280, 0x246ee2, 0xd8307c, 0xde9c00, 0xe66a14, 0x1e9646,
        ]
    } else {
        [
            0xbea0ff, 0x48dec8, 0x70acff, 0xff86c0, 0xffd460, 0xffa262, 0x80da86,
        ]
    }
}
fn message_tones(source: &str, palette: Palette) -> [u32; 7] {
    // StreamView.render seeds the restored message's palette from UTF-16 source units.
    let mut seed = 2166136261u32;
    for unit in source.encode_utf16().step_by(5) {
        seed = (seed ^ u32::from(unit)).wrapping_mul(16777619);
    }
    let mut order = tones(palette);
    for i in (1..order.len()).rev() {
        seed = (seed ^ (seed >> 15)).wrapping_mul(2246822507)
            ^ (seed ^ (seed >> 13)).wrapping_mul(3266489909);
        seed ^= seed >> 16;
        let j = ((u64::from(seed) * (i as u64 + 1)) >> 32) as usize;
        order.swap(i, j);
    }
    order
}
fn inline_element(spans: &[Span], paint: Paint, id: String, completed: bool) -> AnyElement {
    let mut text = String::new();
    let mut highlights = Vec::new();
    let mut fonts = Vec::new();
    let mut links = Vec::new();
    let foreground = if paint.user {
        paint.palette.on_accent
    } else {
        paint.palette.text
    };
    for span in spans {
        let range = text.len()..text.len() + span.text.len();
        text.push_str(&span.text);
        let color = if completed || span.strike {
            paint.palette.muted
        } else if span.link.is_some() {
            if paint.user {
                foreground
            } else if light(paint.palette) {
                0x246ee2
            } else {
                0x70acff
            }
        } else {
            foreground
        };
        highlights.push((
            range.clone(),
            HighlightStyle {
                color: Some(rgb(color).into()),
                font_weight: span.bold.then_some(FontWeight::EXTRA_BOLD),
                font_style: span.italic.then_some(FontStyle::Italic),
                background_color: span.code.then_some(tint(foreground, 20).into()),
                underline: span.link.as_ref().map(|_| UnderlineStyle {
                    thickness: px(paint.zoom),
                    color: Some(tint(color, 100).into()),
                    wavy: false,
                }),
                strikethrough: (span.strike || completed).then_some(StrikethroughStyle {
                    thickness: px(paint.zoom),
                    color: Some(tint(foreground, 100).into()),
                }),
                ..Default::default()
            },
        ));
        if span.code {
            fonts.push((range.clone(), SharedString::from("DejaVu Sans Mono")));
        }
        if let Some(url) = &span.link {
            links.push((range, url.clone()));
        }
    }
    let styled = StyledText::new(text)
        .with_highlights(highlights)
        .with_font_family_overrides(fonts);
    if links.is_empty() {
        styled.into_any_element()
    } else {
        let ranges: Vec<Range<usize>> = links.iter().map(|(range, _)| range.clone()).collect();
        InteractiveText::new(id, styled)
            .on_click(ranges, move |index, _, cx| {
                if let Some((_, url)) = links.get(index)
                    && safe_link(url)
                {
                    cx.open_url(url);
                }
            })
            .into_any_element()
    }
}
#[allow(clippy::too_many_arguments)]
fn rich_deck_card(
    id: String,
    label: &str,
    clipboard: String,
    svg: String,
    width: f32,
    height: f32,
    active_idx: usize,
    total_slides: usize,
    paint: Paint,
) -> AnyElement {
    let w = (width.max(40.) * paint.zoom).ceil();
    let h = (height.max(24.) * paint.zoom).ceil();
    let zoom = paint.zoom;
    let prev_id = id.clone();
    let next_id = id.clone();
    div()
        .rounded(design(14.))
        .border(design(1.))
        .border_color(rgb(paint.palette.border))
        .bg(rgb(paint.palette.raised))
        .overflow_hidden()
        .child(
            div()
                .flex()
                .items_center()
                .justify_between()
                .h(design(34.))
                .pl(design(14.))
                .pr(design(6.))
                .text_size(design(12.5))
                .font_weight(FontWeight::BOLD)
                .text_color(rgb(paint.palette.muted))
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap(design(8.))
                        .child(div().size(design(7.)).rounded_full().bg(rgb(paint.tone)))
                        .child(format!("{label} · {}/{total_slides}", active_idx + 1)),
                )
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap(design(4.))
                        .child(
                            div()
                                .id(format!("{id}-prev"))
                                .px(design(8.))
                                .h(design(24.))
                                .flex()
                                .items_center()
                                .rounded(design(8.))
                                .cursor_pointer()
                                .child(
                                    gpui::svg()
                                        .path("photo-previous.svg")
                                        .size(design(13.))
                                        .text_color(rgb(paint.palette.muted)),
                                )
                                .on_click(move |_, window, _| {
                                    step_slide_index(&prev_id, -1, total_slides);
                                    window.refresh();
                                }),
                        )
                        .child(
                            div()
                                .id(format!("{id}-next"))
                                .px(design(8.))
                                .h(design(24.))
                                .flex()
                                .items_center()
                                .rounded(design(8.))
                                .cursor_pointer()
                                .child(
                                    gpui::svg()
                                        .path("photo-next.svg")
                                        .size(design(13.))
                                        .text_color(rgb(paint.palette.muted)),
                                )
                                .on_click(move |_, window, _| {
                                    step_slide_index(&next_id, 1, total_slides);
                                    window.refresh();
                                }),
                        )
                        .child(
                            div()
                                .id(format!("{id}-copy"))
                                .px(design(8.))
                                .h(design(24.))
                                .flex()
                                .items_center()
                                .rounded(design(8.))
                                .cursor_pointer()
                                .child(
                                    gpui::svg()
                                        .path("copy.svg")
                                        .size(design(14.))
                                        .text_color(rgb(paint.palette.muted)),
                                )
                                .on_click(move |_, _, cx| {
                                    cx.write_to_clipboard(ClipboardItem::new_string(
                                        clipboard.clone(),
                                    ))
                                }),
                        ),
                ),
        )
        .child(
            div()
                .id(format!("{id}-svg-scroll"))
                .overflow_x_scroll()
                .p(design(12.))
                .child(
                    gpui::canvas(
                        move |_, _, cx| {
                            cx.svg_renderer()
                                .render_single_frame(svg.as_bytes(), zoom)
                                .ok()
                        },
                        move |bounds, image, window, _| {
                            if let Some(image) = image {
                                let _ = window.paint_image(
                                    bounds,
                                    bounds,
                                    gpui::Corners::default(),
                                    image,
                                    0,
                                    false,
                                );
                            }
                        },
                    )
                    .w(px(w))
                    .h(px(h)),
                ),
        )
        .into_any_element()
}

fn rich_file_tree_card(
    id: String,
    spec: &scoria::diagram_blocks::FilesSpec,
    paint: Paint,
) -> AnyElement {
    let base_path = std::path::PathBuf::from(&spec.path);
    div()
        .rounded(design(14.))
        .border(design(1.))
        .border_color(rgb(paint.palette.border))
        .bg(rgb(paint.palette.raised))
        .overflow_hidden()
        .child(
            div()
                .flex()
                .items_center()
                .justify_between()
                .h(design(38.))
                .px(design(14.))
                .border_b(design(1.))
                .border_color(rgb(paint.palette.border))
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap(design(8.))
                        .child(
                            gpui::svg()
                                .path("approval-folder.svg")
                                .size(design(14.))
                                .text_color(rgb(paint.tone)),
                        )
                        .child(
                            div()
                                .text_size(design(12.5))
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(rgb(paint.palette.text))
                                .child(if spec.title.is_empty() {
                                    "Files".to_owned()
                                } else {
                                    spec.title.clone()
                                }),
                        ),
                )
                .when(!spec.path.is_empty(), |s| {
                    s.child(
                        div()
                            .text_size(design(11.5))
                            .text_color(rgb(paint.palette.muted))
                            .child(spec.path.clone()),
                    )
                }),
        )
        .child(
            div()
                .p(design(10.))
                .flex()
                .flex_col()
                .gap(design(2.))
                .children(spec.entries.iter().enumerate().map(|(idx, entry)| {
                    let full = if spec.path.is_empty() {
                        std::path::PathBuf::from(&entry.name)
                    } else {
                        base_path.join(entry.name.trim_start_matches('/'))
                    };
                    let open_p = full.clone();
                    let copy_p = full.to_string_lossy().into_owned();
                    let term_p = if entry.is_dir {
                        full
                    } else {
                        full.parent()
                            .map(std::path::Path::to_path_buf)
                            .unwrap_or(full)
                    };
                    div()
                        .id(SharedString::from(format!("{id}-file-{idx}")))
                        .h(design(30.))
                        .pl(design(8. + (entry.depth as f32 * 14.)))
                        .pr(design(8.))
                        .rounded(design(8.))
                        .flex()
                        .items_center()
                        .justify_between()
                        .gap(design(8.))
                        .hover(|s| s.bg(rgb(paint.palette.surface)))
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .gap(design(8.))
                                .min_w_0()
                                .flex_1()
                                .child(
                                    gpui::svg()
                                        .path(if entry.is_dir {
                                            "approval-folder.svg"
                                        } else {
                                            "approval-file.svg"
                                        })
                                        .size(design(14.))
                                        .text_color(rgb(if entry.is_dir {
                                            paint.tone
                                        } else {
                                            paint.palette.muted
                                        })),
                                )
                                .child(
                                    div()
                                        .text_size(design(13.))
                                        .text_color(rgb(paint.palette.text))
                                        .child(entry.name.clone()),
                                )
                                .when(!entry.meta.is_empty(), |s| {
                                    s.child(
                                        div()
                                            .text_size(design(11.5))
                                            .text_color(rgb(paint.palette.muted))
                                            .child(entry.meta.clone()),
                                    )
                                }),
                        )
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .gap(design(4.))
                                .child(
                                    div()
                                        .id(SharedString::from(format!("{id}-open-{idx}")))
                                        .size(design(22.))
                                        .rounded(design(6.))
                                        .flex()
                                        .items_center()
                                        .justify_center()
                                        .cursor_pointer()
                                        .hover(|s| s.bg(rgb(paint.palette.raised)))
                                        .child(
                                            gpui::svg()
                                                .path("approval-file.svg")
                                                .size(design(12.))
                                                .text_color(rgb(paint.palette.muted)),
                                        )
                                        .on_click(move |_, _, cx| cx.open_with_system(&open_p)),
                                )
                                .child(
                                    div()
                                        .id(SharedString::from(format!("{id}-copy-{idx}")))
                                        .size(design(22.))
                                        .rounded(design(6.))
                                        .flex()
                                        .items_center()
                                        .justify_center()
                                        .cursor_pointer()
                                        .hover(|s| s.bg(rgb(paint.palette.raised)))
                                        .child(
                                            gpui::svg()
                                                .path("copy.svg")
                                                .size(design(12.))
                                                .text_color(rgb(paint.palette.muted)),
                                        )
                                        .on_click(move |_, _, cx| {
                                            cx.write_to_clipboard(ClipboardItem::new_string(
                                                copy_p.clone(),
                                            ))
                                        }),
                                )
                                .child(
                                    div()
                                        .id(SharedString::from(format!("{id}-term-{idx}")))
                                        .size(design(22.))
                                        .rounded(design(6.))
                                        .flex()
                                        .items_center()
                                        .justify_center()
                                        .cursor_pointer()
                                        .hover(|s| s.bg(rgb(paint.palette.raised)))
                                        .child(
                                            gpui::svg()
                                                .path("approval-terminal.svg")
                                                .size(design(12.))
                                                .text_color(rgb(paint.palette.muted)),
                                        )
                                        .on_click(move |_, _, cx| {
                                            let _ = cx;
                                            #[cfg(target_os = "linux")]
                                            let _ =
                                                std::process::Command::new("x-terminal-emulator")
                                                    .current_dir(&term_p)
                                                    .spawn()
                                                    .or_else(|_| {
                                                        std::process::Command::new("xdg-open")
                                                            .arg(&term_p)
                                                            .spawn()
                                                    });
                                            #[cfg(not(target_os = "linux"))]
                                            cx.open_with_system(&term_p);
                                        }),
                                ),
                        )
                        .into_any_element()
                })),
        )
        .into_any_element()
}

fn rich_svg_card(
    id: String,
    label: &str,
    clipboard: String,
    svg: String,
    width: f32,
    height: f32,
    paint: Paint,
) -> AnyElement {
    let w = (width.max(40.) * paint.zoom).ceil();
    let h = (height.max(24.) * paint.zoom).ceil();
    let zoom = paint.zoom;
    div()
        .rounded(design(14.))
        .border(design(1.))
        .border_color(rgb(paint.palette.border))
        .bg(rgb(paint.palette.raised))
        .overflow_hidden()
        .child(
            div()
                .flex()
                .items_center()
                .justify_between()
                .h(design(34.))
                .pl(design(14.))
                .pr(design(6.))
                .text_size(design(12.5))
                .font_weight(FontWeight::BOLD)
                .text_color(rgb(paint.palette.muted))
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap(design(8.))
                        .child(div().size(design(7.)).rounded_full().bg(rgb(paint.tone)))
                        .child(label.to_owned()),
                )
                .child(
                    div()
                        .id(format!("{id}-copy"))
                        .px(design(8.))
                        .h(design(24.))
                        .flex()
                        .items_center()
                        .rounded(design(8.))
                        .cursor_pointer()
                        .hover(|style| {
                            style
                                .bg(rgb(paint.palette.surface))
                                .text_color(rgb(paint.palette.text))
                        })
                        .child(
                            gpui::svg()
                                .path("copy.svg")
                                .size(design(14.))
                                .text_color(rgb(paint.palette.muted)),
                        )
                        .on_click(move |_, _, cx| {
                            cx.write_to_clipboard(ClipboardItem::new_string(clipboard.clone()))
                        }),
                ),
        )
        .child(
            div()
                .id(format!("{id}-svg-scroll"))
                .overflow_x_scroll()
                .p(design(12.))
                .child(
                    gpui::canvas(
                        move |_, _, cx| {
                            cx.svg_renderer()
                                .render_single_frame(svg.as_bytes(), zoom)
                                .ok()
                        },
                        move |bounds, image, window, _| {
                            if let Some(image) = image {
                                let _ = window.paint_image(
                                    bounds,
                                    bounds,
                                    gpui::Corners::default(),
                                    image,
                                    0,
                                    false,
                                );
                            }
                        },
                    )
                    .w(px(w))
                    .h(px(h)),
                ),
        )
        .into_any_element()
}

fn render_blocks(
    blocks: &[Block],
    mut paint: Paint,
    prefix: &str,
    depth: usize,
    completed: bool,
) -> AnyElement {
    let mut heading = 0usize;
    let mut elements = Vec::new();
    for (index, block) in blocks.iter().enumerate() {
        let id = format!("{prefix}-{index}");
        let element = match block {
            Block::Paragraph(spans) => div()
                .min_w_0()
                .text_size(design(if paint.message { 16. } else { 15. }))
                .line_height(design(if paint.message { 26.4 } else { 25. }))
                .child(inline_element(spans, paint, id, completed))
                .into_any_element(),
            Block::Heading(level, spans) => {
                if depth == 0 {
                    paint.tone = paint.heading_tones[heading % 7];
                    heading += 1;
                }
                let tone = if paint.user {
                    paint.palette.on_accent
                } else {
                    paint.tone
                };
                let size = match level {
                    1 => 22.5,
                    2 => 19.5,
                    3 => 17.1,
                    _ => 15.3,
                };
                let size = if paint.message {
                    size * 16. / 15.
                } else {
                    size
                };
                let mut own = paint;
                own.palette.text = tone;
                own.palette.on_accent = tone;
                div()
                    .flex()
                    .when(index > 0, |s| {
                        s.mt(design(if *level <= 3 { 14. } else { 8. }))
                    })
                    .child(
                        div()
                            .max_w_full()
                            .px(design(size * 0.42))
                            .py(design(size * 0.09))
                            .rounded(design(size * 0.34))
                            .bg(tint(tone, 38))
                            .text_color(rgb(tone))
                            .font_weight(FontWeight::EXTRA_BOLD)
                            .text_size(design(size))
                            .line_height(design(size * 1.32))
                            .child(inline_element(spans, own, id, completed)),
                    )
                    .into_any_element()
            }
            Block::Code { language, body } => {
                let lower_lang = language.to_ascii_lowercase();
                if matches!(lower_lang.as_str(), "math" | "latex" | "tex") {
                    let (svg, w, h) = scoria::tex::render_svg(body, true, paint.palette.text, 16.);
                    rich_svg_card(id, "math", body.clone(), svg, w, h, paint)
                } else if let Some(rich) =
                    scoria::diagram_blocks::parse_fenced_block(language, body)
                {
                    let block_theme = scoria::diagram_blocks::BlockTheme {
                        raised: paint.palette.raised,
                        surface: paint.palette.surface,
                        border: paint.palette.border,
                        text: paint.palette.text,
                        muted: paint.palette.muted,
                        accent: paint.tone,
                        light: light(paint.palette),
                    };
                    let slide_count = match &rich {
                        scoria::diagram_blocks::RichBlock::PitchDeck(deck) => deck.slides.len(),
                        _ => 0,
                    };
                    let active_idx = if slide_count > 0 {
                        get_slide_index(&id).min(slide_count.saturating_sub(1))
                    } else {
                        0
                    };
                    let (svg, w, h) = rich.render_svg(active_idx, &block_theme);
                    let label = if language.is_empty() {
                        "diagram"
                    } else {
                        language.as_str()
                    };
                    if let scoria::diagram_blocks::RichBlock::FileTree(fspec) = &rich {
                        rich_file_tree_card(id, fspec, paint)
                    } else if slide_count > 1 {
                        rich_deck_card(
                            id,
                            label,
                            body.clone(),
                            svg,
                            w,
                            h,
                            active_idx,
                            slide_count,
                            paint,
                        )
                    } else {
                        rich_svg_card(id, label, body.clone(), svg, w, h, paint)
                    }
                } else {
                    let clipboard = body.clone();
                    div()
                        .rounded(design(14.))
                        .border(design(1.))
                        .border_color(rgb(paint.palette.border))
                        .bg(rgb(paint.palette.raised))
                        .overflow_hidden()
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .justify_between()
                                .h(design(38.))
                                .pl(design(14.))
                                .pr(design(6.))
                                .text_size(design(12.5))
                                .font_weight(FontWeight::BOLD)
                                .text_color(rgb(paint.palette.muted))
                                .child(
                                    div()
                                        .flex()
                                        .items_center()
                                        .gap(design(8.))
                                        .child(
                                            div()
                                                .size(design(7.))
                                                .rounded_full()
                                                .bg(rgb(paint.tone)),
                                        )
                                        .child(if language.is_empty() {
                                            "code".to_owned()
                                        } else {
                                            language.clone()
                                        }),
                                )
                                .child(
                                    div()
                                        .id(format!("{id}-copy"))
                                        .px(design(8.))
                                        .h(design(28.))
                                        .flex()
                                        .items_center()
                                        .rounded(design(8.))
                                        .cursor_pointer()
                                        .hover(|style| {
                                            style
                                                .bg(rgb(paint.palette.surface))
                                                .text_color(rgb(paint.palette.text))
                                        })
                                        .child(
                                            gpui::svg()
                                                .path("copy.svg")
                                                .size(design(14.))
                                                .text_color(rgb(paint.palette.muted)),
                                        )
                                        .on_click(move |_, _, cx| {
                                            cx.write_to_clipboard(ClipboardItem::new_string(
                                                clipboard.clone(),
                                            ))
                                        }),
                                ),
                        )
                        .child(
                            div()
                                .id(format!("{id}-scroll"))
                                .overflow_x_scroll()
                                .px(design(16.))
                                .pb(design(14.))
                                .font_family("DejaVu Sans Mono")
                                .when(paint.message, |s| s.font_weight(FontWeight::NORMAL))
                                .text_size(design(13.5))
                                .line_height(design(21.6))
                                .text_color(rgb(paint.palette.text))
                                .whitespace_nowrap()
                                .child(code_text(body, language, paint.palette)),
                        )
                        .into_any_element()
                }
            }
            Block::Quote(kind, children) => {
                let (title, tone_index) = match kind {
                    Some(BlockQuoteKind::Note) => ("NOTE", 2),
                    Some(BlockQuoteKind::Tip) => ("TIP", 6),
                    Some(BlockQuoteKind::Important) => ("IMPORTANT", 0),
                    Some(BlockQuoteKind::Warning) => ("WARNING", 4),
                    Some(BlockQuoteKind::Caution) => ("CAUTION", 3),
                    None => ("", 0),
                };
                let tone = if kind.is_some() {
                    tones(paint.palette)[tone_index]
                } else {
                    paint.tone
                };
                div()
                    .rounded(design(14.))
                    .bg(tint(tone, 18))
                    .px(design(16.))
                    .py(design(10.))
                    .border_l(design(3.))
                    .border_color(rgb(tone))
                    .flex()
                    .flex_col()
                    .gap(design(8.))
                    .when(!title.is_empty(), |s| {
                        s.child(
                            div()
                                .text_size(design(12.5))
                                .font_weight(FontWeight::EXTRA_BOLD)
                                .text_color(rgb(tone))
                                .child(title),
                        )
                    })
                    .child(render_blocks(
                        children,
                        Paint { tone, ..paint },
                        &id,
                        depth + 1,
                        completed,
                    ))
                    .into_any_element()
            }
            Block::List { start, items } => {
                let mut rows = Vec::new();
                for (n, item) in items.iter().enumerate() {
                    let marker = if let Some(checked) = item.task {
                        div()
                            .size(design(16.))
                            .mt(design(4.))
                            .rounded(design(5.))
                            .border(design(1.5))
                            .border_color(rgb(paint.tone))
                            .when(checked, |s| s.bg(rgb(paint.tone)))
                            .flex()
                            .items_center()
                            .justify_center()
                            .text_size(design(12.))
                            .font_weight(FontWeight::BOLD)
                            .text_color(rgb(paint.palette.surface))
                            .when(checked, |s| {
                                s.child(
                                    gpui::svg()
                                        .path("check.svg")
                                        .size(design(11.))
                                        .text_color(rgb(paint.palette.surface)),
                                )
                            })
                            .into_any_element()
                    } else if let Some(start) = start {
                        div()
                            .min_w(design(21.))
                            .h(design(20.))
                            .mt(design(2.5))
                            .px(design(5.))
                            .rounded(design(7.))
                            .bg(tint(paint.tone, 38))
                            .text_color(rgb(paint.tone))
                            .text_size(design(11.5))
                            .font_weight(FontWeight::EXTRA_BOLD)
                            .flex()
                            .items_center()
                            .justify_center()
                            .child(start.saturating_add(n as u64).to_string())
                            .into_any_element()
                    } else {
                        div()
                            .size(design(6.))
                            .mt(design(9.5))
                            .rounded_full()
                            .when(depth == 0, |s| s.bg(rgb(paint.tone)))
                            .when(depth > 0, |s| {
                                s.border(design(1.5)).border_color(rgb(paint.tone))
                            })
                            .into_any_element()
                    };
                    rows.push(
                        div()
                            .flex()
                            .gap(design(10.))
                            .child(
                                div()
                                    .w(design(if start.is_some() { 22. } else { 16. }))
                                    .flex_shrink_0()
                                    .child(marker),
                            )
                            .child(div().flex_1().min_w_0().child(render_blocks(
                                &item.blocks,
                                paint,
                                &format!("{id}-item-{n}"),
                                depth + 1,
                                item.task == Some(true),
                            )))
                            .into_any_element(),
                    );
                }
                div()
                    .flex()
                    .flex_col()
                    .gap(design(6.))
                    .children(rows)
                    .into_any_element()
            }
            Block::Table { align, head, rows } => render_table(align, head, rows, paint, &id),
            Block::Task(_) => div().into_any_element(),
            Block::Rule => div().h(design(12.)).into_any_element(),
        };
        elements.push(element);
    }
    div()
        .min_w_0()
        .flex()
        .flex_col()
        .gap(design(if depth == 0 { 14. } else { 6. }))
        .children(elements)
        .into_any_element()
}
fn render_table(
    align: &[Alignment],
    head: &[Vec<Span>],
    rows: &[Vec<Vec<Span>>],
    paint: Paint,
    id: &str,
) -> AnyElement {
    let columns = head.len().max(align.len());
    let widths: Vec<_> = (0..columns)
        .map(|col| {
            let chars = std::iter::once(head.get(col))
                .chain(rows.iter().map(|row| row.get(col)))
                .flatten()
                .map(|spans| {
                    spans
                        .iter()
                        .map(|span| span.text.chars().count())
                        .sum::<usize>()
                })
                .max()
                .unwrap_or(0);
            (chars as f32 * 7. + 32.).clamp(90., 240.)
        })
        .collect();
    let minimum = widths.iter().sum::<f32>();
    let mut rendered = Vec::new();
    for (row_index, cells) in std::iter::once(head)
        .chain(rows.iter().map(Vec::as_slice))
        .enumerate()
    {
        let header = row_index == 0;
        let children = (0..columns)
            .map(|col| {
                let spans = cells.get(col).map(Vec::as_slice).unwrap_or(&[]);
                let mut own = paint;
                if header {
                    own.palette.text = paint.palette.muted;
                }
                div()
                    .min_w(design(widths[col]))
                    .w(design(widths[col]))
                    .flex_1()
                    .px(design(16.))
                    .pt(design(if header { 2. } else { 12. }))
                    .pb(design(if header { 10. } else { 12. }))
                    .text_size(design(if header { 12.5 } else { 14.5 }))
                    .line_height(design(if header { 19. } else { 21.75 }))
                    .when(header || col == 0, |s| s.font_weight(FontWeight::BOLD))
                    .when(align.get(col) == Some(&Alignment::Center), |s| {
                        s.text_center()
                    })
                    .when(align.get(col) == Some(&Alignment::Right), |s| {
                        s.text_right()
                    })
                    .child(inline_element(
                        spans,
                        own,
                        format!("{id}-{row_index}-{col}"),
                        false,
                    ))
                    .into_any_element()
            })
            .collect::<Vec<_>>();
        rendered.push(
            div()
                .min_w(design(minimum))
                .w_full()
                .flex()
                .border_b(design(1.))
                .border_color(tint(paint.palette.text, if header { 31 } else { 14 }))
                .children(children)
                .into_any_element(),
        );
    }
    div()
        .id(format!("{id}-table"))
        .overflow_x_scroll()
        .children(rendered)
        .into_any_element()
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Syntax {
    Keyword,
    String,
    Number,
    Comment,
    Function,
    Type,
    Property,
    Inserted,
    Deleted,
}
#[derive(Clone, Debug, PartialEq, Eq)]
struct SyntaxToken {
    range: Range<usize>,
    kind: Syntax,
}

// The lexical families and vocabulary are ported from src/blocks/highlight.js.
// Ranges index the unescaped UTF-8 source; there is no HTML or script interpretation.
const KEYWORDS: &str = "abstract and as assert async await break case catch class const constructor continue def default defer del delete do done elif else end enum esac except export extends extern fi final finally fn for foreach from func function get go goto if impl implements import in instanceof interface is lambda let loop match mod module mut namespace new nil not of operator or override package pass private protected pub public raise readonly ref require return select set static struct super switch then throw throws trait try type typeof unless unsafe until use using var virtual when where while with yield echo local begin rescue ensure self Self this true false True False None null undefined NULL nullptr void";
const SQL: &str = "select from where insert into update delete create alter drop table index view values set join left right inner outer full cross on group by order having limit offset as distinct union all and or not null is in exists like between case when then else end primary key foreign references default unique constraint returning with asc desc count sum avg min max";
const TYPES: &str = "int integer float double long short char byte bool boolean string str number bigint symbol object any unknown never usize isize u8 u16 u32 u64 u128 i8 i16 i32 i64 i128 f32 f64 uint list dict tuple set map vec option result";
fn contains_word(words: &str, value: &str) -> bool {
    words.split_ascii_whitespace().any(|word| word == value)
}
fn identifier(byte: u8) -> bool {
    byte.is_ascii_alphanumeric() || matches!(byte, b'_' | b'$')
}
fn identifier_start(byte: u8) -> bool {
    byte.is_ascii_alphabetic() || matches!(byte, b'_' | b'$')
}
fn word_boundary(bytes: &[u8], at: usize) -> bool {
    bytes
        .get(at)
        .is_none_or(|b| !b.is_ascii_alphanumeric() && *b != b'_')
}
fn quote_end(source: &str, at: usize) -> usize {
    let bytes = source.as_bytes();
    let quote = bytes[at];
    let mut end = at + 1;
    while end < bytes.len() {
        if bytes[end] == quote {
            return end + 1;
        }
        if quote != b'`' && bytes[end] == b'\n' {
            break;
        }
        if bytes[end] == b'\\' {
            if end + 1 < bytes.len() && (quote == b'`' || bytes[end + 1] != b'\n') {
                end += 1;
                end += source[end..].chars().next().map_or(0, char::len_utf8);
                continue;
            }
            break;
        }
        end += source[end..].chars().next().map_or(1, char::len_utf8);
    }
    end
}
fn number_end(source: &str, at: usize) -> Option<usize> {
    let bytes = source.as_bytes();
    if at > 0 && !word_boundary(bytes, at - 1) {
        return None;
    }
    let mut end = at;
    if bytes.get(at) == Some(&b'0') && matches!(bytes.get(at + 1), Some(b'x' | b'X')) {
        end += 2;
        let start = end;
        while bytes
            .get(end)
            .is_some_and(|b| b.is_ascii_hexdigit() || *b == b'_')
        {
            end += 1;
        }
        if end == start {
            return None;
        }
    } else if bytes.get(at) == Some(&b'0') && matches!(bytes.get(at + 1), Some(b'b' | b'B')) {
        end += 2;
        let start = end;
        while bytes
            .get(end)
            .is_some_and(|b| matches!(*b, b'0' | b'1' | b'_'))
        {
            end += 1;
        }
        if end == start {
            return None;
        }
    } else {
        while bytes
            .get(end)
            .is_some_and(|b| b.is_ascii_digit() || *b == b'_')
        {
            end += 1;
        }
        if bytes.get(end) == Some(&b'.') && bytes.get(end + 1).is_some_and(u8::is_ascii_digit) {
            end += 1;
            while bytes
                .get(end)
                .is_some_and(|b| b.is_ascii_digit() || *b == b'_')
            {
                end += 1;
            }
        }
        if matches!(bytes.get(end), Some(b'e' | b'E')) {
            let mut exponent = end + 1;
            if matches!(bytes.get(exponent), Some(b'+' | b'-')) {
                exponent += 1;
            }
            let first = exponent;
            while bytes.get(exponent).is_some_and(u8::is_ascii_digit) {
                exponent += 1;
            }
            if exponent > first {
                end = exponent;
            }
        }
    }
    (end > at && word_boundary(bytes, end)).then_some(end)
}
fn syntax_tokens(source: &str, language: &str) -> Vec<SyntaxToken> {
    let language = language.to_ascii_lowercase();
    if contains_word(
        "text txt plain plaintext md markdown log output csv",
        &language,
    ) || language.is_empty()
    {
        return Vec::new();
    }
    if matches!(language.as_str(), "diff" | "patch") {
        let mut offset = 0;
        return source
            .split_inclusive('\n')
            .filter_map(|line| {
                let start = offset;
                offset += line.len();
                let kind =
                    if line.starts_with("+++") || line.starts_with("---") || line.starts_with("@@")
                    {
                        Some(Syntax::Comment)
                    } else if line.starts_with('+') {
                        Some(Syntax::Inserted)
                    } else if line.starts_with('-') {
                        Some(Syntax::Deleted)
                    } else {
                        None
                    };
                kind.map(|kind| SyntaxToken {
                    range: start..offset - usize::from(line.ends_with('\n')),
                    kind,
                })
            })
            .collect();
    }
    if contains_word("html xml svg xhtml vue svelte astro plist", &language) {
        return markup_tokens(source);
    }
    let hash = contains_word(
        "py python rb ruby sh bash shell zsh fish console yaml yml toml r perl pl ps1 powershell pwsh dockerfile docker makefile make ini conf nginx elixir ex julia nim cmake coffee graphql gql tcl properties env gitignore",
        &language,
    );
    let dash = contains_word(
        "sql mysql postgres postgresql psql sqlite plsql lua haskell hs elm ada",
        &language,
    );
    let sql = dash && language != "lua";
    let bytes = source.as_bytes();
    let mut at = 0;
    let mut tokens = Vec::new();
    while at < bytes.len() {
        let tail = &source[at..];
        if hash && tail.starts_with('#')
            || dash && tail.starts_with("--")
            || !hash && !dash && tail.starts_with("//")
        {
            let end = tail.find('\n').map_or(bytes.len(), |n| at + n);
            tokens.push(SyntaxToken {
                range: at..end,
                kind: Syntax::Comment,
            });
            at = end;
            continue;
        }
        if !hash && tail.starts_with("/*") {
            let end = source[at + 2..]
                .find("*/")
                .map_or(bytes.len(), |n| at + n + 4);
            tokens.push(SyntaxToken {
                range: at..end,
                kind: Syntax::Comment,
            });
            at = end;
            continue;
        }
        if matches!(bytes[at], b'\'' | b'"' | b'`') {
            let end = quote_end(source, at);
            tokens.push(SyntaxToken {
                range: at..end,
                kind: Syntax::String,
            });
            at = end;
            continue;
        }
        if bytes[at].is_ascii_digit()
            && let Some(end) = number_end(source, at)
        {
            tokens.push(SyntaxToken {
                range: at..end,
                kind: Syntax::Number,
            });
            at = end;
            continue;
        }
        if identifier_start(bytes[at]) {
            let mut end = at + 1;
            while bytes.get(end).is_some_and(|b| identifier(*b)) {
                end += 1;
            }
            let word = &source[at..end];
            let lower = word.to_ascii_lowercase();
            let type_name = word.as_bytes()[0].is_ascii_uppercase()
                && word
                    .as_bytes()
                    .get(1)
                    .is_some_and(|b| b.is_ascii_lowercase() || b.is_ascii_digit());
            let kind = if contains_word(
                if sql { SQL } else { KEYWORDS },
                if sql { &lower } else { word },
            ) {
                Some(Syntax::Keyword)
            } else if contains_word(TYPES, &lower) || type_name {
                Some(Syntax::Type)
            } else if source[end..]
                .chars()
                .take(4)
                .collect::<String>()
                .trim_start()
                .starts_with('(')
            {
                Some(Syntax::Function)
            } else if at > 0 && matches!(bytes[at - 1], b'.' | b'@') {
                Some(Syntax::Property)
            } else {
                None
            };
            if let Some(kind) = kind {
                tokens.push(SyntaxToken {
                    range: at..end,
                    kind,
                });
            }
            at = end;
            continue;
        }
        at += source[at..].chars().next().map_or(1, char::len_utf8);
    }
    tokens
}
fn markup_tokens(source: &str) -> Vec<SyntaxToken> {
    let bytes = source.as_bytes();
    let mut at = 0;
    let mut tokens = Vec::new();
    while at < bytes.len() {
        if source[at..].starts_with("<!--") {
            let end = source[at + 4..]
                .find("-->")
                .map_or(bytes.len(), |n| at + n + 7);
            tokens.push(SyntaxToken {
                range: at..end,
                kind: Syntax::Comment,
            });
            at = end;
            continue;
        }
        if bytes[at] != b'<' {
            at += source[at..].chars().next().map_or(1, char::len_utf8);
            continue;
        }
        let mut name = at + 1;
        if bytes.get(name) == Some(&b'/') {
            name += 1;
        }
        if !bytes
            .get(name)
            .is_some_and(|b| b.is_ascii_alphabetic() || matches!(*b, b'!' | b'?'))
        {
            at += 1;
            continue;
        }
        let mut end = name;
        while bytes
            .get(end)
            .is_some_and(|b| !b.is_ascii_whitespace() && !matches!(*b, b'>' | b'/'))
        {
            end += 1;
        }
        tokens.push(SyntaxToken {
            range: name..end,
            kind: Syntax::Keyword,
        });
        at = end;
        while at < bytes.len() && bytes[at] != b'>' {
            if matches!(bytes[at], b'\'' | b'"') {
                let end = quote_end(source, at);
                tokens.push(SyntaxToken {
                    range: at..end,
                    kind: Syntax::String,
                });
                at = end;
                continue;
            }
            if identifier_start(bytes[at]) {
                let start = at;
                while bytes.get(at).is_some_and(|b| {
                    !b.is_ascii_whitespace() && !matches!(*b, b'=' | b'>' | b'/' | b'\'' | b'"')
                }) {
                    at += 1;
                }
                if bytes.get(at) == Some(&b'=') {
                    tokens.push(SyntaxToken {
                        range: start..at,
                        kind: Syntax::Property,
                    });
                }
                continue;
            }
            at += source[at..].chars().next().map_or(1, char::len_utf8);
        }
        if bytes.get(at) == Some(&b'>') {
            at += 1;
        }
    }
    tokens
}
fn code_text(source: &str, language: &str, palette: Palette) -> StyledText {
    let displayed = source.trim_end_matches('\n').replace('\t', "    ");
    let highlights = syntax_tokens(&displayed, language)
        .into_iter()
        .map(|token| {
            let dark = !light(palette);
            let color = match token.kind {
                Syntax::Keyword => {
                    if dark {
                        0xc6a2ff
                    } else {
                        0x8848d6
                    }
                }
                Syntax::String => {
                    if dark {
                        0x96de96
                    } else {
                        0x1c7e38
                    }
                }
                Syntax::Number => {
                    if dark {
                        0xffac70
                    } else {
                        0xc05800
                    }
                }
                Syntax::Function => {
                    if dark {
                        0x7ab6ff
                    } else {
                        0x1664d0
                    }
                }
                Syntax::Type => {
                    if dark {
                        0xffd670
                    } else {
                        0x9e6800
                    }
                }
                Syntax::Property => {
                    if dark {
                        0x70dcce
                    } else {
                        0x007e74
                    }
                }
                Syntax::Inserted => {
                    if dark {
                        0x80da86
                    } else {
                        0x1c7e38
                    }
                }
                Syntax::Deleted => {
                    if dark {
                        0xff8080
                    } else {
                        0xc82c2c
                    }
                }
                Syntax::Comment => palette.text,
            };
            let comment = token.kind == Syntax::Comment;
            (
                token.range,
                HighlightStyle {
                    color: Some(if comment {
                        tint(color, if dark { 97 } else { 115 }).into()
                    } else {
                        rgb(color).into()
                    }),
                    font_style: comment.then_some(FontStyle::Italic),
                    ..Default::default()
                },
            )
        })
        .collect::<Vec<_>>();
    StyledText::new(displayed).with_highlights(highlights)
}

fn message_blocks(source: &str, user: bool) -> Vec<Block> {
    if user {
        vec![Block::Paragraph(vec![Span {
            text: source.into(),
            ..Default::default()
        }])]
    } else {
        parse(source)
    }
}
pub fn render(source: &str, palette: Palette, user: bool, zoom: f32) -> AnyElement {
    render_with_profile(source, palette, user, zoom, false)
}

/// Chat text inherits Source's 16px/1.65 message typography. Document previews
/// retain their existing typography through `render`.
pub fn render_message(source: &str, palette: Palette, user: bool, zoom: f32) -> AnyElement {
    render_with_profile(source, palette, user, zoom, true)
}

fn render_with_profile(
    source: &str,
    palette: Palette,
    user: bool,
    zoom: f32,
    message: bool,
) -> AnyElement {
    let heading_tones = message_tones(source, palette);
    let paint = Paint {
        zoom,
        palette,
        tone: heading_tones[0],
        heading_tones,
        user,
        message,
    };
    div()
        .min_w_0()
        .when(message, |s| {
            s.font_weight(if user {
                FontWeight::NORMAL
            } else {
                FontWeight::SEMIBOLD
            })
        })
        .text_color(rgb(if user {
            palette.on_accent
        } else {
            palette.text
        }))
        .when(user, |s| {
            s.bg(rgb(palette.accent))
                .px(design(16.))
                .py(design(10.))
                .rounded(design(if message { 20. } else { 22. }))
        })
        .child({
            let mut hash = 0xcbf29ce484222325u64;
            for b in source.as_bytes() {
                hash ^= u64::from(*b);
                hash = hash.wrapping_mul(0x100000001b3);
            }
            render_blocks(
                &message_blocks(source, user),
                paint,
                &format!("markdown-{hash:016x}"),
                0,
                false,
            )
        })
        .when(!user, |s| {
            let media = scoria::media_blocks::extract_media_blocks(source);
            s.children(
                media
                    .into_iter()
                    .enumerate()
                    .map(|(mi, block)| match block {
                        scoria::media_blocks::MediaBlock::Video(v) => {
                            let url = v.url.clone();
                            div()
                                .mt(design(8.))
                                .p(design(10.))
                                .rounded(design(12.))
                                .border(design(1.))
                                .border_color(rgb(palette.border))
                                .bg(rgb(palette.raised))
                                .flex()
                                .items_center()
                                .justify_between()
                                .gap(design(10.))
                                .child(
                                    div()
                                        .text_size(design(13.))
                                        .text_color(rgb(palette.text))
                                        .child(format!(
                                            "▶ {}",
                                            if v.title.is_empty() { &v.url } else { &v.title }
                                        )),
                                )
                                .child(
                                    div()
                                        .id(format!("media-video-{mi}"))
                                        .px(design(8.))
                                        .py(design(4.))
                                        .rounded(design(8.))
                                        .cursor_pointer()
                                        .text_size(design(12.))
                                        .text_color(rgb(palette.muted))
                                        .child("Open")
                                        .on_click(move |_, _, cx| {
                                            if safe_link(&url) {
                                                cx.open_url(&url);
                                            }
                                        }),
                                )
                                .into_any_element()
                        }
                        scoria::media_blocks::MediaBlock::Slider(slider) => {
                            let mut hash = 0xcbf29ce484222325u64;
                            for b in source.as_bytes() {
                                hash ^= u64::from(*b);
                                hash = hash.wrapping_mul(0x100000001b3);
                            }
                            let total = slider.items.len();
                            let slider_id = format!("media-slider-{hash:016x}-{mi}");
                            let idx = get_slide_index(&slider_id).min(total.saturating_sub(1));
                            let item = slider.items.get(idx).cloned();
                            let prev_id = slider_id.clone();
                            let next_id = slider_id.clone();
                            let open_url = item
                                .as_ref()
                                .map(|i| i.page_url.clone().unwrap_or_else(|| i.image_url.clone()))
                                .unwrap_or_default();
                            div()
                                .mt(design(8.))
                                .p(design(10.))
                                .rounded(design(12.))
                                .border(design(1.))
                                .border_color(rgb(palette.border))
                                .bg(rgb(palette.raised))
                                .flex()
                                .items_center()
                                .justify_between()
                                .gap(design(8.))
                                .child(
                                    div()
                                        .text_size(design(13.))
                                        .text_color(rgb(palette.text))
                                        .child(format!(
                                            "Slide {}/{total}: {}",
                                            idx + 1,
                                            item.and_then(|i| {
                                                (!i.caption.is_empty()).then_some(i.caption)
                                            })
                                            .unwrap_or_else(|| open_url.clone())
                                        )),
                                )
                                .child(
                                    div()
                                        .flex()
                                        .items_center()
                                        .gap(design(4.))
                                        .when(total > 1, |r| {
                                            r.child(
                                                div()
                                                    .id(format!("{slider_id}-prev"))
                                                    .px(design(8.))
                                                    .py(design(3.))
                                                    .cursor_pointer()
                                                    .child(
                                                        gpui::svg()
                                                            .path("photo-previous.svg")
                                                            .size(design(13.))
                                                            .text_color(rgb(paint.palette.muted)),
                                                    )
                                                    .on_click(move |_, window, _| {
                                                        step_slide_index(&prev_id, -1, total);
                                                        window.refresh();
                                                    }),
                                            )
                                            .child(
                                                div()
                                                    .id(format!("{slider_id}-next"))
                                                    .px(design(8.))
                                                    .py(design(3.))
                                                    .cursor_pointer()
                                                    .child(
                                                        gpui::svg()
                                                            .path("photo-next.svg")
                                                            .size(design(13.))
                                                            .text_color(rgb(paint.palette.muted)),
                                                    )
                                                    .on_click(move |_, window, _| {
                                                        step_slide_index(&next_id, 1, total);
                                                        window.refresh();
                                                    }),
                                            )
                                        })
                                        .child(
                                            div()
                                                .id(format!("{slider_id}-open"))
                                                .px(design(8.))
                                                .py(design(3.))
                                                .cursor_pointer()
                                                .text_size(design(12.))
                                                .text_color(rgb(palette.muted))
                                                .child("Open")
                                                .on_click(move |_, _, cx| {
                                                    if safe_link(&open_url) {
                                                        cx.open_url(&open_url);
                                                    }
                                                }),
                                        ),
                                )
                                .into_any_element()
                        }
                    }),
            )
        })
        .into_any_element()
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn inline_image_captions_and_destinations_match_original_renderer() {
        use std::{
            io::Write,
            process::{Command, Stdio},
        };
        let addresses = [
            "https://example.test/photo.png",
            "http://example.test/photo?a=1&b=2",
            "mailto:person@example.test",
            "javascript:alert",
            "file:///private/photo.png",
            "data:image/png;base64,AA==",
            "ogpic://chat/owned/photo.webp",
        ];
        let cases: Vec<_> = addresses
            .iter()
            .flat_map(|address| {
                [
                    format!("before ![Photo]( {address} ) after"),
                    format!("![Картинка 😀]({address} \"Title\")"),
                ]
            })
            .collect();
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        let mut child = Command::new("node")
            .arg(root.join("rust/app/tests/support/photo_markdown.cjs"))
            .arg(&root)
            .arg("--inline")
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap();
        child
            .stdin
            .take()
            .unwrap()
            .write_all(serde_json::to_string(&cases).unwrap().as_bytes())
            .unwrap();
        let result = child.wait_with_output().unwrap();
        assert!(
            result.status.success(),
            "{}",
            String::from_utf8_lossy(&result.stderr)
        );
        let expected: Vec<serde_json::Value> = serde_json::from_slice(&result.stdout).unwrap();
        for (source, expected) in cases.iter().zip(expected) {
            let blocks = parse(source);
            let Block::Paragraph(spans) = &blocks[0] else {
                panic!("expected paragraph");
            };
            let mut links: Vec<(String, String)> = Vec::new();
            for span in spans {
                if let Some(url) = &span.link {
                    if let Some(last) = links.last_mut().filter(|last| last.0 == *url) {
                        last.1.push_str(&span.text);
                    } else {
                        links.push((url.clone(), span.text.clone()));
                    }
                }
            }
            assert_eq!(
                serde_json::json!({"text":plain(spans),"links":links}),
                expected,
                "{source}"
            );
        }
    }
    #[test]
    fn restored_message_tones_match_the_original_utf16_seed_and_shuffle() {
        use std::{
            fs,
            io::Write,
            process::{Command, Stdio},
        };
        let reference = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("../../src/chat/stream-view.js");
        let script = std::env::temp_dir().join(format!(
            "scoria-tone-reference-{}.cjs",
            uuid::Uuid::new_v4()
        ));
        fs::write(&script,r#"const fs=require('node:fs'),vm=require('node:vm');const source=fs.readFileSync(process.argv[2],'utf8'),start=source.indexOf('function shuffle('),end=source.indexOf('class StreamView',start);let input='';process.stdin.on('data',part=>input+=part);process.stdin.on('end',()=>process.stdout.write(JSON.stringify(vm.runInNewContext(source.slice(start,end)+'\nshuffle([0,1,2,3,4,5,6],seeded(input))',{input:JSON.parse(input)}))));"#).unwrap();
        let palette = Palette::for_choice("basalt", true);
        for source in [
            "## A focused workspace\n\nKeep your conversations, notes, and tools close at hand.",
            "火山 🦆\n# First\n## Second",
            "Plain text without headings",
        ] {
            let mut child = Command::new("node")
                .arg(&script)
                .arg(&reference)
                .stdin(Stdio::piped())
                .stdout(Stdio::piped())
                .spawn()
                .unwrap();
            child
                .stdin
                .take()
                .unwrap()
                .write_all(serde_json::to_string(source).unwrap().as_bytes())
                .unwrap();
            let output = child.wait_with_output().unwrap();
            assert!(output.status.success());
            let expected: Vec<usize> = serde_json::from_slice(&output.stdout).unwrap();
            let colors = tones(palette);
            let actual: Vec<_> = message_tones(source, palette)
                .iter()
                .map(|color| {
                    colors
                        .iter()
                        .position(|candidate| candidate == color)
                        .unwrap()
                })
                .collect();
            assert_eq!(actual, expected);
        }
        fs::remove_file(script).unwrap();
    }
    fn colored(source: &str, language: &str) -> Vec<(String, Syntax)> {
        let tokens = syntax_tokens(source, language);
        let mut previous = 0;
        for token in &tokens {
            assert!(token.range.start >= previous);
            assert!(source.is_char_boundary(token.range.start));
            assert!(source.is_char_boundary(token.range.end));
            previous = token.range.end;
        }
        tokens
            .into_iter()
            .map(|token| (source[token.range].to_owned(), token.kind))
            .collect()
    }
    #[test]
    fn syntax_families_keep_strings_and_comments_separate_with_unicode_ranges() {
        use Syntax::*;
        assert_eq!(
            colored(
                "def hello(x):\n # not \"string\"\n return \"Привет😀\" + 12.5e2\n",
                "python"
            ),
            vec![
                ("def".into(), Keyword),
                ("hello".into(), Function),
                ("# not \"string\"".into(), Comment),
                ("return".into(), Keyword),
                ("\"Привет😀\"".into(), String),
                ("12.5e2".into(), Number),
            ]
        );
        assert_eq!(
            colored(
                "const url = \"https://a/#b\"; // 😀 comment\n",
                "javascript"
            ),
            vec![
                ("const".into(), Keyword),
                ("\"https://a/#b\"".into(), String),
                ("// 😀 comment".into(), Comment),
            ]
        );
        assert_eq!(
            colored("SELECT value FROM data -- 'comment'\nWHERE n=0x2a", "sql"),
            vec![
                ("SELECT".into(), Keyword),
                ("FROM".into(), Keyword),
                ("-- 'comment'".into(), Comment),
                ("WHERE".into(), Keyword),
                ("0x2a".into(), Number),
            ]
        );
    }
    #[test]
    fn syntax_handles_escaped_and_unfinished_literals_and_block_comments() {
        use Syntax::*;
        let source = "let s = \"escaped \\\" quote\"; /* fn fake(42)\n 😀 */ call(0b10, 2_000.5e-2); obj.field\n`open\nmultiline";
        let tokens = colored(source, "rust");
        assert!(tokens.contains(&("\"escaped \\\" quote\"".into(), String)));
        assert!(tokens.contains(&("/* fn fake(42)\n 😀 */".into(), Comment)));
        assert!(tokens.contains(&("call".into(), Function)));
        assert!(tokens.contains(&("0b10".into(), Number)));
        assert!(tokens.contains(&("2_000.5e-2".into(), Number)));
        assert!(tokens.contains(&("field".into(), Property)));
        assert_eq!(tokens.last(), Some(&("`open\nmultiline".into(), String)));
        assert!(!tokens.iter().any(|(text, _)| text == "fake"));
    }
    #[test]
    fn markup_diff_and_plain_fences_follow_original_highlight_modes() {
        use Syntax::*;
        assert_eq!(
            colored(
                "<tag class=\"A > B\" disabled>Привет</tag><!-- note -->",
                "html"
            ),
            vec![
                ("tag".into(), Keyword),
                ("class".into(), Property),
                ("\"A > B\"".into(), String),
                ("tag".into(), Keyword),
                ("<!-- note -->".into(), Comment),
            ]
        );
        assert_eq!(
            colored("--- a\n+++ b\n@@ hunk\n-old\n+new\n same\n", "diff"),
            vec![
                ("--- a".into(), Comment),
                ("+++ b".into(), Comment),
                ("@@ hunk".into(), Comment),
                ("-old".into(), Deleted),
                ("+new".into(), Inserted),
            ]
        );
        for language in ["", "text", "plaintext", "log", "markdown", "csv"] {
            assert!(syntax_tokens("const x = 42; // no color", language).is_empty());
        }
    }
    #[test]
    fn user_messages_preserve_literal_markdown_and_whitespace() {
        let text =
            "**not bold**\n\n[link](https://example.com)  `code`\n  indented <div>literal</div>";
        let blocks = message_blocks(text, true);
        let Block::Paragraph(spans) = &blocks[0] else {
            panic!("User text must be one literal block")
        };
        assert_eq!(spans.len(), 1);
        assert_eq!(
            spans[0],
            Span {
                text: text.into(),
                ..Default::default()
            }
        );
    }
    fn plain(spans: &[Span]) -> String {
        spans.iter().map(|span| span.text.as_str()).collect()
    }
    #[test]
    fn inline_styles_preserve_unicode_and_safe_links() {
        let blocks =
            parse("Hello **bold *і курсив***, ~~old~~ and `a < b`; [safe](https://example.com).");
        let Block::Paragraph(spans) = &blocks[0] else {
            panic!("expected paragraph")
        };
        assert_eq!(plain(spans), "Hello bold і курсив, old and a < b; safe.");
        assert!(
            spans
                .iter()
                .any(|span| span.bold && span.italic && span.text == "і курсив")
        );
        assert!(spans.iter().any(|span| span.strike && span.text == "old"));
        assert!(spans.iter().any(|span| span.code && span.text == "a < b"));
        assert_eq!(
            spans
                .iter()
                .find(|span| span.text == "safe")
                .unwrap()
                .link
                .as_deref(),
            Some("https://example.com")
        );
    }
    #[test]
    fn nesting_ordered_starts_tasks_and_loose_paragraphs() {
        let blocks = parse(
            "3. First\n   - nested\n4. Second\n\n- [x] Done\n- [ ] Pending\n\n  another paragraph\n",
        );
        let Block::List { start, items } = &blocks[0] else {
            panic!("expected ordered list")
        };
        assert_eq!(*start, Some(3));
        assert_eq!(items.len(), 2);
        assert!(
            items[0]
                .blocks
                .iter()
                .any(|block| matches!(block, Block::List { .. }))
        );
        let Block::List { items, .. } = &blocks[1] else {
            panic!("expected task list")
        };
        assert_eq!(items[0].task, Some(true));
        assert_eq!(items[1].task, Some(false));
        assert!(
            items[1]
                .blocks
                .iter()
                .filter(|block| matches!(block, Block::Paragraph(_)))
                .count()
                >= 2
        );
    }
    #[test]
    fn code_language_and_exact_copy_body() {
        let blocks = parse("```rust title\nfn main() {\n\tprintln!(\"<script>\");\n}\n```\n");
        let Block::Code { language, body } = &blocks[0] else {
            panic!("expected code")
        };
        assert_eq!(language, "rust");
        assert_eq!(body, "fn main() {\n\tprintln!(\"<script>\");\n}\n");
    }
    #[test]
    fn table_alignment_and_formatted_cells() {
        let blocks = parse("| Name | Count |\n| :--- | ---: |\n| **α** | `2` |\n");
        let Block::Table { align, head, rows } = &blocks[0] else {
            panic!("expected table")
        };
        assert_eq!(align, &[Alignment::Left, Alignment::Right]);
        assert_eq!(plain(&head[0]), "Name");
        assert_eq!(plain(&rows[0][0]), "α");
        assert!(rows[0][0][0].bold);
        assert!(rows[0][1][0].code);
    }
    #[test]
    fn literal_html_and_blocked_schemes() {
        let blocks = parse(
            "<script>alert('x')</script>\n\n[bad](javascript:alert) [file](file:///etc/passwd) ![pic](https://example.com/p.png)",
        );
        let Block::Paragraph(html) = &blocks[0] else {
            panic!("expected HTML")
        };
        assert!(plain(html).contains("<script>alert('x')</script>"));
        let Block::Paragraph(links) = &blocks[1] else {
            panic!("expected links")
        };
        assert!(
            links
                .iter()
                .filter(|span| span.text.contains("bad") || span.text.contains("file"))
                .all(|span| span.link.is_none())
        );
        assert!(links.iter().any(|span| span.text.contains("pic")
            && span.link.as_deref() == Some("https://example.com/p.png")));
        assert!(!plain(links).contains("[Image:"));
        assert!(safe_link("mailto:test@example.com"));
        assert!(!safe_link("data:text/html,hi"));
        assert!(!safe_link("https://example.com\nmalicious"));
    }
    #[test]
    fn headings_quotes_and_gfm_callouts() {
        let blocks =
            parse("# Heading\n\n> [!WARNING]\n> Be **careful**.\n\n> Quote\n>\n> — Author\n");
        assert!(matches!(blocks[0], Block::Heading(1, _)));
        assert!(matches!(
            blocks[1],
            Block::Quote(Some(BlockQuoteKind::Warning), _)
        ));
        let Block::Quote(None, children) = &blocks[2] else {
            panic!("expected quote")
        };
        assert_eq!(children.len(), 2);
    }
}
