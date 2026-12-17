//! Source ChatPreview.plain and protected index-preview presentation.
use regex::Regex;
use serde_json::Value;
use std::sync::LazyLock;

fn expression(pattern: &str) -> Regex {
    // ECMAScript \s includes BOM and excludes NEL; \d is ASCII without /u.
    let pattern=pattern.replace(r"[\s\S]","(?s:.)").replace(r"\s",r"[\x09-\x0d\x20\u{00a0}\u{1680}\u{2000}-\u{200a}\u{2028}\u{2029}\u{202f}\u{205f}\u{3000}\u{feff}]").replace(r"\d","[0-9]");
    Regex::new(&pattern).expect("static preview expression")
}
fn whitespace(ch: char) -> bool {
    matches!(ch,'\u{0009}'..='\u{000d}'|'\u{0020}'|'\u{00a0}'|'\u{1680}'|'\u{2000}'..='\u{200a}'|'\u{2028}'|'\u{2029}'|'\u{202f}'|'\u{205f}'|'\u{3000}'|'\u{feff}')
}
fn replace(text: &str, pattern: &str, replacement: &str) -> String {
    expression(pattern)
        .replace_all(text, replacement)
        .into_owned()
}
fn paired(text: &str, delimiters: &[&str]) -> String {
    let mut out = String::new();
    let mut at = 0;
    while at < text.len() {
        let found = text[at..].char_indices().find_map(|(index, _)| {
            delimiters
                .iter()
                .find(|delimiter| text[at + index..].starts_with(**delimiter))
                .map(|delimiter| (at + index, *delimiter))
        });
        let Some((start, delimiter)) = found else {
            out.push_str(&text[at..]);
            break;
        };
        let body = start + delimiter.len();
        let end = text[body..].find(delimiter).map(|index| body + index);
        if let Some(end) = end.filter(|end| {
            *end > body && !text[body..*end].contains(['\n', '\r', '\u{2028}', '\u{2029}'])
        }) {
            out.push_str(&text[at..start]);
            out.push_str(&text[body..end]);
            at = end + delimiter.len();
        } else {
            out.push_str(&text[at..body]);
            at = body;
        }
    }
    out
}
fn italic(text: &str, mark: char) -> String {
    let mut out = String::new();
    let mut at = 0;
    while at < text.len() {
        let mut found = None;
        for (offset, ch) in text[at..].char_indices() {
            if ch != mark {
                continue;
            }
            let start = at + offset;
            let previous = text[..start].chars().next_back();
            let word = |ch: char| ch.is_ascii_alphanumeric() || ch == '_';
            if previous.is_some_and(|ch| word(ch) || (mark == '*' && ch == '*')) {
                continue;
            }
            let body = start + 1;
            if let Some(offset) = text[body..].find(mark) {
                let end = body + offset;
                if end == body || text[body..end].contains('\n') {
                    continue;
                }
                let next = text[end + 1..].chars().next();
                if next.is_some_and(|ch| word(ch) || (mark == '*' && ch == '*')) {
                    continue;
                }
                found = Some((start, body, end));
                break;
            }
        }
        let Some((start, body, end)) = found else {
            out.push_str(&text[at..]);
            break;
        };
        out.push_str(&text[at..start]);
        out.push_str(&text[body..end]);
        at = end + 1;
    }
    out
}
fn line(lines: &[String]) -> String {
    static LEAD: LazyLock<Regex> = LazyLock::new(|| expression(r"^\s{0,3}(>|[-*+]|\d+[.)])\s+"));
    let text = lines
        .iter()
        .map(|text| LEAD.replace(text, ""))
        .collect::<Vec<_>>()
        .join(" ");
    replace(
        &replace(&text.replace('|', " "), r"\*\*|~~|`+", ""),
        r"\s+",
        " ",
    )
    .trim_matches(whitespace)
    .to_owned()
}
pub fn plain(text: &str) -> String {
    let flat = replace(text, r"```[\s\S]*?(```|$)", "\n");
    let flat = replace(&flat, r"!\[[^\]]*\]\([^)]*\)", " ");
    let flat = replace(&flat, r"\[([^\]]*)\]\([^)]*\)", "$1");
    let flat = replace(&flat, r"<[^>]+>", " ");
    let flat = paired(&flat, &["**", "__", "~~"]);
    let flat = replace(&flat, r"`([^`\n]+)`", "$1");
    let flat = italic(&italic(&flat, '*'), '_');
    static HEADING: LazyLock<Regex> = LazyLock::new(|| expression(r"^\s{0,3}#{1,6}\s"));
    let all: Vec<_> = flat.split('\n').map(str::to_owned).collect();
    let prose: Vec<_> = all
        .iter()
        .filter(|line| !HEADING.is_match(line) && !line.contains('|'))
        .cloned()
        .collect();
    let mut words = line(&prose);
    if words.is_empty() {
        words = line(
            &all.iter()
                .map(|line| replace(line, r"^\s{0,3}#{1,6}\s+", ""))
                .collect::<Vec<_>>(),
        );
    }
    // A Rust String cannot represent the source's isolated UTF-16 surrogate at the cap.
    let mut units = 0;
    words
        .chars()
        .take_while(|ch| {
            units += ch.len_utf16();
            units <= 140
        })
        .collect()
}

