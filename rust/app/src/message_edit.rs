//! Validated, snapshot-bound edit/regeneration plans. Planning never mutates history.
use anyhow::{Context, Result, bail, ensure};
use serde_json::{Value, json};

#[derive(Clone, Debug)]
pub struct Resend {
    pub at: usize,
    pub expected: Value,
    pub entry: Value,
}

pub fn requires_api_key(provider: &str, kind: &str) -> bool {
    !matches!(
        provider,
        "antigravity" | "basalt" | "local" | "custom" | "chatgpt"
    ) && !(provider == "copilot" && kind != "copilot-token")
}
pub fn ensure_api_key(provider: &str, kind: &str, key: &str) -> Result<()> {
    ensure!(
        !requires_api_key(provider, kind) || !key.trim().is_empty(),
        "Connect this provider in Settings before sending or regenerating."
    );
    Ok(())
}

pub fn resendable(entry: &Value) -> bool {
    entry["role"] == "user"
        && match entry.get("attachments") {
            None | Some(Value::Null) => true,
            Some(Value::Array(items)) => items.iter().all(|item| item["image"] == true),
            _ => false,
        }
}

/// Find the actual preceding question, including across native tool/assistant chunks.
/// Never reinterpret an assistant response as a user prompt.
pub fn question(messages: &[Value], reply: usize) -> Option<usize> {
    if messages.get(reply)?["role"] != "assistant" {
        return None;
    }
    (0..reply)
        .rev()
        .find(|at| messages[*at]["role"] == "user")
        .filter(|at| resendable(&messages[*at]))
}

impl Resend {
    pub fn edited(messages: &[Value], at: usize, text: &str) -> Result<Option<Self>> {
        let current = messages.get(at).context("Message is no longer available")?;
        ensure!(
            resendable(current),
            "This question cannot be edited from saved history"
        );
        // Match String.trim used by the original editor, including its Unicode set.
        let blank = text.chars().all(|c| matches!(c, '\u{9}'..='\u{d}' | ' ' | '\u{a0}' | '\u{1680}' | '\u{2000}'..='\u{200a}' | '\u{2028}' | '\u{2029}' | '\u{202f}' | '\u{205f}' | '\u{3000}' | '\u{feff}'));
        if blank || text == current["text"].as_str().unwrap_or_default() {
            return Ok(None);
        }
        Self::prepare(messages, at, Some(text)).map(Some)
    }

    pub fn prepare(messages: &[Value], at: usize, text: Option<&str>) -> Result<Self> {
        let expected = messages.get(at).context("Message is no longer available")?;
        ensure!(
            resendable(expected),
            "This question contains files that cannot be resent from saved history"
        );
        let text = text.unwrap_or_else(|| expected["text"].as_str().unwrap_or_default());
        let mut entry = expected.clone();
        let images = image_urls(expected)?;
        entry["text"] = json!(text);
        entry["content"] = if images.is_empty() {
            json!(text)
        } else {
            let mut parts = Vec::new();
            if !text.is_empty() {
                parts.push(json!({"type":"text","text":text}));
            }
            parts.extend(
                images
                    .iter()
                    .map(|url| json!({"type":"image_url","image_url":{"url":url}})),
            );
            json!(parts)
        };
        if let Some(items) = entry["attachments"].as_array_mut() {
            // Original saved image attachments may only carry a name; native transports
            // consume their payload too. Fill it from embedded bytes without reopening a path.
            for (item, url) in items.iter_mut().zip(images) {
                item["url"] = json!(url);
                if !item["payload"].is_object() {
                    item["payload"] = json!({});
                }
                item["payload"]["type"] = json!("image");
                item["payload"]["url"] = json!(url);
            }
        }
        Ok(Self {
            at,
            expected: expected.clone(),
            entry,
        })
    }

    /// Called only once the UI has validated ownership/provider readiness. A stale
    /// dialog cannot cut a changed or switched conversation.
    pub fn apply(&self, messages: &mut Vec<Value>) -> Result<()> {
        ensure!(
            messages.get(self.at) == Some(&self.expected),
            "The question changed; open its editor again"
        );
        messages.truncate(self.at + 1);
        messages[self.at] = self.entry.clone();
        Ok(())
    }
}

fn image_urls(entry: &Value) -> Result<Vec<String>> {
    let content = entry["content"]
        .as_array()
        .map(Vec::as_slice)
        .unwrap_or_default();
    let urls: Vec<_> = content
        .iter()
        .filter(|part| part["type"] == "image_url")
        .filter_map(|part| part["image_url"]["url"].as_str())
        .collect();
    let mut next = 0;
    let mut images = Vec::new();
    for item in entry["attachments"]
        .as_array()
        .map(Vec::as_slice)
        .unwrap_or_default()
    {
        let url = item["url"]
            .as_str()
            .filter(|url| !url.is_empty())
            .or_else(|| {
                item["payload"]["url"]
                    .as_str()
                    .filter(|url| !url.is_empty())
            })
            .or_else(|| {
                let url = urls.get(next).copied();
                next += 1;
                url
            });
        let Some(url) = url else {
            bail!("A saved image has no embedded bytes; it cannot be resent safely")
        };
        ensure!(
            url.starts_with("data:image/"),
            "A saved image is not embedded; it cannot be resent safely"
        );
        images.push(url.to_owned());
    }
    Ok(images)
}
