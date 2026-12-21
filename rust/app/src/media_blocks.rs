//! Native YouTube video embeds and leafable image sliders (`src/blocks/media-embed.js`, `media-slider.js`).
use regex::Regex;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::{BTreeMap, VecDeque};

pub const NO_THUMB_WIDTH: u32 = 120;
pub const MEDIA_INFO_KEY: &str = "openghost.media.info";
pub const MEDIA_INFO_MAX: usize = 300;

/// Exact YouTube video URL matcher from `src/blocks/media-embed.js:8`.
pub fn youtube_video_id(url: &str) -> Option<String> {
    let re = Regex::new(
        r"(?i)^https?://(?:www\.|m\.|music\.)?(?:youtube\.com/(?:watch\?(?:[^#\s]*&)?v=|shorts/|live/|embed/)|youtu\.be/)([\w-]{11})(?:$|[^A-Za-z0-9_-])",
    )
    .ok()?;
    re.captures(url.trim()).map(|c| c[1].to_owned())
}

/// Exact `TRUSTED` image origin allowlist from `src/blocks/media-embed.js:13-21`.
pub fn is_trusted_image_url(url: &str) -> bool {
    let u = url.trim();
    const PATTERNS: &[&str] = &[
        r"(?i)^https://[a-z0-9]+\.mm\.bing\.net/th[?/]",
        r"(?i)^https://th\.bing\.com/th[?/]",
        r"(?i)^https://i\d?\.ytimg\.com/vi(?:_webp)?/",
        r"(?i)^https://upload\.wikimedia\.org/wikipedia/",
        r"(?i)^https://encrypted-tbn\d\.gstatic\.com/images\?",
        r"(?i)^ogpic://chat/",
    ];
    PATTERNS
        .iter()
        .any(|p| Regex::new(p).is_ok_and(|re| re.is_match(u)))
}