/// Guarded conversations never expose their cached index preview, even while unlocked.
pub fn cached_words(chat: &Value, you: &str) -> String {
    if chat.get("lock").is_some_and(crate::localization::js_truthy) {
        return String::new();
    }
    let seen = &chat["preview"];
    let Some(text) = seen["text"].as_str().filter(|text| !text.is_empty()) else {
        return String::new();
    };
    if seen.get("mine").is_some_and(crate::localization::js_truthy) {
        format!("{you} {text}")
    } else {
        text.to_owned()
    }
}

/// Latest non-empty user/reply words, including the source multi-response choice.
pub fn words(messages: &[Value]) -> Value {
    for entry in messages.iter().rev() {
        if entry["nativeAgentNote"] == true {
            continue;
        }
        let (raw, mine) = match entry["role"].as_str() {
            Some("user") => (
                entry
                    .get("text")
                    .filter(|text| !text.is_null())
                    .map(|value| {
                        if crate::localization::js_truthy(value) {
                            crate::localization::js_string(value)
                        } else {
                            String::new()
                        }
                    })
                    .unwrap_or_else(|| entry["content"].as_str().unwrap_or_default().to_owned()),
                true,
            ),
            Some("assistant") => (
                entry["content"].as_str().unwrap_or_default().to_owned(),
                false,
            ),
            Some("multi") => (
                response(entry)
                    .and_then(|response| response["content"].as_str())
                    .unwrap_or_default()
                    .to_owned(),
                false,
            ),
            _ => continue,
        };
        let text = plain(&raw);
        if !text.is_empty() {
            return serde_json::json!({"text":text,"mine":mine});
        }
    }
    serde_json::json!({"text":"","mine":false})
}

