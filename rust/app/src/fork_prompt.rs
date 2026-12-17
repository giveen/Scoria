//! Preserve saved provider/file bodies when a forked question is edited.
use anyhow::{Context, Result, bail, ensure};
use serde_json::{Value, json};

pub fn image_urls(entry: &Value) -> Result<Vec<String>> {
    Ok(crate::providers::prepared_content(entry)?
        .as_array()
        .into_iter()
        .flatten()
        .filter(|part| part["type"] == "image_url")
        .filter_map(|part| {
            part.pointer("/image_url/url")
                .and_then(Value::as_str)
                .map(str::to_owned)
        })
        .collect())
}

fn replace_body(body: &str, old: &str, text: &str) -> Result<String> {
    if body == old {
        return Ok(text.into());
    }
    if !old.is_empty()
        && let Some(prefix) = body.strip_suffix(&format!("\n\n{old}"))
    {
        return Ok(if text.is_empty() {
            prefix.into()
        } else {
            format!("{prefix}\n\n{text}")
        });
    }
    if old.is_empty() && body.starts_with("<file name=\"") {
        return Ok(if text.is_empty() {
            body.into()
        } else {
            format!("{body}\n\n{text}")
        });
    }
    bail!(
        "The saved provider body cannot be edited safely; keep its original question or copy it into a new chat"
    )
}
fn parts(content: Value) -> Result<Vec<Value>> {
    match content {
        Value::Array(parts) => Ok(parts),
        Value::String(text) => Ok(if text.is_empty() {
            Vec::new()
        } else {
            vec![json!({"type":"text","text":text})]
        }),
        _ => bail!("Saved fork content is malformed"),
    }
}
pub fn prepare(
    entry: &Value,
    text: &str,
    additional: &[crate::attachments::Attachment],
    agent: bool,
) -> Result<Value> {
    ensure!(entry["role"] == "user", "Saved fork question is malformed");
    let old = entry["text"]
        .as_str()
        .context("Saved fork question text is malformed")?;
    let mut content = crate::providers::prepared_content(entry)?;
    if old != text {
        match &mut content {
            Value::String(body) => *body = replace_body(body, old, text)?,
            Value::Array(items) => {
                let exact: Vec<_> = items
                    .iter()
                    .enumerate()
                    .filter(|(_, part)| {
                        part["type"] == "text"
                            && part["text"].as_str() == Some(old)
                            && !old.is_empty()
                    })
                    .map(|(at, _)| at)
                    .collect();
                if exact.len() == 1 {
                    items[exact[0]]["text"] = json!(text);
                } else if exact.len() > 1 {
                    let last = *exact.last().unwrap();
                    ensure!(
                        last + 1 == items.len()
                            && exact[..exact.len() - 1].iter().all(|at| {
                                items
                                    .get(at + 1)
                                    .is_some_and(|part| part["type"] == "image_url")
                                    && entry["attachments"].as_array().into_iter().flatten().any(
                                        |item| {
                                            item["image"] == true
                                                && item["name"].as_str().is_some_and(|name| {
                                                    old == format!("Image {name}")
                                                        || old.starts_with(&format!(
                                                            "Image {name}. The user's note: "
                                                        ))
                                                })
                                        },
                                    )
                            }),
                        "Saved fork question has ambiguous text parts"
                    );
                    items[last]["text"] = json!(text);
                } else if old.is_empty() {
                    if !text.is_empty() {
                        if let Some(last) = items.last_mut().filter(|part| {
                            part["type"] == "text"
                                && part["text"]
                                    .as_str()
                                    .is_some_and(|body| body.starts_with("<file name=\""))
                        }) {
                            last["text"] =
                                json!(replace_body(last["text"].as_str().unwrap(), old, text)?);
                        } else {
                            items.push(json!({"type":"text","text":text}));
                        }
                    }
                } else {
                    let suffix = format!("\n\n{old}");
                    let candidates: Vec<_> = items
                        .iter()
                        .enumerate()
                        .filter(|(_, part)| {
                            part["type"] == "text"
                                && part["text"]
                                    .as_str()
                                    .is_some_and(|body| body.ends_with(&suffix))
                        })
                        .map(|(at, _)| at)
                        .collect();
                    ensure!(
                        candidates.len() == 1,
                        "Saved fork question has no unambiguous cached user text part"
                    );
                    let last = &mut items[candidates[0]];
                    last["text"] = json!(replace_body(
                        last["text"]
                            .as_str()
                            .context("Saved text part is malformed")?,
                        old,
                        text
                    )?);
                }
            }
            _ => bail!("Saved fork content is malformed"),
        }
    }
    let mut next = entry.clone();
    next["text"] = json!(text);
    if !additional.is_empty() {
        let mut all = parts(content)?;
        let mut extra = parts(crate::attachments::openai_content("", additional, agent))?;
        let own = additional.iter().filter(|item| item.image).count();
        if own > 0 {
            let split = extra
                .iter()
                .enumerate()
                .filter(|(_, part)| part["type"] == "image_url")
                .nth(own - 1)
                .map(|(at, _)| at + 1)
                .context("New image payload is missing")?;
            let old_images = entry["attachments"]
                .as_array()
                .into_iter()
                .flatten()
                .filter(|item| item["image"] == true)
                .count();
            let at = if old_images == 0 {
                0
            } else {
                all.iter()
                    .enumerate()
                    .filter(|(_, part)| part["type"] == "image_url")
                    .nth(old_images - 1)
                    .map(|(at, _)| at + 1)
                    .context("Original image bytes are missing")?
            };
            all.splice(at..at, extra.drain(..split));
        }
        all.extend(extra);
        content = Value::Array(all);
        let metadata = next
            .as_object_mut()
            .unwrap()
            .entry("attachments")
            .or_insert_with(|| json!([]))
            .as_array_mut()
            .context("Saved attachment metadata is malformed")?;
        metadata.extend(
            serde_json::to_value(additional)?
                .as_array()
                .unwrap()
                .iter()
                .cloned(),
        );
    }
    ensure!(
        !content.as_str().is_some_and(str::is_empty)
            && !content.as_array().is_some_and(Vec::is_empty),
        "Write a message or attach a file before sending this fork question"
    );
    next["content"] = content;
    Ok(next)
}

