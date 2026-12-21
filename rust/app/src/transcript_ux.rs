//! Native message date dividers, folding, thread virtualization, selection menu,
//! spotlight search, and inactive-chat export (`message-dates.js`, `message-fold.js`,
//! `thread-window.js`, `selection-menu.js`, `spotlight.js`).
use crate::{
    chat_export::{self, Format, Labels},
    crypto::{Sealed, SecretKey},
    model::Library,
    store::Store,
};
use anyhow::{Context, Result, bail};
use chrono::{Datelike, Local, NaiveDate, TimeZone};
use serde_json::Value;
use std::collections::BTreeSet;
use unicode_segmentation::UnicodeSegmentation;

pub const FOLD_LINES: usize = 28;
pub const FOLD_UTF16: usize = 2400;

/// Format a message day divider relative to `today` across all 7 Scoria locales.
pub fn format_day_divider(ts_ms: i64, today: NaiveDate, locale: &str) -> String {
    let Some(dt) = Local.timestamp_millis_opt(ts_ms).single() else {
        return String::new();
    };
    let date = dt.date_naive();
    let diff = today.signed_duration_since(date).num_days();
    if diff == 0 {
        return match locale {
            "ru" => "Сегодня".into(),
            "uk" => "Сьогодні".into(),
            "fr" => "Aujourd’hui".into(),
            "it" => "Oggi".into(),
            "pt" => "Hoje".into(),
            "zh" => "今天".into(),
            _ => "Today".into(),
        };
    }
    if diff == 1 {
        return match locale {
            "ru" => "Вчера".into(),
            "uk" => "Вчора".into(),
            "fr" => "Hier".into(),
            "it" => "Ieri".into(),
            "pt" => "Ontem".into(),
            "zh" => "昨天".into(),
            _ => "Yesterday".into(),
        };
    }
    if date.year() == today.year() {
        date.format("%-d %b").to_string()
    } else {
        date.format("%-d %b %Y").to_string()
    }
}

/// Return `(message_index, day_key, label)` boundaries where the local date changes.
pub fn day_boundaries(
    messages: &[Value],
    today: NaiveDate,
    locale: &str,
) -> Vec<(usize, String, String)> {
    let mut out = Vec::new();
    let mut last_day: Option<NaiveDate> = None;
    for (idx, msg) in messages.iter().enumerate() {
        let Some(ts) = msg
            .get("ts")
            .or_else(|| msg.get("created"))
            .or_else(|| msg.get("updated"))
            .and_then(Value::as_i64)
        else {
            continue;
        };
        let Some(dt) = Local.timestamp_millis_opt(ts).single() else {
            continue;
        };
        let d = dt.date_naive();
        if last_day != Some(d) {
            last_day = Some(d);
            out.push((
                idx,
                d.format("%Y-%m-%d").to_string(),
                format_day_divider(ts, today, locale),
            ));
        }
    }
    out
}

/// Message folding threshold & safe grapheme/UTF-16 preview slicer (`message-fold.js`).
pub fn should_fold(text: &str) -> bool {
    let lines = text.lines().count();
    let utf16 = text.encode_utf16().count();
    lines > FOLD_LINES || utf16 > FOLD_UTF16
}

pub fn fold_preview(text: &str) -> String {
    let mut out = String::new();
    let mut lines = 0usize;
    let mut units = 0usize;
    for g in text.graphemes(true) {
        if g == "\n" {
            lines += 1;
            if lines >= FOLD_LINES / 2 {
                break;
            }
        }
        let u = g.encode_utf16().count();
        if units + u > FOLD_UTF16 / 2 {
            break;
        }
        out.push_str(g);
        units += u;
    }
    out
}

#[derive(Default)]
pub struct FoldState {
    expanded: BTreeSet<String>,
}

impl FoldState {
    pub fn is_expanded(&self, key: &str) -> bool {
        self.expanded.contains(key)
    }

    pub fn toggle(&mut self, key: &str) -> bool {
        if self.expanded.contains(key) {
            self.expanded.remove(key);
            false
        } else {
            self.expanded.insert(key.to_owned());
            true
        }
    }
}

/// Virtualized thread window calculation (`thread-window.js`).
#[derive(Clone, Debug, PartialEq)]
pub struct VisibleWindow {
    pub start: usize,
    pub end: usize,
    pub top_spacer_px: f32,
    pub bottom_spacer_px: f32,
}

