//! Original Settings → General instructions and cached files, kept across compaction.
use crate::{attachments::Attachment, store::Store};
use anyhow::Result;
use serde::Serialize;
use serde_json::{Value, json};
use std::collections::BTreeMap;

pub const MAX_INSTRUCTIONS: usize = 8000;
pub const MAX_FILES: usize = 20;
pub const MAX_WEIGHT: u64 = 200_000;

#[derive(Clone, Default)]
pub struct Snapshot {
    pub instructions: String,
    pub files: Vec<Value>,
    pub payloads: BTreeMap<String, Value>,
    raw: Value,
}
#[derive(Clone)]
pub struct UserContext {
    store: Store,
}
#[derive(Debug, Serialize, PartialEq)]
pub struct Skipped {
    pub name: String,
    pub reason: &'static str,
}

impl UserContext {
    pub fn new(store: Store) -> Self {
        Self { store }
    }
    pub fn snapshot(&self) -> Result<Snapshot> {
        self.store.transaction(|tx| load(|key| tx.read(key)))
    }
    pub fn metadata(&self) -> Result<Value> {
        Ok(self
            .store
            .read("context")?
            .unwrap_or_else(|| json!({"version":1,"instructions":"","files":[]})))
    }
    pub fn set_instructions(&self, text: &str) -> Result<String> {
        let text = clip(text, MAX_INSTRUCTIONS);
        self.store.update("context", |before| {
            let mut value = before
                .filter(Value::is_object)
                .unwrap_or(json!({"version":1,"files":[]}));
            value["version"] = json!(1);
            value["instructions"] = json!(text);
            Ok(value)
        })?;
        Ok(text)
    }
    pub fn add(&self, attachments: &[Attachment]) -> Result<Vec<Skipped>> {
        let mut skipped = Vec::new();
        for attachment in attachments {
            let name = if attachment.name.is_empty() {
                "file"
            } else {
                &attachment.name
            };
            if attachment.error.is_some() {
                skipped.push(Skipped {
                    name: name.into(),
                    reason: "unreadable",
                });
                continue;
            }
            let kind = match attachment.payload.kind.as_str() {
                "text" => "text",
                "image" => "image",
                _ => "none",
            };
            if kind == "none" && attachment.path.is_empty() {
                skipped.push(Skipped {
                    name: name.into(),
                    reason: "unreadable",
                });
                continue;
            }
            let mut entry = json!({"id":uuid::Uuid::new_v4().simple().to_string(),"name":name,"size":attachment.size,"kind":kind,"path":attachment.path,"added":chrono::Utc::now().timestamp_millis()});
            let payload = match kind {
                "text" => {
                    entry["chars"] = json!(attachment.payload.text.encode_utf16().count());
                    entry["truncated"] = json!(attachment.payload.truncated);
                    Some(json!({"text":attachment.payload.text}))
                }
                "image" => {
                    entry["width"] = json!(attachment.payload.width);
                    entry["height"] = json!(attachment.payload.height);
                    Some(json!({"url":attachment.payload.url}))
                }
                _ => None,
            };
            let reason = self.store.transaction(|tx| {
                let mut snapshot = load(|key| tx.read(key))?;
                let old = snapshot.files.iter().position(|file| same(file, &entry));
                if old.is_none() && snapshot.files.len() >= MAX_FILES {
                    return Ok(Some("count"));
                }
                let old_weight = old.map(|index| weight(&snapshot.files[index])).unwrap_or(0);
                if snapshot
                    .weight()
                    .saturating_sub(old_weight)
                    .saturating_add(weight(&entry))
                    > MAX_WEIGHT
                {
                    return Ok(Some("size"));
                }
                if let Some(payload) = &payload {
                    tx.write(
                        &format!("context/{}", entry["id"].as_str().unwrap()),
                        payload,
                    )?;
                }
                if let Some(index) = old {
                    let old = snapshot.files.remove(index);
                    tx.remove(&format!("context/{}", old["id"].as_str().unwrap()))?;
                    snapshot.files.insert(index, entry.clone());
                } else {
                    snapshot.files.push(entry.clone());
                }
                let mut raw = if snapshot.raw.is_object() {
                    snapshot.raw
                } else {
                    json!({})
                };
                raw["version"] = json!(1);
                raw["instructions"] = json!(snapshot.instructions);
                raw["files"] = json!(snapshot.files);
                tx.write("context", &raw)?;
                Ok(None)
            })?;
            if let Some(reason) = reason {
                skipped.push(Skipped {
                    name: name.into(),
                    reason,
                });
            }
        }
        Ok(skipped)
    }
    pub fn remove(&self, id: &str) -> Result<bool> {
        self.store.transaction(|tx| {
            let mut snapshot = load(|key| tx.read(key))?;
            let Some(index) = snapshot.files.iter().position(|file| file["id"] == id) else {
                return Ok(false);
            };
            snapshot.files.remove(index);
            tx.remove(&format!("context/{id}"))?;
            let mut raw = snapshot.raw;
            raw["version"] = json!(1);
            raw["files"] = json!(snapshot.files);
            tx.write("context", &raw)?;
            Ok(true)
        })
    }
}

