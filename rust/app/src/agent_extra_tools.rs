//! Native full-agent document, media, image-generation, picture, file-tree, and skill tools.
use crate::{
    attachments::{AttachmentReader, FrameOptions},
    browser_agent::BrowserAgentSession,
    skills::Skills,
    tools,
};
use anyhow::{Context, Result, bail, ensure};
use base64::Engine;
use image::{DynamicImage, ImageFormat, imageops::FilterType};
use regex::Regex;
use reqwest::blocking::Client;
use scraper::{Html, Selector};
use serde_json::{Value, json};
use std::{
    collections::BTreeSet,
    fs,
    io::Cursor,
    path::Path,
    process::Command,
    sync::atomic::{AtomicBool, Ordering},
    time::Duration,
};

const MAX_READ_BYTES: u64 = 20 * 1024 * 1024;
const MAX_IMAGE_BYTES: u64 = 64 * 1024 * 1024;
const MAX_READ_LINES: usize = 2000;
const MAX_READ_CHARS: usize = 200_000;
const MAX_LIST_ENTRIES: usize = 400;
const MAX_VIDEO_VIEW: usize = 24;
const MAX_VIDEO_SAVE: usize = 600;
const MEDIA_PREVIEW_WIDTH: u32 = 720;
const VIEW_IMAGE_SIDE: u32 = 1280;

const HEAVY_DIRS: &[&str] = &[
    "node_modules",
    ".git",
    "__pycache__",
    ".venv",
    "venv",
    ".next",
    ".nuxt",
    ".cache",
    ".idea",
    ".vs",
    ".gradle",
    "target",
    "dist",
    "build",
    "bin",
    "obj",
    "coverage",
];

#[derive(Clone, Debug, Default)]
pub struct ToolReply {
    pub text: String,
    pub images: Vec<Value>,
    pub raw: Value,
}

impl ToolReply {
    pub fn text_only(text: impl Into<String>) -> Self {
        let text = text.into();
        Self {
            raw: json!(text),
            text,
            images: Vec::new(),
        }
    }
}

#[derive(Clone, Debug)]
pub struct MediaEndpoints {
    pub bing_images: String,
    pub youtube_search: String,
    pub search_endpoints: [String; 2],
    pub openai_base: String,
}

impl Default for MediaEndpoints {
    fn default() -> Self {
        Self {
            bing_images: "https://www.bing.com/images/search".into(),
            youtube_search: "https://www.youtube.com/results".into(),
            search_endpoints: [
                "https://html.duckduckgo.com/html/".into(),
                "https://www.bing.com/search".into(),
            ],
            openai_base: "https://api.openai.com".into(),
        }
    }
}

pub fn extra_schemas(has_skills: bool) -> Vec<Value> {
    let mut out = vec![
        json!({
            "type": "function",
            "function": {
                "name": "pdf_pages",
                "description": "Look at pages of a PDF as pictures. The text of a PDF does not carry its photos, charts, drawings, formulas, the layout of its tables, scanned pages or handwriting: they are only there to be seen. One call shows up to 6 pages.",
                "parameters": {
                    "type": "object",
                    "properties": {
                        "path": { "type": "string", "description": "PDF file, relative to the project folder or absolute" },
                        "pages": { "type": "string", "description": "Which pages, counted from 1: \"3\", \"1-4\" or \"2, 5, 9\"" }
                    },
                    "required": ["path", "pages"]
                }
            }
        }),
        json!({
            "type": "function",
            "function": {
                "name": "video_frames",
                "description": "Look inside a video: takes still frames from it and shows them to you as pictures, with the duration, the resolution and whether there is sound. Frames are spread evenly over the whole video or over start to end, or taken at exact times. The built-in decoder reads mp4, mov, webm and mkv with H.264, VP8, VP9 or AV1. Start with a few frames over the whole video, then look closer at the moments that matter. To split a video into image files, pass save_to.",
                "parameters": {
                    "type": "object",
                    "properties": {
                        "path": { "type": "string", "description": "Video file, relative to the project folder or absolute" },
                        "count": { "type": "integer", "description": "How many frames, 8 by default. You see at most 24; with save_to up to 600 are saved" },
                        "start": { "type": "number", "description": "Start of the part to look at, in seconds" },
                        "end": { "type": "number", "description": "End of the part to look at, in seconds" },
                        "times": { "type": "array", "items": { "type": "number" }, "description": "Exact moments in seconds, instead of count" },
                        "save_to": { "type": "string", "description": "Folder to save the frames into as full-size PNG files" }
                    },
                    "required": ["path"]
                }
            }
        }),
        json!({
            "type": "function",
            "function": {
                "name": "find_media",
                "description": "Find pictures or videos on the internet to show in the answer: a dish, a place, a game, a product, someone's work, how a thing is done. For each one it returns a ready line of Markdown to copy into the answer: a picture with the page it is from, or a link to a YouTube video with its name, author and length. The app shows such lines as pictures to leaf through and as video cards with previews.",
                "parameters": {
                    "type": "object",
                    "properties": {
                        "query": { "type": "string", "description": "What to look for, in the language it is found best in" },
                        "kind": { "type": "string", "enum": ["pictures", "videos"], "description": "pictures by default" },
                        "count": { "type": "integer", "description": "How many to return, 6 by default, 12 at most" }
                    },
                    "required": ["query"]
                }
            }
        }),
        json!({
            "type": "function",
            "function": {
                "name": "show_pictures",
                "description": "Show the user pictures in the chat right away and go on working: what you see in the built-in browser (the whole screen, a part of it, or the picture of an element), a picture on the internet by its address, or an image file on this computer. The user may watch the browser panel but cannot look closer there without taking it from you, and does not see it at all while it is closed; these pictures stay in the chat and open large. They go into your answer where you are in it, under the words you have written so far.",
                "parameters": {
                    "type": "object",
                    "properties": {
                        "pictures": {
                            "type": "array",
                            "minItems": 1,
                            "maxItems": 8,
                            "description": "The pictures, shown together in this order. Each comes from one place: ref, or a part of the screen (x, y, width, height), or photos, or url, or path; with none of them, the whole screen of the browser.",
                            "items": {
                                "type": "object",
                                "properties": {
                                    "caption": { "type": "string", "description": "What it shows and why it matters, short, in the user's language" },
                                    "ref": { "type": "integer", "description": "Browser: an element [number] from the latest snapshot" },
                                    "x": { "type": "number" },
                                    "y": { "type": "number" },
                                    "width": { "type": "number" },
                                    "height": { "type": "number" },
                                    "photos": { "type": "integer" },
                                    "url": { "type": "string", "description": "The full address of a picture on the internet" },
                                    "path": { "type": "string", "description": "An image file on this computer: png, jpg, webp, gif, bmp, avif, tiff" }
                                },
                                "required": ["caption"]
                            }
                        }
                    },
                    "required": ["pictures"]
                }
            }
        }),
        json!({
            "type": "function",
            "function": {
                "name": "generate_image",
                "description": "Generate a picture with the user's OpenAI key (gpt-image-1), or edit a reference picture in the project folder; it comes back in the reply. Without an OpenAI key in Settings, say so and stop.",
                "parameters": {
                    "type": "object",
                    "properties": {
                        "prompt": { "type": "string", "description": "What the picture should show" },
                        "size": { "type": "string", "description": "1024x1024, 1024x1792 or 1792x1024" },
                        "ref": { "type": "string", "description": "Optional reference picture path in the folder to edit" }
                    }
                }
            }
        }),
    ];
    if has_skills {
        out.push(json!({
            "type": "function",
            "function": {
                "name": "skill",
                "description": "Skills: folders of instructions for kinds of tasks, in the Agent Skills format other agents use too. The ones you can use come in a note from the app. use: load the instructions of a skill by its name, before you start a task that fits it; you get them with the folder of the skill and its other files. add: put in a new skill from a link the user gave or asked for: a GitHub folder or repository, a .zip or .skill file, or a SKILL.md. It is ready in every chat at once.",
                "parameters": {
                    "type": "object",
                    "properties": {
                        "action": { "type": "string", "enum": ["use", "add"] },
                        "name": { "type": "string", "description": "For use: the name of the skill, as in the note. For add: which skill, when the link holds several" },
                        "url": { "type": "string", "description": "For add: the link to the skill" }
                    },
                    "required": ["action"]
                }
            }
        }));
    }
    out
}

