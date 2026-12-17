//! Source main/Quick photo geometry, remote consent and bounded owner-scoped decoding.
use crate::{crypto::SecretKey, quick_config::Area};
use anyhow::{Context, Result};
use base64::{Engine, engine::general_purpose::STANDARD};
use image::{AnimationDecoder, ImageDecoder};
use serde::{Deserialize, Serialize};
use std::{
    io::{Cursor, Read},
    path::{Path, PathBuf},
    sync::atomic::{AtomicBool, Ordering},
    time::Duration,
};
use zeroize::Zeroizing;

const MAX_BYTES: u64 = 40 * 1024 * 1024;
const MAX_PIXELS: u64 = 64 * 1024 * 1024;
pub const MAX_ITEMS: usize = 60;

#[derive(Clone, Debug, Default, Deserialize, Serialize)]
#[serde(default)]
pub struct Item {
    pub url: String,
    pub name: String,
    pub href: String,
    pub width: f64,
    pub height: f64,
}
/// Match the renderer's media-embed allowlist. Other origins need an explicit click.
pub fn automatic_thumbnail(address: &str) -> bool {
    if address.starts_with("data:image/") || address.starts_with("ogpic://chat/") {
        return true;
    }
    static TRUSTED: std::sync::OnceLock<regex::Regex> = std::sync::OnceLock::new();
    TRUSTED.get_or_init(|| regex::Regex::new(r"(?i)^https://(?:[a-z0-9]+\.mm\.bing\.net/th[?/]|th\.bing\.com/th[?/]|i\d?\.ytimg\.com/vi(?:_webp)?/|upload\.wikimedia\.org/wikipedia/|encrypted-tbn\d\.gstatic\.com/images\?)").expect("constant source media allowlist")).is_match(address)
}
pub fn thumbnail_prompt(address: &str) -> String {
    let host = reqwest::Url::parse(address)
        .ok()
        .and_then(|url| url.host_str().map(str::to_owned));
    host.map_or_else(
        || "Load photo".into(),
        |host| format!("Load photo from {host}"),
    )
}
pub fn attachment_items(value: &serde_json::Value) -> Vec<Item> {
    value
        .as_array()
        .into_iter()
        .flatten()
        .filter(|item| item["image"] == true || item["payload"]["type"] == "image")
        .filter_map(|item| {
            let url = item["url"]
                .as_str()
                .filter(|url| !url.is_empty())
                .or_else(|| item["payload"]["url"].as_str())?;
            Some(Item {
                url: url.into(),
                name: item["name"].as_str().unwrap_or("").into(),
                href: String::new(),
                width: item["width"].as_f64().unwrap_or(400.),
                height: item["height"].as_f64().unwrap_or(300.),
            })
        })
        .collect()
}
pub fn message_items(message: &serde_json::Value) -> Vec<Item> {
    let mut items = attachment_items(&message["attachments"]);
    for key in ["nativeGeneratedImages", "images"] {
        if let Some(images) = message[key].as_array() {
            for image in images {
                if let Some(url) = image["url"].as_str() {
                    items.push(Item {
                        url: url.into(),
                        name: image["label"]
                            .as_str()
                            .or_else(|| image["name"].as_str())
                            .unwrap_or("")
                            .into(),
                        href: image["href"].as_str().unwrap_or("").into(),
                        width: image["width"].as_f64().unwrap_or(400.),
                        height: image["height"].as_f64().unwrap_or(300.),
                    });
                }
            }
        }
    }
    let names: Vec<_> = message["attachments"]
        .as_array()
        .into_iter()
        .flatten()
        .filter(|item| item["image"] == true)
        .filter_map(|item| item["name"].as_str())
        .collect();
    let mut image_index = 0;
    for part in message["content"].as_array().into_iter().flatten() {
        let url = part["image_url"]["url"]
            .as_str()
            .or_else(|| part["image_url"].as_str());
        let url = url.map(str::to_owned).or_else(|| {
            (part["type"] == "image" && part["source"]["type"] == "base64")
                .then(|| {
                    Some(format!(
                        "data:{};base64,{}",
                        part["source"]["media_type"].as_str()?,
                        part["source"]["data"].as_str()?
                    ))
                })
                .flatten()
        });
        if let Some(url) = url {
            items.push(Item {
                url,
                name: names.get(image_index).copied().unwrap_or("Photo").into(),
                href: String::new(),
                width: 400.,
                height: 300.,
            });
            image_index += 1;
        }
    }
    if message["role"] == "assistant"
        && let Some(text) = message["text"]
            .as_str()
            .or_else(|| message["content"].as_str())
    {
        let mut link = String::new();
        let mut pending: Option<Item> = None;
        for event in pulldown_cmark::Parser::new(text) {
            use pulldown_cmark::{Event, Tag, TagEnd};
            match event {
                Event::Start(Tag::Link { dest_url, .. }) => link = dest_url.into_string(),
                Event::End(TagEnd::Link) => link.clear(),
                Event::Start(Tag::Image { dest_url, .. })
                    if ["ogpic:", "data:image/", "http://", "https://"]
                        .iter()
                        .any(|prefix| dest_url.starts_with(prefix)) =>
                {
                    pending = Some(Item {
                        url: dest_url.into_string(),
                        href: link.clone(),
                        width: 400.,
                        height: 300.,
                        ..Item::default()
                    });
                }
                Event::Text(text) | Event::Code(text) => {
                    if let Some(item) = pending.as_mut() {
                        item.name.push_str(&text);
                    }
                }
                Event::End(TagEnd::Image) => {
                    if let Some(item) = pending.take() {
                        items.push(item);
                    }
                }
                _ => {}
            }
        }
    }
    let mut seen = std::collections::BTreeSet::new();
    items.retain(|item| seen.insert(item.url.clone()));
    items
}
#[derive(Clone, Copy, Debug, PartialEq, Serialize)]
pub struct Size {
    pub width: f64,
    pub height: f64,
}
#[derive(Clone, Copy, Debug, PartialEq, Serialize)]
pub struct MainTarget {
    pub image: Area,
    pub frame: Area,
}
pub fn main_target(viewport: Size, titlebar: f64, natural: Size) -> MainTarget {
    let top = titlebar + 28.;
    let tall = (viewport.height - top - 28.).max(200.);
    let room_w = (viewport.width - 2. * (28. + 14.)).max(120.);
    let room_h = (tall - 44. - 44.).max(120.);
    let scale = (room_w / natural.width)
        .min(room_h / natural.height)
        .min(2.5);
    let width = natural.width * scale;
    let height = natural.height * scale;
    let frame_w = (width + 28.).max(236_f64.min(viewport.width - 56.));
    let frame_h = 44. + height + 44.;
    let frame_top = top + (tall - frame_h) / 2.;
    MainTarget {
        image: Area {
            x: (viewport.width - width) / 2.,
            y: frame_top + 44.,
            width,
            height,
        },
        frame: Area {
            x: (viewport.width - frame_w) / 2.,
            y: frame_top,
            width: frame_w,
            height: frame_h,
        },
    }
}
pub fn source_link(address: &str) -> Option<(String, String)> {
    let address = if address
        .get(..4)
        .is_some_and(|prefix| prefix.eq_ignore_ascii_case("www."))
    {
        format!("https://{address}")
    } else {
        address.into()
    };
    let url = reqwest::Url::parse(&address).ok()?;
    if !matches!(url.scheme(), "http" | "https") {
        return None;
    }
    static AUTHORITY: std::sync::OnceLock<regex::Regex> = std::sync::OnceLock::new();
    let authority = AUTHORITY.get_or_init(|| {
        regex::Regex::new(
            r"(?i)^(?:[a-z][\w+.-]*://)?(?:[^@/?#\s]*@)?(\[[^\]]*\]|[^/?#:\s]+)(?::(\d+))?",
        )
        .expect("constant source link authority")
    });
    let capture = authority.captures(&address)?;
    let mut host = capture.get(1)?.as_str().to_lowercase();
    host = host.trim_end_matches('.').to_owned();
    if host.starts_with("www.") {
        host = host[4..].into();
    } else if host.starts_with("www")
        && host.as_bytes().get(3).is_some_and(u8::is_ascii_digit)
        && host.as_bytes().get(4) == Some(&b'.')
    {
        host = host[5..].into();
    }
    let mut label = host.clone();
    if let Some(port) = capture.get(2).map(|capture| capture.as_str()) {
        label = format!("{host}:{port}");
    } else if host.contains('.')
        && !host
            .bytes()
            .all(|byte| byte.is_ascii_digit() || byte == b'.')
        && !host.starts_with('[')
        && ![
            "youtu.be", "bit.ly", "goo.gl", "t.co", "g.co", "amzn.to", "lnkd.in", "fb.me", "wa.me",
            "vk.cc", "clck.ru",
        ]
        .contains(&host.as_str())
    {
        let bits: Vec<_> = host.split('.').collect();
        let suffix = bits[bits.len().saturating_sub(2)..].join(".");
        let cut = if bits.len() > 2
            && [
                "co.uk", "org.uk", "ac.uk", "gov.uk", "com.au", "net.au", "org.au", "co.jp",
                "ne.jp", "or.jp", "com.br", "com.cn", "com.tr", "com.ua", "co.kr", "co.in",
                "co.nz", "co.za", "com.mx", "com.ar", "com.sg", "com.hk", "com.tw", "org.ru",
                "msk.ru", "spb.ru", "co.il",
            ]
            .contains(&suffix.as_str())
        {
            2
        } else {
            1
        };
        let rest = bits[..bits.len() - cut].join(".");
        if rest.encode_utf16().count() > 2 {
            label = rest;
        }
    }
    let units: Vec<_> = label.encode_utf16().collect();
    if units.len() > 28 {
        label = format!("…{}", String::from_utf16_lossy(&units[units.len() - 27..]));
    }
    Some((address, label))
}
pub fn maximum(area: Area, zoom: f64) -> Size {
    Size {
        width: (area.width * 0.74 / zoom).floor(),
        height: (area.height * 0.74 / zoom).floor(),
    }
}
pub fn frame(natural: Size, max: Size) -> Size {
    let scale = ((max.width - 28.).max(80.) / natural.width)
        .min((max.height - 110.).max(80.) / natural.height)
        .min(2.5);
    Size {
        width: (natural.width * scale + 28.)
            .max(236_f64.min(max.width))
            .ceil(),
        height: (44. + natural.height * scale + 14. + 52.).ceil(),
    }
}
pub fn placement(area: Area, owner: Area, frame: Size, zoom: f64) -> Area {
    let clamp = |value: f64, low: f64, high: f64| value.max(low).min(high.max(low));
    let round = |value: f64| (value + 0.5).floor();
    let max = maximum(area, zoom);
    let width = clamp(frame.width, 120., max.width) * zoom;
    let height = clamp(frame.height, 120., max.height) * zoom;
    Area {
        x: round(
            clamp(
                owner.x + owner.width / 2. - width / 2.,
                area.x + 8.,
                area.x + area.width - width - 8.,
            ) - 50. * zoom,
        ),
        y: round(
            clamp(
                owner.y + owner.height / 2. - height / 2.,
                area.y + 8.,
                area.y + area.height - height - 8.,
            ) - 30. * zoom,
        ),
        width: round(width + 100. * zoom),
        height: round(height + 100. * zoom),
    }
}
pub fn sanitize(mut items: Vec<Item>) -> Result<Vec<Item>> {
    anyhow::ensure!(
        !items.is_empty() && items.len() <= MAX_ITEMS,
        "A photo stack contains one to sixty images"
    );
    items.retain(|item| !item.url.is_empty());
    anyhow::ensure!(!items.is_empty(), "The photo stack contains no images");
    for item in &mut items {
        item.name = item.name.chars().take(200).collect();
        if !item.width.is_finite() || item.width <= 0. {
            item.width = 400.;
        }
        if !item.height.is_finite() || item.height <= 0. {
            item.height = 300.;
        }
    }
    Ok(items)
}
pub fn sharper(url: &str) -> Option<String> {
    let pattern = regex::Regex::new(r"^https://[\w-]+\.mm\.bing\.net/th\?").unwrap();
    if !pattern.is_match(url) {
        return None;
    }
    let width = regex::Regex::new(r"([?&])w=\d+").unwrap();
    width
        .is_match(url)
        .then(|| width.replace(url, "${1}w=1600").into_owned())
}
pub fn picture_path(profile: &Path, address: &str, active_chat: Option<&str>) -> Result<PathBuf> {
    let rest = address
        .strip_prefix("ogpic://chat/")
        .context("Unsupported picture address")?;
    let (chat, name) = rest.split_once('/').context("Malformed picture address")?;
    anyhow::ensure!(
        chat.len() <= 100
            && !chat.is_empty()
            && chat
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-'),
        "Invalid picture chat"
    );
    anyhow::ensure!(
        active_chat == Some(chat),
        "This picture belongs to another chat"
    );
    let (stem, ext) = name.split_once('.').context("Invalid picture filename")?;
    anyhow::ensure!(
        stem.len() == 20
            && stem
                .bytes()
                .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
            && matches!(ext, "jpg" | "webp"),
        "Invalid picture filename"
    );
    let root = profile.join("pictures");
    for directory in [&root, &root.join(chat)] {
        let meta = std::fs::symlink_metadata(directory)?;
        anyhow::ensure!(
            meta.is_dir() && !meta.file_type().is_symlink(),
            "Picture folders must be owned directories"
        );
    }
    let file = root.join(chat).join(name);
    let meta = std::fs::symlink_metadata(&file)?;
    anyhow::ensure!(
        meta.is_file() && !meta.file_type().is_symlink(),
        "A picture must be a regular owned file"
    );
    Ok(file)
}
fn check_cancel(cancel: &AtomicBool) -> Result<()> {
    anyhow::ensure!(!cancel.load(Ordering::Acquire), "Photo loading cancelled");
    Ok(())
}
fn capped(mut input: impl Read, cancel: &AtomicBool) -> Result<Zeroizing<Vec<u8>>> {
    let mut bytes = Zeroizing::new(Vec::new());
    let mut chunk = [0u8; 65536];
    loop {
        check_cancel(cancel)?;
        let count = input.read(&mut chunk)?;
        if count == 0 {
            return Ok(bytes);
        }
        anyhow::ensure!(
            (bytes.len() + count) as u64 <= MAX_BYTES,
            "Photo exceeds the forty-megabyte limit"
        );
        bytes.extend_from_slice(&chunk[..count]);
    }
}
pub fn bytes(
    profile: &Path,
    active_chat: Option<&str>,
    address: &str,
    key: Option<&SecretKey>,
    cancel: &AtomicBool,
) -> Result<Zeroizing<Vec<u8>>> {
    check_cancel(cancel)?;
    if address.starts_with("ogpic:") {
        let path = picture_path(profile, address, active_chat)?;
        let mut options = std::fs::OpenOptions::new();
        options.read(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            options.custom_flags(nix::libc::O_NOFOLLOW);
        }
        let file = options.open(path)?;
        anyhow::ensure!(
            file.metadata()?.is_file(),
            "A picture must be a regular file"
        );
        let bytes = capped(file, cancel)?;
        return if bytes.starts_with(b"OGPS1") {
            key.context("Unlock the chat to view this picture")?
                .open_media(&bytes)
        } else {
            Ok(bytes)
        };
    }
    if address.starts_with("data:") {
        let (header, encoded) = address
            .split_once(',')
            .context("Malformed photo data URL")?;
        anyhow::ensure!(
            header.starts_with("data:image/") && header.ends_with(";base64"),
            "Only base64 image data is supported"
        );
        anyhow::ensure!(
            encoded.len() as u64 <= MAX_BYTES * 4 / 3 + 8,
            "Photo exceeds the forty-megabyte limit"
        );
        let bytes = Zeroizing::new(STANDARD.decode(encoded)?);
        anyhow::ensure!(
            bytes.len() as u64 <= MAX_BYTES,
            "Photo exceeds the forty-megabyte limit"
        );
        return Ok(bytes);
    }
    let url = reqwest::Url::parse(address)?;
    anyhow::ensure!(
        matches!(url.scheme(), "http" | "https"),
        "Only web and owned chat pictures can be viewed"
    );
    let response = reqwest::blocking::Client::builder()
        .timeout(Duration::from_secs(20))
        .redirect(reqwest::redirect::Policy::limited(5))
        .build()?
        .get(url)
        .send()?
        .error_for_status()?;
    anyhow::ensure!(
        !response
            .content_length()
            .is_some_and(|size| size > MAX_BYTES),
        "Photo exceeds the forty-megabyte limit"
    );
    capped(response, cancel)
}
pub struct Decoded {
    pub frames: Vec<image::Frame>,
    pub natural: Size,
}
pub fn decode(bytes: &[u8], cancel: &AtomicBool) -> Result<Decoded> {
    check_cancel(cancel)?;
    let format = image::guess_format(bytes)?;
    let mut limits = image::Limits::default();
    limits.max_image_width = Some(16384);
    limits.max_image_height = Some(16384);
    limits.max_alloc = Some(MAX_PIXELS * 4);
    let mut frames = match format {
        image::ImageFormat::Gif => {
            let mut decoder = image::codecs::gif::GifDecoder::new(Cursor::new(bytes))?;
            decoder.set_limits(limits)?;
            animation(decoder.into_frames(), cancel)?
        }
        image::ImageFormat::WebP => {
            let mut decoder = image::codecs::webp::WebPDecoder::new(Cursor::new(bytes))?;
            decoder.set_limits(limits)?;
            if decoder.has_animation() {
                animation(decoder.into_frames(), cancel)?
            } else {
                vec![static_frame(decoder)?]
            }
        }
        image::ImageFormat::Png => {
            let mut decoder = image::codecs::png::PngDecoder::new(Cursor::new(bytes))?;
            decoder.set_limits(limits)?;
            if decoder.is_apng()? {
                animation(decoder.apng()?.into_frames(), cancel)?
            } else {
                vec![static_frame(decoder)?]
            }
        }
        _ => {
            let mut reader = image::ImageReader::with_format(Cursor::new(bytes), format);
            reader.limits(limits);
            vec![static_frame(reader.into_decoder()?)?]
        }
    };
    let first = frames.first().context("The photo has no decoded frames")?;
    let natural = Size {
        width: first.buffer().width().into(),
        height: first.buffer().height().into(),
    };
    anyhow::ensure!(
        natural.width * natural.height <= MAX_PIXELS as f64,
        "Photo pixel limit exceeded"
    );
    for frame in &mut frames {
        check_cancel(cancel)?;
        for pixel in frame.buffer_mut().as_chunks_mut::<4>().0 {
            pixel.swap(0, 2);
        } // GPUI renders BGRA.
    }
    Ok(Decoded { frames, natural })
}
fn static_frame(mut decoder: impl ImageDecoder) -> Result<image::Frame> {
    let orientation = decoder.orientation()?;
    let mut image = image::DynamicImage::from_decoder(decoder)?;
    image.apply_orientation(orientation);
    Ok(image::Frame::new(image.into_rgba8()))
}
fn animation(frames: image::Frames<'_>, cancel: &AtomicBool) -> Result<Vec<image::Frame>> {
    let mut output = Vec::new();
    let mut pixels = 0u64;
    for frame in frames {
        check_cancel(cancel)?;
        let frame = frame?;
        pixels = pixels
            .checked_add(u64::from(frame.buffer().width()) * u64::from(frame.buffer().height()))
            .context("Animation size overflow")?;
        anyhow::ensure!(
            pixels <= MAX_PIXELS && output.len() < 4096,
            "Photo animation exceeds the decoder limit"
        );
        output.push(frame);
    }
    Ok(output)
}
pub fn load(
    profile: &Path,
    chat: Option<&str>,
    item: &Item,
    key: Option<&SecretKey>,
    cancel: &AtomicBool,
) -> Result<Decoded> {
    let bytes = bytes(profile, chat, &item.url, key, cancel)?;
    decode(&bytes, cancel)
}