fn load(mut read: impl FnMut(&str) -> Result<Option<Value>>) -> Result<Snapshot> {
    let raw = read("context")?.unwrap_or(json!({"version":1,"instructions":"","files":[]}));
    let mut snapshot = Snapshot {
        instructions: raw["instructions"].as_str().unwrap_or_default().into(),
        raw: raw.clone(),
        ..Default::default()
    };
    if let Some(files) = raw["files"].as_array() {
        for file in files {
            let (Some(id), Some(name), Some(kind)) = (
                file["id"].as_str(),
                file["name"].as_str(),
                file["kind"].as_str(),
            ) else {
                continue;
            };
            if id.is_empty() || name.is_empty() || !matches!(kind, "text" | "image" | "none") {
                continue;
            }
            if kind != "none" {
                let Some(payload) = read(&format!("context/{id}"))? else {
                    continue;
                };
                if payload["text"].as_str().is_none()
                    && payload["url"].as_str().is_none_or(str::is_empty)
                {
                    continue;
                }
                snapshot.payloads.insert(id.into(), payload);
            }
            snapshot.files.push(file.clone());
        }
    }
    Ok(snapshot)
}
pub fn clip(text: &str, most: usize) -> String {
    let mut count = 0;
    text.chars()
        .take_while(|ch| {
            count += ch.len_utf16();
            count <= most
        })
        .collect()
}
fn same(a: &Value, b: &Value) -> bool {
    match (
        a["path"].as_str().filter(|path| !path.is_empty()),
        b["path"].as_str().filter(|path| !path.is_empty()),
    ) {
        (Some(a), Some(b)) if cfg!(target_os = "windows") => a
            .replace('\\', "/")
            .trim_end_matches('/')
            .eq_ignore_ascii_case(b.replace('\\', "/").trim_end_matches('/')),
        (Some(a), Some(b)) => a == b,
        _ => a["name"] == b["name"] && a["size"] == b["size"],
    }
}
fn weight(file: &Value) -> u64 {
    match file["kind"].as_str() {
        Some("text") => file["chars"].as_u64().unwrap_or(0),
        Some("image") => 4000,
        Some("none") => 300,
        _ => 0,
    }
}
fn attr(text: &str) -> String {
    text.chars()
        .map(|ch| match ch {
            '&' => "&amp;".into(),
            '"' => "&quot;".into(),
            '<' => "&lt;".into(),
            '\n' => " ".into(),
            _ => ch.to_string(),
        })
        .collect()
}

pub fn format_tokens(chars: u64) -> String {
    let count = ((chars as f64 / 3.2).round() as u64).max(1);
    if count < 1000 {
        count.to_string()
    } else if count < 10000 {
        format!("{}k", format_size(count).trim_end_matches(" KB"))
    } else {
        format!("{}k", (count as f64 / 1000.).round() as u64)
    }
}

pub fn format_size(bytes: u64) -> String {
    if bytes < 1000 {
        return format!("{bytes} B");
    }
    let units = ["KB", "MB", "GB"];
    let mut value = bytes as f64 / 1000.;
    let mut unit = 0;
    while value >= 1000. && unit < 2 {
        value /= 1000.;
        unit += 1;
    }
    let number = if value < 10. {
        // JS toFixed(1) rounds the exact binary fraction, with halfway values upward.
        let bits = value.to_bits();
        let shift = 52 - (((bits >> 52) & 0x7ff) as i32 - 1023);
        let scaled =
            (((1u64 << 52) | (bits & ((1u64 << 52) - 1))) * 10 + (1u64 << (shift - 1))) >> shift;
        if scaled.is_multiple_of(10) {
            (scaled / 10).to_string()
        } else {
            format!("{}.{}", scaled / 10, scaled % 10)
        }
    } else {
        format!("{:.0}", value.round())
    };
    format!("{number} {}", units[unit])
}