pub fn format_size(bytes: u64) -> String {
    if bytes < 1024 {
        format!("{bytes} B")
    } else if bytes < 1024 * 1024 {
        format!("{:.1} KB", bytes as f64 / 1024.0)
    } else {
        format!("{:.1} MB", bytes as f64 / (1024.0 * 1024.0))
    }
}

/// Port of `AgentTools.runs(numbers)`: `[1,2,3,7,9,10]` -> `"1–3, 7, 9–10"`.
pub fn format_runs(numbers: &[u32]) -> String {
    let mut out = Vec::new();
    let mut k = 0usize;
    while k < numbers.len() {
        let mut end = k;
        while end + 1 < numbers.len() && numbers[end + 1] == numbers[end] + 1 {
            end += 1;
        }
        if end > k {
            out.push(format!("{}–{}", numbers[k], numbers[end]));
        } else {
            out.push(numbers[k].to_string());
        }
        k = end + 1;
    }
    out.join(", ")
}

/// Parse `"3"`, `"1-4"`, `"2, 5, 9"` into sorted unique 1-based page numbers (at most 6).
pub fn parse_page_spec(spec: &str) -> Result<(Vec<u32>, bool)> {
    let mut pages = BTreeSet::new();
    for part in spec.split(',') {
        let part = part.trim();
        if part.is_empty() {
            continue;
        }
        if let Some((a, b)) = part.split_once('-') {
            let start: u32 = a.trim().parse().context("Invalid PDF page range start")?;
            let end: u32 = b.trim().parse().context("Invalid PDF page range end")?;
            ensure!(start >= 1 && end >= start, "Invalid PDF page range {part}");
            for p in start..=end {
                pages.insert(p);
                if pages.len() > 256 {
                    break;
                }
            }
        } else {
            let p: u32 = part.parse().context("Invalid PDF page number")?;
            ensure!(p >= 1, "PDF pages are numbered from 1");
            pages.insert(p);
        }
    }
    ensure!(!pages.is_empty(), "No PDF pages specified");
    let total_requested = pages.len();
    let limited = total_requested > 6;
    let selected: Vec<u32> = pages.into_iter().take(6).collect();
    Ok((selected, limited))
}

fn is_image_ext(path: &Path) -> bool {
    path.extension()
        .and_then(|e| e.to_str())
        .map(|e| e.to_ascii_lowercase())
        .is_some_and(|e| {
            matches!(
                e.as_str(),
                "png" | "jpg" | "jpeg" | "jfif" | "pjpeg" | "webp" | "gif" | "bmp" | "ico" | "avif"
            )
        })
}

fn is_pdf_ext(path: &Path) -> bool {
    path.extension()
        .and_then(|e| e.to_str())
        .is_some_and(|e| e.eq_ignore_ascii_case("pdf"))
}

fn encode_webp_resized(img: &DynamicImage, max_side: u32) -> Result<(String, u32, u32)> {
    let w = img.width();
    let h = img.height();
    let scaled = if w.max(h) > max_side && max_side > 0 {
        let ratio = max_side as f64 / w.max(h) as f64;
        let nw = ((w as f64 * ratio).round() as u32).max(1);
        let nh = ((h as f64 * ratio).round() as u32).max(1);
        img.resize_exact(nw, nh, FilterType::Lanczos3)
    } else {
        img.clone()
    };
    let mut buf = Cursor::new(Vec::new());
    scaled.write_to(&mut buf, ImageFormat::WebP)?;
    let b64 = base64::engine::general_purpose::STANDARD.encode(buf.into_inner());
    Ok((format!("data:image/webp;base64,{b64}"), w, h))
}