pub fn compute_visible_window(
    heights: &[f32],
    scroll_top: f32,
    viewport_height: f32,
    overscan_px: f32,
    pinned_indices: &[usize],
) -> VisibleWindow {
    let n = heights.len();
    if n == 0 {
        return VisibleWindow {
            start: 0,
            end: 0,
            top_spacer_px: 0.0,
            bottom_spacer_px: 0.0,
        };
    }
    let min_y = (scroll_top - overscan_px).max(0.0);
    let max_y = scroll_top + viewport_height.max(1.0) + overscan_px;

    let mut y = 0.0_f32;
    let mut start = n.saturating_sub(1);
    let mut end = 0usize;
    let mut found_any = false;
    for (i, &h) in heights.iter().enumerate() {
        let item_h = h.max(1.0);
        let top = y;
        let bot = y + item_h;
        if bot >= min_y && top <= max_y {
            if !found_any {
                start = i;
                found_any = true;
            }
            end = i + 1;
        }
        y = bot;
    }
    if !found_any {
        start = 0;
        end = n.min(1);
    }
    for &pin in pinned_indices {
        if pin < n {
            start = start.min(pin);
            end = end.max(pin + 1);
        }
    }
    let top_spacer_px: f32 = heights[..start].iter().map(|h| h.max(1.0)).sum();
    let bottom_spacer_px: f32 = heights[end..].iter().map(|h| h.max(1.0)).sum();
    VisibleWindow {
        start,
        end,
        top_spacer_px,
        bottom_spacer_px,
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SelectionAction {
    QuoteInComposer,
    AskMiniChat,
    CopySelection,
    EditFromSelection,
}

pub fn format_quote(selection: &str) -> String {
    let trimmed = selection.trim();
    if trimmed.is_empty() {
        return String::new();
    }
    let quoted = trimmed
        .lines()
        .map(|l| format!("> {l}"))
        .collect::<Vec<_>>()
        .join("\n");
    format!("{quoted}\n\n")
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SpotlightMatch {
    pub chat_id: String,
    pub title: String,
    pub snippet: String,
    pub score: u32,
    pub updated: i64,
}

/// Search across unlocked, non-temporary, non-trashed chats (`spotlight.js`).
pub fn search_library(
    store: &Store,
    library: &Library,
    query: &str,
    unlocked: &BTreeSet<String>,
) -> Vec<SpotlightMatch> {
    let q = query.trim().to_ascii_lowercase();
    let mut matches = Vec::new();
    for chat in &library.chats {
        if chat.temporary || chat.trashed {
            continue;
        }
        let locked = chat.extra.contains_key("lock") && !unlocked.contains(&chat.id);
        if locked {
            continue;
        }
        let title_lower = chat.title.to_ascii_lowercase();
        let title_hit = !q.is_empty() && title_lower.contains(&q);
        let mut body_snippet = String::new();
        let mut body_hit = false;

        if !q.is_empty()
            && let Ok(Some(raw)) = store.read(&format!("chats/{}", chat.id))
            && let Some(msgs) = raw.get("messages").and_then(Value::as_array)
        {
            for msg in msgs.iter().rev() {
                let text = msg["text"]
                    .as_str()
                    .or_else(|| msg["content"].as_str())
                    .unwrap_or("");
                if let Some(pos) = text.to_ascii_lowercase().find(&q) {
                    body_hit = true;
                    body_snippet = excerpt_around(text, pos, q.len(), 72);
                    break;
                }
            }
        }
        if q.is_empty() || title_hit || body_hit {
            let score = if title_hit && body_hit {
                300
            } else if title_hit {
                200
            } else if body_hit {
                100
            } else {
                50
            };
            matches.push(SpotlightMatch {
                chat_id: chat.id.clone(),
                title: chat.title.clone(),
                snippet: body_snippet,
                score,
                updated: chat.updated,
            });
        }
    }
    matches.sort_by(|a, b| {
        b.score
            .cmp(&a.score)
            .then_with(|| b.updated.cmp(&a.updated))
    });
    matches
}

fn excerpt_around(text: &str, byte_pos: usize, match_len: usize, radius: usize) -> String {
    let start = text[..byte_pos]
        .char_indices()
        .rev()
        .nth(radius / 2)
        .map(|(i, _)| i)
        .unwrap_or(0);
    let end = text[byte_pos + match_len..]
        .char_indices()
        .nth(radius)
        .map(|(i, _)| byte_pos + match_len + i)
        .unwrap_or(text.len());
    let flat = text[start..end]
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ");
    let prefix = if start > 0 { "…" } else { "" };
    let suffix = if end < text.len() { "…" } else { "" };
    format!("{prefix}{flat}{suffix}")
}

pub fn wrap_selection_index(current: usize, len: usize, delta: isize) -> usize {
    if len == 0 {
        return 0;
    }
    ((current as isize + delta).rem_euclid(len as isize)) as usize
}

/// Export any saved (including inactive) chat without mutating store state.
pub fn export_saved_chat(
    store: &Store,
    library: &Library,
    chat_id: &str,
    unlocked_key: Option<&SecretKey>,
    format: Format,
    labels: &Labels,
) -> Result<(String, Vec<u8>)> {
    let chat = library
        .chats
        .iter()
        .find(|c| c.id == chat_id)
        .context("Conversation was not found")?;
    let protected = chat.extra.contains_key("lock");
    let raw = store
        .read(&format!("chats/{chat_id}"))?
        .context("Conversation history is missing")?;
    let body = if let Some(sealed) = raw.get("sealed") {
        let key = unlocked_key.context("Conversation is locked")?;
        key.open(&serde_json::from_value::<Sealed>(sealed.clone())?)?
    } else if protected && unlocked_key.is_none() {
        bail!("Conversation is locked");
    } else {
        raw
    };
    let title = body
        .get("title")
        .and_then(Value::as_str)
        .unwrap_or(&chat.title);
    let messages = body
        .get("messages")
        .and_then(Value::as_array)
        .map(Vec::as_slice)
        .unwrap_or(&[]);
    let md = chat_export::transcript(messages, title, labels)?;
    let bytes = chat_export::document_bytes(format, &md)?;
    let fname = chat_export::filename(title, format);
    Ok((fname, bytes))
}