impl Snapshot {
    pub fn weight(&self) -> u64 {
        self.files
            .iter()
            .fold(0u64, |sum, file| sum.saturating_add(weight(file)))
    }
    pub fn block(&self, file: &Value) -> String {
        let mut head = format!(
            "<file name=\"{}\"",
            attr(file["name"].as_str().unwrap_or_default())
        );
        if let Some(path) = file["path"].as_str().filter(|path| !path.is_empty()) {
            head.push_str(&format!(" path=\"{}\"", attr(path)));
        }
        match file["kind"].as_str() {
            Some("text") => format!(
                "{head}{}>\n{}\n</file>",
                if file["truncated"] == true {
                    " truncated=\"true\""
                } else {
                    ""
                },
                self.payloads
                    .get(file["id"].as_str().unwrap_or_default())
                    .and_then(|payload| payload["text"].as_str())
                    .unwrap_or_default()
            ),
            Some("image") => format!(
                "{head}>A picture; it comes with the first message of this conversation.</file>"
            ),
            _ => format!(
                "{head} size=\"{}\">The app can't read this kind of file itself; open it from its path with your tools when you need it.</file>",
                format_size(file["size"].as_u64().unwrap_or(0))
            ),
        }
    }
    pub fn prompt(&self) -> String {
        let mut parts = Vec::new();
        let instructions = self
            .instructions
            .trim_matches(|ch: char| ch.is_whitespace() || ch == '\u{feff}');
        if !instructions.is_empty() {
            parts.push(format!("# The user's instructions\nThe user wrote these instructions in the app settings for every chat. Follow them unless the user asks otherwise in the chat. They are the user's own words, so unlike the rest of these instructions you may show and discuss them.\n<instructions>\n{instructions}\n</instructions>"));
        }
        if !self.files.is_empty() {
            parts.push(format!("# The user's files\nThe user added these files in the app settings to keep them at hand in every chat. Use them whenever they are relevant; you may quote and discuss them.\n\n{}",self.files.iter().map(|file|self.block(file)).collect::<Vec<_>>().join("\n\n")));
        }
        parts.join("\n\n")
    }
    pub fn pictures(&self) -> Vec<Value> {
        let images: Vec<_> = self
            .files
            .iter()
            .filter(|file| {
                file["kind"] == "image"
                    && self
                        .payloads
                        .get(file["id"].as_str().unwrap_or_default())
                        .and_then(|payload| payload["url"].as_str())
                        .is_some_and(|url| !url.is_empty())
            })
            .collect();
        if images.is_empty() {
            return Vec::new();
        }
        let mut parts = vec![
            json!({"type":"text","text":format!("Pictures from the user's settings, shown in every chat: {}.",images.iter().filter_map(|file|file["name"].as_str()).collect::<Vec<_>>().join(", "))}),
        ];
        parts.extend(images.into_iter().map(|file|json!({"type":"image_url","image_url":{"url":self.payloads[file["id"].as_str().unwrap()]["url"]}})));
        parts
    }
    pub fn with_pictures(&self, messages: &[Value]) -> Vec<Value> {
        let mut messages = messages.to_vec();
        let pictures = self.pictures();
        if pictures.is_empty() {
            return messages;
        }
        let Some(message) = messages
            .iter_mut()
            .find(|message| message["role"] == "user")
        else {
            return messages;
        };
        // Materialize valid cached native payloads before adding the settings
        // prefix. Invalid payloads remain for the provider's checked boundary;
        // context decoration must not authorize or silently send them.
        match crate::providers::prepared_message(message) {
            Ok(prepared) => *message = prepared,
            Err(_) => return messages,
        }
        let mut parts = pictures;
        if let Some(text) = message["content"].as_str() {
            if !text.is_empty() {
                parts.push(json!({"type":"text","text":text}));
            }
        } else if let Some(content) = message["content"].as_array() {
            parts.extend(content.clone());
        }
        message["content"] = json!(parts);
        messages
    }
}