fn decode_text_with_fallback(bytes: &[u8]) -> String {
    let slice = if bytes.starts_with(&[0xef, 0xbb, 0xbf]) {
        &bytes[3..]
    } else {
        bytes
    };
    let lossy = String::from_utf8_lossy(slice);
    let broken = lossy.matches('\u{FFFD}').count();
    if broken > 8 && broken > lossy.len() / 500 {
        return decode_windows_1251(slice);
    }
    lossy.into_owned()
}

fn decode_windows_1251(bytes: &[u8]) -> String {
    const HIGH: [char; 128] = [
        '\u{0402}', '\u{0403}', '\u{201A}', '\u{0453}', '\u{201E}', '\u{2026}', '\u{2020}',
        '\u{2021}', '\u{20AC}', '\u{2030}', '\u{0409}', '\u{2039}', '\u{040A}', '\u{040C}',
        '\u{040B}', '\u{040F}', '\u{0452}', '\u{2018}', '\u{2019}', '\u{201C}', '\u{201D}',
        '\u{2022}', '\u{2013}', '\u{2014}', '\u{FFFD}', '\u{2122}', '\u{0459}', '\u{203A}',
        '\u{045A}', '\u{045C}', '\u{045B}', '\u{045F}', '\u{00A0}', '\u{040E}', '\u{045E}',
        '\u{0408}', '\u{00A4}', '\u{0490}', '\u{00A6}', '\u{00A7}', '\u{0401}', '\u{00A9}',
        '\u{0404}', '\u{00AB}', '\u{00AC}', '\u{00AD}', '\u{00AE}', '\u{0407}', '\u{00B0}',
        '\u{00B1}', '\u{0406}', '\u{0456}', '\u{0491}', '\u{00B5}', '\u{00B6}', '\u{00B7}',
        '\u{0451}', '\u{2116}', '\u{0454}', '\u{00BB}', '\u{0458}', '\u{0405}', '\u{0455}',
        '\u{0457}', '\u{0410}', '\u{0411}', '\u{0412}', '\u{0413}', '\u{0414}', '\u{0415}',
        '\u{0416}', '\u{0417}', '\u{0418}', '\u{0419}', '\u{041A}', '\u{041B}', '\u{041C}',
        '\u{041D}', '\u{041E}', '\u{041F}', '\u{0420}', '\u{0421}', '\u{0422}', '\u{0423}',
        '\u{0424}', '\u{0425}', '\u{0426}', '\u{0427}', '\u{0428}', '\u{0429}', '\u{042A}',
        '\u{042B}', '\u{042C}', '\u{042D}', '\u{042E}', '\u{042F}', '\u{0430}', '\u{0431}',
        '\u{0432}', '\u{0433}', '\u{0434}', '\u{0435}', '\u{0436}', '\u{0437}', '\u{0438}',
        '\u{0439}', '\u{043A}', '\u{043B}', '\u{043C}', '\u{043D}', '\u{043E}', '\u{043F}',
        '\u{0440}', '\u{0441}', '\u{0442}', '\u{0443}', '\u{0444}', '\u{0445}', '\u{0446}',
        '\u{0447}', '\u{0448}', '\u{0449}', '\u{044A}', '\u{044B}', '\u{044C}', '\u{044D}',
        '\u{044E}', '\u{044F}',
    ];
    bytes
        .iter()
        .map(|&b| {
            if b < 0x80 {
                b as char
            } else {
                HIGH[(b - 0x80) as usize]
            }
        })
        .collect()
}

/// Source `read_file` supporting text (with Windows-1251 fallback), images, and PDF text.
pub fn read_file_multimodal(args: &Value, cwd: &Path, private_root: &Path) -> Result<ToolReply> {
    let given = args
        .get("path")
        .and_then(Value::as_str)
        .context("path must be a string")?;
    let path = tools::resolve_file(cwd, private_root, given)?;
    let meta = fs::metadata(&path)?;
    if meta.is_dir() {
        return Ok(ToolReply::text_only(format!(
            "{given} is a folder, use list_files"
        )));
    }
    if is_image_ext(&path) {
        if meta.len() > MAX_IMAGE_BYTES {
            let name = path
                .file_name()
                .map(|n| n.to_string_lossy().into_owned())
                .unwrap_or_else(|| given.to_owned());
            return Ok(ToolReply::text_only(format!(
                "{name} is too big to look at"
            )));
        }
        let bytes = fs::read(&path)?;
        let img = image::load_from_memory(&bytes)
            .with_context(|| format!("{} can't be decoded as an image", path.display()))?;
        let (url, width, height) = encode_webp_resized(&img, VIEW_IMAGE_SIDE)?;
        let size = format_size(meta.len());
        let text = format!(
            "Image {}, {width}×{height}, {size}. It follows as a picture.",
            path.display()
        );
        return Ok(ToolReply {
            text,
            images: vec![json!({"label": path.display().to_string(), "url": url})],
            raw: json!({"path": path, "width": width, "height": height, "size": size}),
        });
    }

    let (full_text, pdf_pages) = if is_pdf_ext(&path) {
        let reader = AttachmentReader::new(vec![private_root.to_path_buf()]);
        let att = reader.read(&path);
        let pages = att.payload.pages;
        if att.payload.text.trim().is_empty() {
            let page_note = if pages > 0 {
                format!(" ({pages} {})", if pages == 1 { "page" } else { "pages" })
            } else {
                String::new()
            };
            return Ok(ToolReply::text_only(format!(
                "{given}{page_note} has no text in it: its pages are pictures, such as scans. Look at them with pdf_pages."
            )));
        }
        (att.payload.text, Some(pages))
    } else {
        if meta.len() > MAX_READ_BYTES {
            return Ok(ToolReply::text_only(format!(
                "{given} is {}, too big to read at once.",
                format_size(meta.len())
            )));
        }
        let bytes = fs::read(&path)?;
        if bytes.iter().take(8000).any(|&b| b == 0) {
            let size = format_size(meta.len());
            return Ok(ToolReply::text_only(format!(
                "This is a binary file ({size}), it can't be shown as text."
            )));
        }
        (decode_text_with_fallback(&bytes), None)
    };

    let lines: Vec<&str> = full_text
        .split('\n')
        .map(|l| l.strip_suffix('\r').unwrap_or(l))
        .collect();
    let total = lines.len();
    let start = args
        .get("offset")
        .and_then(Value::as_u64)
        .unwrap_or(1)
        .max(1) as usize;
    let count = args
        .get("limit")
        .and_then(Value::as_u64)
        .unwrap_or(MAX_READ_LINES as u64)
        .clamp(1, MAX_READ_LINES as u64) as usize;
    let slice: Vec<&str> = lines.iter().skip(start - 1).take(count).copied().collect();
    let end = start - 1 + slice.len();
    let joined = slice.join("\n");
    let (text, cut) = if joined.chars().count() > MAX_READ_CHARS {
        (
            joined.chars().take(MAX_READ_CHARS).collect::<String>(),
            true,
        )
    } else {
        (joined, false)
    };
    let partial = start > 1 || end < total;
    let pdf_head = pdf_pages
        .map(|p| {
            format!(
                "[The text of a PDF of {p} {}. Its pictures, charts, formulas and the look of its pages are seen with pdf_pages.]\n",
                if p == 1 { "page" } else { "pages" }
            )
        })
        .unwrap_or_default();
    let range_head = if partial {
        format!("[Lines {start}–{end} of {total}]\n")
    } else {
        String::new()
    };
    let body = if text.is_empty() {
        "(empty file)"
    } else {
        text.as_str()
    };
    let tail = if cut {
        "\n[Cut here, the lines are too long. Read a smaller range.]"
    } else {
        ""
    };
    Ok(ToolReply {
        text: format!("{pdf_head}{range_head}{body}{tail}"),
        images: Vec::new(),
        raw: json!({"path": path, "start": start, "end": end, "total": total, "cut": cut, "pdf": pdf_pages}),
    })
}