fn response(entry: &Value) -> Option<&Value> {
    let responses = entry["responses"].as_array()?;
    let content = |response: &&Value| {
        response["content"]
            .as_str()
            .is_some_and(|text| !text.trim_matches(whitespace).is_empty())
    };
    let steps = |response: &&Value| {
        response["steps"]
            .as_array()
            .is_some_and(|steps| !steps.is_empty())
    };
    entry
        .get("picked")
        .filter(|picked| crate::localization::js_truthy(picked))
        .and_then(|picked| {
            responses.iter().find(|response| {
                response.get("slot") == Some(picked) && (content(response) || steps(response))
            })
        })
        .or_else(|| responses.iter().find(content))
        .or_else(|| responses.iter().find(steps))
        .or_else(|| responses.first())
}
fn pictures(entry: &Value) -> Vec<String> {
    if entry["role"] == "user" {
        let urls: Vec<_> = entry["content"]
            .as_array()
            .into_iter()
            .flatten()
            .filter(|part| part["type"] == "image_url")
            .filter_map(|part| part["image_url"]["url"].as_str())
            .collect();
        let mut at = 0;
        return entry["attachments"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|item| {
                let url = if item
                    .get("image")
                    .is_some_and(crate::localization::js_truthy)
                {
                    let url = urls.get(at).copied().unwrap_or("");
                    at += 1;
                    url
                } else {
                    item["video"]["poster"].as_str().unwrap_or("")
                };
                (!url.is_empty()
                    && (item
                        .get("image")
                        .is_some_and(crate::localization::js_truthy)
                        || item
                            .get("video")
                            .is_some_and(crate::localization::js_truthy)))
                .then(|| url.to_owned())
            })
            .collect();
    }
    let body = if entry["role"] == "multi" {
        response(entry).and_then(|response| response["content"].as_str())
    } else if entry["role"] == "assistant" {
        entry["content"].as_str()
    } else {
        None
    };
    let Some(body) = body else { return Vec::new() };
    static PICTURE: LazyLock<Regex> = LazyLock::new(|| {
        expression(
            r#"!\[[^\]]*\]\(\s*<?((?:ogpic://chat/|https://)[^\s<>()]+)>?(?:\s+"[^"]*")?\s*\)"#,
        )
    });
    PICTURE
        .captures_iter(body)
        .filter_map(|capture| {
            let url = capture.get(1)?.as_str();
            (!url.to_ascii_lowercase().starts_with("https:")
                || crate::photo::automatic_thumbnail(url))
            .then(|| url.to_owned())
        })
        .collect()
}
pub fn of(messages: &[Value]) -> Value {
    let mut value = words(messages);
    value["photo"] = Value::String(
        messages
            .iter()
            .rev()
            .filter(|entry| entry["nativeAgentNote"] != true)
            .filter(|entry| matches!(entry["role"].as_str(), Some("user" | "assistant" | "multi")))
            .find_map(|entry| pictures(entry).pop())
            .unwrap_or_default(),
    );
    value
}

pub fn square(decoded: crate::photo::Decoded) -> anyhow::Result<image::RgbaImage> {
    let first = decoded
        .frames
        .into_iter()
        .next()
        .ok_or_else(|| anyhow::anyhow!("The sidebar picture has no frame"))?;
    Ok(image::DynamicImage::ImageRgba8(first.into_buffer())
        .resize_to_fill(112, 112, image::imageops::FilterType::Triangle)
        .into_rgba8())
}
/// Source data-image thumbnails are cached as a square JPEG, never the original large image.
pub fn data_thumbnail(
    address: &str,
    cancel: &std::sync::atomic::AtomicBool,
) -> anyhow::Result<String> {
    use base64::Engine;
    let bytes = crate::photo::bytes(std::path::Path::new(""), None, address, None, cancel)?;
    let decoded = crate::photo::decode(&bytes, cancel)?;
    if address.starts_with("data:image/jpeg;")
        && decoded.natural.width == 112.
        && decoded.natural.height == 112.
    {
        return Ok(address.to_owned());
    }
    let mut image = square(decoded)?;
    for pixel in image.pixels_mut() {
        pixel.0.swap(0, 2); // Photo decoder returns GPUI BGRA; the JPEG encoder takes RGB.
        let alpha = u16::from(pixel[3]);
        for channel in 0..3 {
            pixel[channel] = (u16::from(pixel[channel]) * alpha / 255) as u8;
        }
        pixel[3] = 255;
    }
    let image = image::DynamicImage::ImageRgba8(image).into_rgb8();
    let mut bytes = Vec::new();
    image::codecs::jpeg::JpegEncoder::new_with_quality(&mut bytes, 78).encode_image(&image)?;
    Ok(format!(
        "data:image/jpeg;base64,{}",
        base64::engine::general_purpose::STANDARD.encode(bytes)
    ))
}