pub fn remove_image(entry: &Value, at: usize) -> Result<Value> {
    let items = entry["attachments"]
        .as_array()
        .context("Saved fork attachments are malformed")?;
    let item = items
        .get(at)
        .filter(|item| item["image"] == true)
        .context("Only a saved image can be removed from this tray")?;
    let ordinal = items[..at]
        .iter()
        .filter(|item| item["image"] == true)
        .count();
    let name = item["name"].as_str().unwrap_or_default();
    let mut next = entry.clone();
    if let Some(parts) = next.get_mut("content").and_then(Value::as_array_mut) {
        let position = parts
            .iter()
            .enumerate()
            .filter(|(_, part)| part["type"] == "image_url")
            .nth(ordinal)
            .map(|(at, _)| at)
            .context("Saved image bytes are missing; the original snapshot was preserved")?;
        parts.remove(position);
        if position > 0
            && parts[position - 1]["type"] == "text"
            && parts[position - 1]["text"].as_str().is_some_and(|text| {
                text == format!("Image {name}")
                    || text.starts_with(&format!("Image {name}. The user's note: "))
            })
        {
            let label = parts[position - 1]["text"].as_str().unwrap();
            ensure!(
                entry["text"].as_str() != Some(label)
                    || parts.iter().enumerate().any(|(at, part)| at != position - 1
                        && part["type"] == "text"
                        && part["text"].as_str() == Some(label)),
                "Saved image label and question text are ambiguous; the snapshot was preserved"
            );
            parts.remove(position - 1);
        }
    } else {
        ensure!(
            entry["content"].is_string() && item.get("payload").is_some(),
            "Saved image content cannot be removed safely"
        );
    }
    next["attachments"].as_array_mut().unwrap().remove(at);
    Ok(next)
}