/// Source `list_files` matching `desktop/tools.js:326-350`.
pub fn list_files_tree(args: &Value, cwd: &Path, private_root: &Path) -> Result<ToolReply> {
    let given = args.get("path").and_then(Value::as_str).unwrap_or(".");
    let root = tools::resolve_file(
        cwd,
        private_root,
        if given.is_empty() { "." } else { given },
    )?;
    let limit = args
        .get("depth")
        .and_then(Value::as_u64)
        .unwrap_or(2)
        .clamp(1, 6) as usize;
    let mut lines = Vec::new();
    let mut count = 0usize;
    let mut more = false;
    walk_tree(&root, 1, limit, "", &mut lines, &mut count, &mut more)?;
    let body = if lines.is_empty() {
        "(empty folder)".to_owned()
    } else {
        lines.join("\n")
    };
    let tail = if more {
        "\n[More entries not shown. List a subfolder.]"
    } else {
        ""
    };
    Ok(ToolReply {
        text: format!("{}\n{body}{tail}", root.display()),
        images: Vec::new(),
        raw: json!({"path": root, "count": count, "more": more}),
    })
}

fn walk_tree(
    folder: &Path,
    level: usize,
    limit: usize,
    indent: &str,
    lines: &mut Vec<String>,
    count: &mut usize,
    more: &mut bool,
) -> Result<()> {
    let mut entries = fs::read_dir(folder)?.collect::<std::io::Result<Vec<_>>>()?;
    entries.sort_by(|a, b| {
        let ad = a.file_type().is_ok_and(|t| t.is_dir());
        let bd = b.file_type().is_ok_and(|t| t.is_dir());
        bd.cmp(&ad).then_with(|| a.file_name().cmp(&b.file_name()))
    });
    for entry in entries {
        if *count >= MAX_LIST_ENTRIES {
            *more = true;
            return Ok(());
        }
        *count += 1;
        let name = entry.file_name().to_string_lossy().into_owned();
        let is_dir = entry.file_type().is_ok_and(|t| t.is_dir());
        if is_dir {
            let heavy = HEAVY_DIRS.contains(&name.to_ascii_lowercase().as_str());
            let note = if heavy && level < limit {
                "  (not expanded)"
            } else {
                ""
            };
            lines.push(format!("{indent}{name}/{note}"));
            if !heavy && level < limit {
                let next_indent = format!("{indent}  ");
                if walk_tree(
                    &entry.path(),
                    level + 1,
                    limit,
                    &next_indent,
                    lines,
                    count,
                    more,
                )
                .is_err()
                {
                    lines.push(format!("{next_indent}(can't be read)"));
                }
            }
        } else {
            let size = fs::metadata(entry.path())
                .map(|m| format!("  {}", format_size(m.len())))
                .unwrap_or_default();
            lines.push(format!("{indent}{name}{size}"));
        }
    }
    Ok(())
}

/// Source `pdf_pages` tool.
pub fn pdf_pages_tool(args: &Value, cwd: &Path, private_root: &Path) -> Result<ToolReply> {
    let given = args
        .get("path")
        .and_then(Value::as_str)
        .context("path must be a string")?;
    let spec = args
        .get("pages")
        .and_then(Value::as_str)
        .context("pages must be a string")?;
    let path = tools::resolve_file(cwd, private_root, given)?;
    if path.is_dir() {
        return Ok(ToolReply::text_only(format!("{given} is a folder")));
    }
    if !is_pdf_ext(&path) {
        return Ok(ToolReply::text_only(format!(
            "{given} is not a PDF. Images are looked at with read_file, videos with video_frames."
        )));
    }
    let (pages, limited) = parse_page_spec(spec)?;
    let reader = AttachmentReader::new(vec![private_root.to_path_buf()]);
    let total_pages = reader
        .read(&path)
        .payload
        .pages
        .max(*pages.iter().max().unwrap_or(&1));
    let rendered = reader.pdf_pages(&path, &pages)?;
    let shown: Vec<u32> = rendered.iter().map(|p| p.page).collect();
    let name = path
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_else(|| given.to_owned());
    let mut lines = vec![format!(
        "{}: {total_pages} {}.",
        path.display(),
        if total_pages == 1 { "page" } else { "pages" }
    )];
    if limited {
        lines.push("One call shows 6 pages at most; ask for the others in another call.".into());
    }
    lines.push(format!(
        "{} {} {}.",
        if shown.len() == 1 { "Page" } else { "Pages" },
        format_runs(&shown),
        if shown.len() == 1 {
            "follows as a picture"
        } else {
            "follow as pictures"
        }
    ));
    let images = rendered
        .into_iter()
        .map(|p| json!({"label": format!("Page {} of {name}", p.page), "url": p.url}))
        .collect();
    Ok(ToolReply {
        text: lines.join("\n"),
        images,
        raw: json!({"path": path, "count": total_pages, "limited": limited}),
    })
}