pub fn youtube_thumbnails(video_id: &str) -> [String; 2] {
    [
        format!("https://i.ytimg.com/vi/{video_id}/hq720.jpg"),
        format!("https://i.ytimg.com/vi/{video_id}/mqdefault.jpg"),
    ]
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct VideoWords {
    pub title: String,
    pub by: String,
    pub time: String,
}

/// Exact port of `videoWords(text, url)` in `src/blocks/media-embed.js:98-106`.
pub fn video_words(text: &str, url: &str) -> VideoWords {
    let words = text.trim();
    let mut out = VideoWords::default();
    if words.is_empty() {
        return out;
    }
    let lower = words.to_ascii_lowercase();
    if lower.starts_with("http://") || lower.starts_with("https://") {
        return out;
    }
    let stripped_words = words.strip_prefix("www.").unwrap_or(words);
    let stripped_url = url
        .trim()
        .strip_prefix("https://")
        .or_else(|| url.trim().strip_prefix("http://"))
        .unwrap_or(url.trim());
    let stripped_url = stripped_url.strip_prefix("www.").unwrap_or(stripped_url);
    if stripped_words == stripped_url {
        return out;
    }
    let sep = Regex::new(r"\s+·\s+").unwrap();
    let mut bits: Vec<String> = sep
        .split(words)
        .filter(|s| !s.is_empty())
        .map(str::to_owned)
        .collect();
    let time_re = Regex::new(r"^\d{1,2}(?::\d{2}){1,2}$").unwrap();
    if bits.len() > 1 && time_re.is_match(bits.last().unwrap()) {
        out.time = bits.pop().unwrap();
    }
    if bits.len() > 1 {
        out.by = bits.pop().unwrap();
    }
    out.title = bits.join(" · ");
    out
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct SlideItem {
    pub image_url: String,
    pub page_url: Option<String>,
    pub caption: String,
    pub host: String,
    pub trusted: bool,
    pub consented: bool,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct MediaSlider {
    pub items: Vec<SlideItem>,
    pub active: usize,
}

impl MediaSlider {
    pub fn new(items: Vec<SlideItem>) -> Self {
        Self { items, active: 0 }
    }

    pub fn current(&self) -> Option<&SlideItem> {
        self.items.get(self.active)
    }

    pub fn prev(&mut self) {
        if self.active > 0 {
            self.active -= 1;
        }
    }

    pub fn next(&mut self) {
        if self.active + 1 < self.items.len() {
            self.active += 1;
        }
    }

    pub fn go_to(&mut self, index: usize) {
        if !self.items.is_empty() {
            self.active = index.min(self.items.len() - 1);
        }
    }

    pub fn grant_consent(&mut self, index: usize) {
        if let Some(item) = self.items.get_mut(index) {
            item.consented = true;
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct VideoEmbed {
    pub video_id: String,
    pub url: String,
    pub title: String,
    pub by: String,
    pub time: String,
    pub thumbnails: [String; 2],
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum MediaBlock {
    Slider(MediaSlider),
    Video(VideoEmbed),
}

fn host_of(url: &str) -> String {
    reqwest::Url::parse(url)
        .ok()
        .and_then(|u| {
            u.host_str()
                .map(|h| h.strip_prefix("www.").unwrap_or(h).to_owned())
        })
        .unwrap_or_default()
}

/// Scan Markdown lines for standalone promoted image sliders and YouTube video cards.
pub fn extract_media_blocks(markdown: &str) -> Vec<MediaBlock> {
    let linked_img = Regex::new(
        r#"^\[!\[([^\]]*)\]\(\s*([^\s)]+)(?:\s+["'][^"']*["'])?\s*\)\]\(\s*([^\s)]+)\s*\)$"#,
    )
    .unwrap();
    let plain_img =
        Regex::new(r#"^!\[([^\]]*)\]\(\s*([^\s)]+)(?:\s+["'][^"']*["'])?\s*\)$"#).unwrap();
    let link_re = Regex::new(r#"^\[([^\]]+)\]\(\s*([^\s)]+)\s*\)$"#).unwrap();

    let mut out = Vec::new();
    let mut pending_slides: Vec<SlideItem> = Vec::new();

    let flush_slides = |pending: &mut Vec<SlideItem>, out: &mut Vec<MediaBlock>| {
        if !pending.is_empty() {
            out.push(MediaBlock::Slider(MediaSlider::new(std::mem::take(
                pending,
            ))));
        }
    };

    for raw in markdown.lines() {
        let line = raw.trim();
        if line.is_empty() {
            flush_slides(&mut pending_slides, &mut out);
            continue;
        }
        if let Some(cap) = linked_img.captures(line) {
            let caption = cap[1].trim().to_owned();
            let image_url = cap[2].trim().to_owned();
            let page_url = cap[3].trim().to_owned();
            let trusted = is_trusted_image_url(&image_url);
            pending_slides.push(SlideItem {
                host: host_of(&page_url),
                image_url,
                page_url: Some(page_url),
                caption,
                trusted,
                consented: trusted,
            });
            continue;
        }
        if let Some(cap) = plain_img.captures(line) {
            let caption = cap[1].trim().to_owned();
            let image_url = cap[2].trim().to_owned();
            let trusted = is_trusted_image_url(&image_url);
            pending_slides.push(SlideItem {
                host: host_of(&image_url),
                image_url,
                page_url: None,
                caption,
                trusted,
                consented: trusted,
            });
            continue;
        }
        flush_slides(&mut pending_slides, &mut out);
        if let Some(cap) = link_re.captures(line) {
            let label = cap[1].trim();
            let url = cap[2].trim();
            if let Some(id) = youtube_video_id(url) {
                let words = video_words(label, url);
                out.push(MediaBlock::Video(VideoEmbed {
                    thumbnails: youtube_thumbnails(&id),
                    video_id: id,
                    url: url.to_owned(),
                    title: words.title,
                    by: words.by,
                    time: words.time,
                }));
            }
        }
    }
    flush_slides(&mut pending_slides, &mut out);
    out
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct MediaInfoEntry {
    pub title: String,
    pub by: String,
}

/// Bounded 300-entry YouTube oEmbed metadata cache (`openghost.media.info`).
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct MediaInfoCache {
    order: VecDeque<String>,
    entries: BTreeMap<String, MediaInfoEntry>,
}

impl MediaInfoCache {
    pub fn get(&self, video_id: &str) -> Option<&MediaInfoEntry> {
        self.entries.get(video_id)
    }

    pub fn insert(&mut self, video_id: impl Into<String>, entry: MediaInfoEntry) {
        let id = video_id.into();
        if !self.entries.contains_key(&id) {
            self.order.push_back(id.clone());
            while self.order.len() > MEDIA_INFO_MAX {
                if let Some(old) = self.order.pop_front() {
                    self.entries.remove(&old);
                }
            }
        }
        self.entries.insert(id, entry);
    }

    pub fn len(&self) -> usize {
        self.entries.len()
    }

    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }
}

pub fn parse_oembed(json_text: &str) -> Option<MediaInfoEntry> {
    let v: Value = serde_json::from_str(json_text).ok()?;
    let title = v.get("title")?.as_str()?.trim().to_owned();
    if title.is_empty() {
        return None;
    }
    let by = v
        .get("author_name")
        .and_then(Value::as_str)
        .unwrap_or("")
        .trim()
        .to_owned();
    Some(MediaInfoEntry { title, by })
}