/// Source `video_frames` tool (up to 24 preview frames + up to 600 full PNGs into `save_to`).
pub fn video_frames_tool(args: &Value, cwd: &Path, private_root: &Path) -> Result<ToolReply> {
    let given = args
        .get("path")
        .and_then(Value::as_str)
        .context("path must be a string")?;
    let path = tools::resolve_file(cwd, private_root, given)?;
    let save_to_raw = args
        .get("save_to")
        .and_then(Value::as_str)
        .unwrap_or("")
        .trim();
    let save_dir = if !save_to_raw.is_empty() {
        Some(tools::resolve_file(cwd, private_root, save_to_raw)?)
    } else {
        None
    };

    let times_arg: Vec<f64> = args
        .get("times")
        .and_then(Value::as_array)
        .map(|arr| arr.iter().filter_map(Value::as_f64).collect())
        .unwrap_or_default();
    let count_arg = args.get("count").and_then(Value::as_u64).unwrap_or(8) as usize;
    let start_arg = args.get("start").and_then(Value::as_f64);
    let end_arg = args.get("end").and_then(Value::as_f64);

    let reader = AttachmentReader::new(vec![private_root.to_path_buf()]);
    let opts = FrameOptions {
        count: count_arg.clamp(1, MAX_VIDEO_VIEW),
        start: start_arg,
        end: end_arg,
        times: times_arg.clone(),
        side: VIEW_IMAGE_SIDE,
    };
    let res = reader.video_frames(&path, &opts)?;

    let mut saved_info: Option<(String, usize, String, String)> = None;
    let mut limited = if !times_arg.is_empty() {
        times_arg.len() > MAX_VIDEO_VIEW
    } else {
        count_arg > MAX_VIDEO_VIEW
    };

    if let Some(dir) = &save_dir {
        fs::create_dir_all(dir)?;
        let asked = if !times_arg.is_empty() {
            times_arg.len()
        } else {
            count_arg.max(1)
        };
        limited = asked > MAX_VIDEO_SAVE;
        let last = (res.duration - 0.01).max(0.0);
        let moments: Vec<f64> = if !times_arg.is_empty() {
            let mut list: Vec<f64> = times_arg
                .iter()
                .copied()
                .filter(|t| t.is_finite())
                .map(|t| t.clamp(0.0, last))
                .collect();
            list.sort_by(f64::total_cmp);
            list.dedup();
            list.truncate(MAX_VIDEO_SAVE);
            list
        } else {
            let s = start_arg.unwrap_or(0.0).clamp(0.0, res.duration);
            let e = end_arg.unwrap_or(res.duration).clamp(s, res.duration);
            let n = count_arg.clamp(1, MAX_VIDEO_SAVE);
            if e - s < 0.001 {
                vec![s.min(last)]
            } else {
                (0..n)
                    .map(|k| (s + (k as f64 + 0.5) * (e - s) / n as f64).clamp(0.0, last))
                    .collect()
            }
        };
        let digits = moments.len().to_string().len().max(3);
        let mut names = Vec::with_capacity(moments.len());
        for (k, &t) in moments.iter().enumerate() {
            let fname = format!("frame_{:0width$}_{:.2}s.png", k + 1, t, width = digits);
            let out_path = dir.join(&fname);
            let status = Command::new("ffmpeg")
                .args([
                    "-y",
                    "-v",
                    "error",
                    "-ss",
                    &format!("{t:.3}"),
                    "-i",
                    &path.to_string_lossy(),
                    "-frames:v",
                    "1",
                    "-f",
                    "image2",
                ])
                .arg(&out_path)
                .status()
                .context("Failed to spawn ffmpeg for video_frames save_to")?;
            ensure!(status.success(), "ffmpeg failed saving frame {fname}");
            names.push(fname);
        }
        saved_info = Some((
            dir.display().to_string(),
            names.len(),
            names.first().cloned().unwrap_or_default(),
            names.last().cloned().unwrap_or_default(),
        ));
    }

    let sound = if res.audio {
        ", with sound"
    } else {
        ", no sound"
    };
    let mut lines = vec![format!(
        "{}: {:.2} s, {}×{}{sound}.",
        res.path, res.duration, res.width, res.height
    )];
    if let Some((folder, count, first, last)) = &saved_info {
        lines.push(format!(
            "Saved {count} frames as PNG files into {folder}, from {first} to {last}."
        ));
    }
    if limited {
        lines.push(format!(
            "That is the most frames one call can take{}.",
            if save_dir.is_some() {
                ""
            } else {
                " without save_to"
            }
        ));
    }
    if !res.frames.is_empty() {
        let times_str = res
            .frames
            .iter()
            .map(|f| format!("{:.2} s", f.time))
            .collect::<Vec<_>>()
            .join(", ");
        lines.push(format!(
            "{} frames at {times_str} follow as pictures.",
            res.frames.len()
        ));
    }
    let images = res
        .frames
        .iter()
        .map(|f| json!({"label": format!("Frame at {:.2} s", f.time), "url": f.url}))
        .collect();
    Ok(ToolReply {
        text: lines.join("\n"),
        images,
        raw: json!({"path": res.path, "duration": res.duration, "width": res.width, "height": res.height}),
    })
}

fn clean_ws(text: &str) -> String {
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

fn link_name(text: &str) -> String {
    clean_ws(text)
        .replace('[', "(")
        .replace(']', ")")
        .replace('\n', " ")
}

fn link_address(url: &str) -> String {
    url.replace('(', "%28")
        .replace(')', "%29")
        .replace(' ', "%20")
}

fn http_get_text(url: &str, cancel: &AtomicBool) -> Result<String> {
    ensure!(!cancel.load(Ordering::Acquire), "Request cancelled");
    let parsed = reqwest::Url::parse(url).context("Invalid URL")?;
    ensure!(
        matches!(parsed.scheme(), "http" | "https"),
        "Only http and https addresses can be opened"
    );
    ensure!(
        !is_metadata_host(parsed.host_str().unwrap_or("")),
        "Metadata host blocked"
    );
    let client = Client::builder().timeout(Duration::from_secs(30)).build()?;
    let resp = client
        .get(parsed)
        .header(
            "User-Agent",
            "Mozilla/5.0 (X11; Linux x86_64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/131.0.0.0 Safari/537.36",
        )
        .send()?;
    Ok(resp.text()?)
}

/// Source `find_media` tool (`src/agent/agent-tools.js:907-981`).
pub fn find_media_tool(
    args: &Value,
    endpoints: &MediaEndpoints,
    cancel: &AtomicBool,
) -> Result<ToolReply> {
    let query = args
        .get("query")
        .and_then(Value::as_str)
        .unwrap_or("")
        .trim();
    if query.is_empty() {
        return Ok(ToolReply::text_only("Error: query is empty"));
    }
    let kind = args
        .get("kind")
        .and_then(Value::as_str)
        .unwrap_or("pictures");
    let count = args
        .get("count")
        .and_then(Value::as_u64)
        .unwrap_or(6)
        .clamp(1, 12) as usize;
    let encoded = percent_encoding::utf8_percent_encode(query, percent_encoding::NON_ALPHANUMERIC)
        .to_string();

    if kind == "videos" {
        let yt_url = format!("{}?search_query={encoded}", endpoints.youtube_search);
        let html = http_get_text(&yt_url, cancel)?;
        let mut videos = parse_youtube_videos(&html);
        if videos.is_empty() {
            let yt_id_re = Regex::new(
                r"(?:youtube\.com/watch\?(?:[^#\s]*&)?v=|youtu\.be/)([\w-]{11})(?:$|[^A-Za-z0-9_-])",
            )
            .unwrap();
            let q_text = format!("{query} site:youtube.com");
            let q2 =
                percent_encoding::utf8_percent_encode(&q_text, percent_encoding::NON_ALPHANUMERIC)
                    .to_string();
            for base in &endpoints.search_endpoints {
                let sep = if base.contains('?') { '&' } else { '?' };
                if let Ok(page) = http_get_text(&format!("{base}{sep}q={q2}"), cancel) {
                    let doc = Html::parse_document(&page);
                    if let Ok(sel) = Selector::parse("a[href]") {
                        for el in doc.select(&sel) {
                            let href = el.value().attr("href").unwrap_or("");
                            if let Some(cap) = yt_id_re.captures(href) {
                                let id = cap[1].to_owned();
                                if !videos.iter().any(|v| v.id == id) {
                                    videos.push(YtVideo {
                                        id,
                                        title: clean_ws(&el.text().collect::<String>()),
                                        by: String::new(),
                                        time: String::new(),
                                        views: String::new(),
                                        when: String::new(),
                                    });
                                }
                            }
                        }
                    }
                    if !videos.is_empty() {
                        break;
                    }
                }
            }
        }
        if videos.is_empty() {
            return Ok(ToolReply::text_only(format!(
                "No videos were found for {query}"
            )));
        }
        videos.truncate(count);
        let lines: Vec<String> = videos
            .iter()
            .map(|v| {
                let parts = [&v.title, &v.by, &v.time]
                    .into_iter()
                    .filter(|s| !s.is_empty())
                    .map(String::as_str)
                    .collect::<Vec<_>>()
                    .join(" · ");
                format!(
                    "[{}](https://www.youtube.com/watch?v={})",
                    link_name(&parts),
                    v.id
                )
            })
            .collect();
        let watched: Vec<String> = videos
            .iter()
            .map(|v| {
                [&v.views, &v.when]
                    .into_iter()
                    .filter(|s| !s.is_empty())
                    .map(String::as_str)
                    .collect::<Vec<_>>()
                    .join(", ")
            })
            .collect();
        let mut out = vec![
            format!(
                "Videos for “{query}”, one on a line: its name, who made it and how long it is. To show a video, copy its line into the answer exactly as it is, alone on a line."
            ),
            lines.join("\n"),
        ];
        if watched.iter().any(|w| !w.is_empty()) {
            let summary = watched
                .iter()
                .enumerate()
                .map(|(k, w)| format!("{}) {}", k + 1, if w.is_empty() { "unknown" } else { w }))
                .collect::<Vec<_>>()
                .join("; ");
            out.push(format!(
                "How many times each was watched and when it came out, in the same order: {summary}."
            ));
        }
        return Ok(ToolReply::text_only(out.join("\n\n")));
    }

    let bing_url = format!("{}?q={encoded}&form=HDRSC3", endpoints.bing_images);
    let html = http_get_text(&bing_url, cancel)?;
    let pics = parse_bing_pictures(&html);
    if pics.is_empty() {
        return Ok(ToolReply::text_only(format!(
            "No pictures were found for {query}"
        )));
    }
    let lines: Vec<String> = pics
        .into_iter()
        .take(count)
        .map(|p| {
            format!(
                "[![{}]({}&w={MEDIA_PREVIEW_WIDTH}&rs=1&p=0)]({})",
                link_name(&p.title),
                p.preview,
                link_address(&p.page)
            )
        })
        .collect();
    Ok(ToolReply::text_only(format!(
        "Pictures for “{query}”, one on a line: its name, its address and the page it is from. To show pictures, copy the lines you choose into the answer exactly as they are, one under another with nothing between them.\n\n{}",
        lines.join("\n")
    )))
}

struct BingPicture {
    title: String,
    preview: String,
    page: String,
}

fn parse_bing_pictures(html: &str) -> Vec<BingPicture> {
    let preview_re = Regex::new(r"^https://[\w-]+\.mm\.bing\.net/th\?").unwrap();
    let doc = Html::parse_document(html);
    let Ok(sel) = Selector::parse("a.iusc[m]") else {
        return Vec::new();
    };
    let mut seen = BTreeSet::new();
    let mut out = Vec::new();
    for node in doc.select(&sel) {
        let Some(raw) = node.value().attr("m") else {
            continue;
        };
        let Ok(m) = serde_json::from_str::<Value>(raw) else {
            continue;
        };
        let preview = m.get("turl").and_then(Value::as_str).unwrap_or("");
        let page = m.get("purl").and_then(Value::as_str).unwrap_or("");
        let title = clean_ws(m.get("t").and_then(Value::as_str).unwrap_or(""));
        if preview_re.is_match(preview)
            && (page.starts_with("http://") || page.starts_with("https://"))
            && seen.insert(preview.to_owned())
        {
            out.push(BingPicture {
                title,
                preview: preview.to_owned(),
                page: page.to_owned(),
            });
        }
    }
    out
}

struct YtVideo {
    id: String,
    title: String,
    by: String,
    time: String,
    views: String,
    when: String,
}

fn parse_youtube_videos(html: &str) -> Vec<YtVideo> {
    let marker = "var ytInitialData = ";
    let Some(from) = html.find(marker) else {
        return Vec::new();
    };
    let rest = &html[from + marker.len()..];
    let Some(to) = rest.find(";</script>") else {
        return Vec::new();
    };
    let Ok(data) = serde_json::from_str::<Value>(&rest[..to]) else {
        return Vec::new();
    };
    let mut found = Vec::new();
    let mut seen = BTreeSet::new();
    walk_yt(&data, 0, &mut seen, &mut found);
    found
}

fn yt_words(part: &Value) -> String {
    if let Some(s) = part.get("simpleText").and_then(Value::as_str) {
        return clean_ws(s);
    }
    if let Some(runs) = part.get("runs").and_then(Value::as_array) {
        let joined: String = runs
            .iter()
            .filter_map(|r| r.get("text").and_then(Value::as_str))
            .collect();
        return clean_ws(&joined);
    }
    String::new()
}

fn walk_yt(node: &Value, depth: usize, seen: &mut BTreeSet<String>, out: &mut Vec<YtVideo>) {
    if depth > 48 {
        return;
    }
    if let Some(obj) = node.as_object() {
        if let Some(video) = obj.get("videoRenderer").and_then(Value::as_object) {
            let id = video.get("videoId").and_then(Value::as_str).unwrap_or("");
            if id.len() == 11
                && id
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-')
            {
                let title = video.get("title").map(yt_words).unwrap_or_default();
                if !title.is_empty() && seen.insert(id.to_owned()) {
                    out.push(YtVideo {
                        id: id.to_owned(),
                        title,
                        by: video.get("ownerText").map(yt_words).unwrap_or_default(),
                        time: video.get("lengthText").map(yt_words).unwrap_or_default(),
                        views: video
                            .get("shortViewCountText")
                            .map(yt_words)
                            .filter(|s| !s.is_empty())
                            .or_else(|| video.get("viewCountText").map(yt_words))
                            .unwrap_or_default(),
                        when: video
                            .get("publishedTimeText")
                            .map(yt_words)
                            .unwrap_or_default(),
                    });
                }
                return;
            }
        }
        for value in obj.values() {
            walk_yt(value, depth + 1, seen, out);
        }
    } else if let Some(arr) = node.as_array() {
        for value in arr {
            walk_yt(value, depth + 1, seen, out);
        }
    }
}

/// Source `generate_image` (`desktop/images.js`).
pub fn generate_image_tool(
    args: &Value,
    openai_key: &str,
    base_url: &str,
    cwd: &Path,
    private_root: &Path,
) -> Result<ToolReply> {
    if openai_key.trim().is_empty() {
        bail!("Image generation needs an OpenAI API key in Settings → Providers.");
    }
    let prompt = args
        .get("prompt")
        .and_then(Value::as_str)
        .unwrap_or("")
        .trim();
    if prompt.is_empty() {
        bail!("A prompt is needed to generate an image.");
    }
    let size = match args
        .get("size")
        .and_then(Value::as_str)
        .unwrap_or("1024x1024")
    {
        s @ ("1024x1024" | "1024x1792" | "1792x1024") => s,
        _ => "1024x1024",
    };
    let base = base_url.trim_end_matches('/');
    let client = Client::builder()
        .timeout(Duration::from_secs(120))
        .build()?;
    let ref_path = args.get("ref").and_then(Value::as_str).unwrap_or("").trim();

    let resp = if !ref_path.is_empty() {
        let root = fs::canonicalize(cwd).context("Working folder does not exist")?;
        let full = tools::resolve(cwd, private_root, ref_path)?;
        ensure!(
            full.starts_with(&root),
            "The reference picture {ref_path} is outside the working folder."
        );
        let ext = full
            .extension()
            .and_then(|e| e.to_str())
            .map(|e| e.to_ascii_lowercase())
            .unwrap_or_default();
        ensure!(
            matches!(ext.as_str(), "png" | "jpg" | "jpeg" | "webp"),
            "The reference picture {ref_path} is not a PNG, JPEG or WebP image."
        );
        let bytes = fs::read(&full)
            .with_context(|| format!("The reference picture {ref_path} could not be read."))?;
        ensure!(
            bytes.len() <= 25 * 1024 * 1024,
            "The reference picture {ref_path} is larger than 25 MB."
        );
        let boundary = format!("----scoria-img-{}", uuid::Uuid::new_v4().simple());
        let mut body = Vec::new();
        for (field, value) in [("model", "gpt-image-1"), ("prompt", prompt), ("size", size)] {
            body.extend_from_slice(
                format!(
                    "--{boundary}\r\nContent-Disposition: form-data; name=\"{field}\"\r\n\r\n{value}\r\n"
                )
                .as_bytes(),
            );
        }
        let filename = full
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_else(|| "image.png".into());
        body.extend_from_slice(
            format!(
                "--{boundary}\r\nContent-Disposition: form-data; name=\"image\"; filename=\"{filename}\"\r\nContent-Type: image/png\r\n\r\n"
            )
            .as_bytes(),
        );
        body.extend_from_slice(&bytes);
        body.extend_from_slice(format!("\r\n--{boundary}--\r\n").as_bytes());
        client
            .post(format!("{base}/v1/images/edits"))
            .bearer_auth(openai_key.trim())
            .header(
                "Content-Type",
                format!("multipart/form-data; boundary={boundary}"),
            )
            .body(body)
            .send()?
    } else {
        client
            .post(format!("{base}/v1/images/generations"))
            .bearer_auth(openai_key.trim())
            .json(&json!({
                "model": "gpt-image-1",
                "prompt": prompt,
                "size": size,
                "n": 1
            }))
            .send()?
    };

    let status = resp.status();
    let text = resp.text().unwrap_or_default();
    let data: Value = serde_json::from_str(&text).unwrap_or_else(|_| json!({}));
    if !status.is_success() {
        let msg = data
            .pointer("/error/message")
            .and_then(Value::as_str)
            .map(str::to_owned)
            .unwrap_or_else(|| format!("OpenAI returned error {}", status.as_u16()));
        bail!("{msg}");
    }
    let b64 = data
        .pointer("/data/0/b64_json")
        .and_then(Value::as_str)
        .filter(|s| !s.is_empty())
        .context("OpenAI answered with no image.")?;
    let url = format!("data:image/png;base64,{b64}");
    Ok(ToolReply {
        text: format!("Generated image ({size}). It follows as a picture."),
        images: vec![json!({"label": prompt, "url": url})],
        raw: json!({"dataUrl": url}),
    })
}

fn is_metadata_host(host: &str) -> bool {
    let lower = host.to_ascii_lowercase();
    lower == "metadata.google.internal"
        || lower == "169.254.169.254"
        || lower == "100.100.100.200"
        || lower == "fd00:ec2::254"
        || lower.starts_with("169.254.")
}

/// Source `show_pictures` tool.
pub fn show_pictures_tool(
    args: &Value,
    cwd: &Path,
    private_root: &Path,
    browser: Option<&BrowserAgentSession>,
    cancel: &AtomicBool,
) -> Result<ToolReply> {
    let items = args
        .get("pictures")
        .and_then(Value::as_array)
        .context("pictures must be an array")?;
    ensure!(
        !items.is_empty() && items.len() <= 8,
        "Provide 1 to 8 pictures"
    );

    let mut shown = Vec::new();
    let mut lines = Vec::new();
    for item in items {
        ensure!(!cancel.load(Ordering::Acquire), "Request cancelled");
        let caption = item
            .get("caption")
            .and_then(Value::as_str)
            .unwrap_or("")
            .trim()
            .to_owned();
        if let Some(given) = item.get("path").and_then(Value::as_str) {
            let full = tools::resolve_file(cwd, private_root, given)?;
            let bytes = fs::read(&full)?;
            let img = image::load_from_memory(&bytes)?;
            let (url, _, _) = encode_webp_resized(&img, VIEW_IMAGE_SIDE)?;
            shown.push(json!({"label": caption, "url": url}));
            lines.push(format!("- {caption} ({})", full.display()));
        } else if let Some(url_str) = item.get("url").and_then(Value::as_str) {
            let parsed = reqwest::Url::parse(url_str).context("Invalid picture URL")?;
            ensure!(
                matches!(parsed.scheme(), "http" | "https"),
                "Only http and https picture URLs are allowed"
            );
            ensure!(
                !is_metadata_host(parsed.host_str().unwrap_or("")),
                "Metadata host blocked"
            );
            let client = Client::builder().timeout(Duration::from_secs(20)).build()?;
            let resp = client.get(parsed).send()?;
            ensure!(resp.status().is_success(), "Failed to fetch picture");
            let bytes = resp.bytes()?;
            ensure!(bytes.len() <= 20 * 1024 * 1024, "Picture exceeds 20 MB");
            let img = image::load_from_memory(&bytes)?;
            let (url, _, _) = encode_webp_resized(&img, VIEW_IMAGE_SIDE)?;
            shown.push(json!({"label": caption, "url": url}));
            lines.push(format!("- {caption} ({url_str})"));
        } else if let Some(session) = browser {
            let shot = session.capture_picture_item(item, cancel)?;
            shown.push(json!({"label": caption, "url": shot}));
            lines.push(format!("- {caption}"));
        } else {
            bail!("Browser picture requested without an active built-in browser session");
        }
    }
    Ok(ToolReply {
        text: format!("Shown {} picture(s):\n{}", shown.len(), lines.join("\n")),
        images: shown,
        raw: json!({"shown": lines.len()}),
    })
}

/// Unified `skill` tool (`use` / `add`) matching `src/agent/agent-tool-schemas.js:206-210`.
pub fn skill_tool(args: &Value, skills: &Skills, cwd: Option<&Path>) -> Result<ToolReply> {
    let action = args.get("action").and_then(Value::as_str).unwrap_or("");
    match action {
        "use" => {
            let name = args
                .get("name")
                .and_then(Value::as_str)
                .context("Skill name is required")?;
            let doc = skills.read(name, cwd)?.context("Skill does not exist")?;
            Ok(ToolReply {
                text: serde_json::to_string(
                    &json!({"instructions": doc.instructions(), "files": doc.files}),
                )?,
                images: Vec::new(),
                raw: json!({"name": name, "files": doc.files}),
            })
        }
        "add" => {
            let url = args
                .get("url")
                .and_then(Value::as_str)
                .context("Skill url is required")?;
            let want = args.get("name").and_then(Value::as_str).unwrap_or("");
            let prepared = skills.prepare(url, want)?;
            let installed = skills.commit(&prepared.token)?;
            Ok(ToolReply {
                text: serde_json::to_string(
                    &json!({"installed": installed.name, "description": installed.description}),
                )?,
                images: Vec::new(),
                raw: json!({"installed": installed.name}),
            })
        }
        _ => bail!("action must be use or add"),
    }
}
