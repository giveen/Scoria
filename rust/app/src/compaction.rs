//! Non-destructive conversation history and bounded summary requests.
use crate::providers::{self, CompletionOptions, ProviderConfig};
use anyhow::{Context, Result, bail};
use serde_json::{Value, json};
use std::sync::atomic::{AtomicBool, Ordering};

const HEAD: &str = "The earlier part of this conversation was compacted to save context. Your tools, formatting rules and browser instructions still apply; this summary does not replace them. Summary of it:";
const KEPT: &str = "This message comes from the app, not from the user. The summary above covers the whole conversation so far. Its last messages follow here once more, word for word, without the commands and their results: what those did is in the summary, and a file can be read again.";
const PROMPT: &str = "You compress a long conversation between a user and Scoria, an AI agent working on the user's computer, so the work can go on without the original messages. Write a dense summary in the language of the user's own messages in it (English when they write in English, never a language they did not use), with these parts: the user's goals and preferences; key facts, decisions and constraints; what has been done, with file paths, commands and their results, commits; the current state and open problems; the exact next steps. Keep names, paths, numbers, versions and code identifiers exact. While a task is still under way, carry over in full every piece of data from the tool results and messages that it still needs (every name, number, code, path and list item), written out item by item exactly as given: after this summary it is the only place the agent will find them without doing that work again. How many there are is no reason to shorten them. Leave out small talk and whatever no longer matters. When the transcript opens with a summary of what came before, that summary is the earlier conversation already compressed: fold it in with the messages after it, and do not expect those older messages. A long transcript may come in parts: then it opens with the summary of the parts before it, to fold in the same way.";

pub fn text_of(value: &Value) -> String {
    if let Some(text) = value.as_str() {
        return text.into();
    }
    value
        .as_array()
        .map(|parts| {
            parts
                .iter()
                .filter(|part| part["type"] == "text")
                .filter_map(|part| part["text"].as_str())
                .collect::<Vec<_>>()
                .join("\n")
        })
        .unwrap_or_default()
}

/// Keep the complete saved transcript while adding only steps generated after the wire history.
pub fn append_steps(originals: &[Value], wire: &[Value], initial_len: usize) -> Vec<Value> {
    let mut messages = originals.to_vec();
    messages.extend_from_slice(&wire[initial_len.min(wire.len())..]);
    messages
}
pub fn estimate(messages: &[Value]) -> u64 {
    let mut chars = 0;
    let mut images = 0;
    let mut add = |value: &Value| {
        if let Some(text) = value.as_str() {
            chars += text.encode_utf16().count() as u64;
        } else if let Some(parts) = value.as_array() {
            for part in parts {
                if part["type"] == "image_url" {
                    images += 1;
                } else {
                    chars += part["text"]
                        .as_str()
                        .unwrap_or_default()
                        .encode_utf16()
                        .count() as u64;
                }
            }
        }
    };
    for message in messages {
        add(&message["content"]);
        add(&message["reasoning_content"]);
        if let Some(calls) = message["tool_calls"].as_array() {
            for call in calls {
                add(&call["function"]["arguments"]);
            }
        }
    }
    (chars as f64 / 3.2).ceil() as u64 + images * 1200
}
pub fn flatten(entries: &[Value]) -> Vec<Value> {
    let mut out = Vec::new();
    for entry in entries {
        match entry["role"].as_str() {
            Some("user") => {
                let mut entry = entry.clone();
                if entry["content"].is_null() {
                    entry["content"] = entry.get("text").cloned().unwrap_or(json!(""));
                }
                out.push(entry);
            }
            Some("tool" | "system") => out.push(entry.clone()),
            Some("assistant") => {
                if let Some(steps) = entry["steps"].as_array() {
                    out.extend(steps.clone());
                } else {
                    out.push(entry.clone());
                }
            }
            Some("multi") => {
                if let Some(response) = entry["responses"].as_array().and_then(|responses| {
                    responses.iter().find(|response| {
                        !text_of(&response["content"]).trim().is_empty()
                            || response["steps"]
                                .as_array()
                                .is_some_and(|steps| !steps.is_empty())
                    })
                }) {
                    let mut assistant = response.clone();
                    assistant["role"] = json!("assistant");
                    out.extend(flatten(&[assistant]));
                }
            }
            _ => {}
        }
    }
    out
}
pub fn kept_span(entries: &[Value], users: usize, assistants: usize) -> &[Value] {
    let (mut u, mut a, mut start) = (0, 0, entries.len());
    for (index, entry) in entries.iter().enumerate().rev() {
        if u >= users && a >= assistants {
            break;
        }
        match entry["role"].as_str() {
            Some("user") if u < users => {
                u += 1;
                start = index;
            }
            Some("assistant" | "multi") if a < assistants => {
                a += 1;
                start = index;
            }
            _ => {}
        }
    }
    &entries[start..]
}
pub fn kept_turns(entries: &[Value], room: u64) -> Vec<Value> {
    let mut out = Vec::new();
    for entry in entries {
        let role = entry["role"].as_str().unwrap_or_default();
        if role == "user" {
            out.push(json!({"role":"user","content":entry.get("content").or(entry.get("text")).cloned().unwrap_or(json!(""))}));
        } else if matches!(role, "assistant" | "multi") {
            let flat = flatten(std::slice::from_ref(entry));
            let steps_text = flat
                .iter()
                .filter(|step| step["role"] == "assistant")
                .map(|step| text_of(&step["content"]))
                .filter(|text| !text.trim().is_empty())
                .collect::<Vec<_>>()
                .join("\n\n");
            let own_text = text_of(&entry["content"]);
            let text = if role == "assistant" && !own_text.trim().is_empty() {
                own_text
            } else {
                steps_text
            };
            if !text.is_empty() {
                out.push(json!({"role":"assistant","content":text}));
            }
        }
    }
    while room > 0 && out.len() > 1 && estimate(&out) > room {
        out.remove(0);
    }
    if room > 0 && !out.is_empty() && estimate(&out) > room {
        let text = text_of(&out[0]["content"]);
        let max = (room as f64 * 3.2).floor() as usize;
        let mut units = 0;
        let kept: String = text
            .chars()
            .take_while(|ch| {
                units += ch.len_utf16();
                units <= max
            })
            .collect();
        let more = text
            .encode_utf16()
            .count()
            .saturating_sub(kept.encode_utf16().count());
        out[0]["content"] = json!(format!("{kept}\n[… {more} more characters]"));
    }
    out
}
fn unsigned(mut message: Value) -> Value {
    if let Some(map) = message.as_object_mut() {
        map.remove("native");
        map.remove("reasoning_content");
    }
    message
}

pub fn exact(text: &str) -> Vec<String> {
    let mut seen = std::collections::BTreeSet::new();
    text.split(|ch: char| ch.is_whitespace() || ",;:()[]{}<>\"'`«»|*=".contains(ch))
        .map(|item| {
            item.trim_start_matches(['.', '-', '#'])
                .trim_end_matches(['.', '-'])
        })
        .filter(|item| {
            item.encode_utf16().count() >= 3
                && (item
                    .chars()
                    .any(|ch| ch.is_ascii_digit() || "/_\\".contains(ch))
                    || item
                        .as_bytes()
                        .windows(2)
                        .any(|pair| pair[0].is_ascii_lowercase() && pair[1].is_ascii_uppercase()))
        })
        .filter(|item| seen.insert((*item).to_owned()))
        .map(str::to_owned)
        .collect()
}
pub fn dropped(before: &str, after: &str) -> Vec<String> {
    let all = exact(before);
    let lost: Vec<_> = all
        .iter()
        .filter(|item| !after.contains(item.as_str()))
        .cloned()
        .collect();
    if lost.len() as f64 >= 5f64.max(all.len() as f64 * 0.2) {
        lost.into_iter().take(400).collect()
    } else {
        Vec::new()
    }
}
pub fn history(messages: &[Value]) -> Vec<Value> {
    let Some(start) = messages
        .iter()
        .rposition(|message| message["role"] == "compact" && message.get("slot").is_none())
    else {
        return flatten(messages);
    };
    let entry = &messages[start];
    let mut out = vec![
        json!({"role":"system","content":format!("{HEAD}\n\n{}",entry["summary"].as_str().unwrap_or_default())}),
    ];
    if let Some(skills) = entry["skills"].as_str().filter(|skills| !skills.is_empty()) {
        out.push(json!({"role":"user","content":format!("This message comes from the app, not from the user. These skills were in use before the summary; their instructions still hold, word for word:\n\n{skills}")}));
    }
    let tail_count = entry["tail"].as_u64().unwrap_or(0) as usize;
    let tail = if tail_count > 0 && start > 0 {
        let steps = flatten(&messages[start - 1..start]);
        steps
            .into_iter()
            .rev()
            .take(tail_count)
            .collect::<Vec<_>>()
            .into_iter()
            .rev()
            .map(unsigned)
            .collect::<Vec<_>>()
    } else {
        Vec::new()
    };
    let end = start.saturating_sub(usize::from(!tail.is_empty()));
    let turns = entry["turns"].as_u64().unwrap_or(0) as usize;
    let kept = kept_turns(
        &messages[end.saturating_sub(turns)..end],
        entry["room"].as_u64().unwrap_or(0),
    );
    if !kept.is_empty() {
        out.push(json!({"role":"user","content":KEPT}));
        out.extend(kept);
    } else if let Some(count) = entry["keep"].as_u64().filter(|count| *count > 0) {
        out.push(json!({"role":"user","content":"This message comes from the app, not from the user. The summary above covers the whole conversation so far. Its last steps follow here once more, word for word, with their full tool results, so nothing of them has to be looked up again."}));
        let flat = flatten(&messages[..start]);
        let index = flat.len().saturating_sub(count as usize);
        out.extend(flat[index..].iter().cloned().map(unsigned));
    }
    if !tail.is_empty() {
        out.push(json!({"role":"user","content":"This message comes from the app, not from the user. The summary above covers the whole conversation so far. The latest steps of the task under way follow here once more, word for word, with their full tool results, so nothing of them has to be looked up again."}));
        out.extend(tail);
    }
    if entry["resume"] == true {
        out.push(json!({"role":"user","content":"Go on with the task from where you stopped, using the summary above."}));
    }
    out.extend(flatten(&messages[start + 1..]));
    out
}

pub fn compact_room(window: u64, output: u64) -> u64 {
    let limit = if output > 0 { output } else { 8000 };
    let share = (window as f64 * 0.15).floor() as u64;
    if share > 0 {
        share.min(limit).max(1)
    } else {
        limit.max(1)
    }
}

/// Returns a new marker; callers append it only after successful persistence. No transcript is deleted.
pub fn summarize(
    config: &ProviderConfig,
    messages: &[Value],
    window: u64,
    output: u64,
    level: u8,
    completion: &CompletionOptions,
    cancel: &AtomicBool,
) -> Result<Value> {
    summarize_with_instructions(
        config, messages, window, output, level, completion, cancel, None,
    )
}

#[allow(clippy::too_many_arguments)]
pub fn summarize_with_instructions(
    config: &ProviderConfig,
    messages: &[Value],
    window: u64,
    output: u64,
    level: u8,
    completion: &CompletionOptions,
    cancel: &AtomicBool,
    instructions: Option<&str>,
) -> Result<Value> {
    if messages.is_empty() {
        bail!("There are no messages to compact");
    }
    let start = messages
        .iter()
        .rposition(|message| message["role"] == "compact")
        .unwrap_or(0);
    let mut blocks = Vec::new();
    for message in &messages[start..] {
        let role = message["role"].as_str().unwrap_or_default();
        if role == "compact" {
            blocks.push(format!(
                "[Summary of what came before]\n{}",
                message["summary"].as_str().unwrap_or_default()
            ));
            continue;
        }
        for step in flatten(std::slice::from_ref(message)) {
            let role = step["role"].as_str().unwrap_or_default();
            let text = text_of(
                step.get("content")
                    .or(step.get("text"))
                    .unwrap_or(&Value::Null),
            );
            blocks.push(format!(
                "{}: {text}",
                match role {
                    "user" => "User",
                    "tool" => "[Result]",
                    _ => "Scoria",
                }
            ));
            if let Some(calls) = step["tool_calls"].as_array() {
                for call in calls {
                    blocks.push(format!(
                        "[Tool {}] {}",
                        call["function"]["name"].as_str().unwrap_or_default(),
                        call["function"]["arguments"].as_str().unwrap_or_default()
                    ));
                }
            }
        }
    }
    let ghost = crate::economy::Economy::ghost(level);
    let room = compact_room(window, output);
    let most = if ghost.is_some() {
        room.max((crate::economy::Economy::summary_tokens(level) as f64 * 1.5).ceil() as u64)
            .min(if output > 0 { output } else { 32000 })
    } else {
        room
    };
    let reach = 2_400_000.min((window as f64 * 0.8 * 3.2).floor() as usize);
    if reach < 4096 {
        bail!("This model's context window is too small to compact safely");
    }
    let part_size =
        (reach / 2).max(reach.saturating_sub((most as f64 * 3.2).ceil() as usize + 4000));
    let mut parts = Vec::new();
    let mut part = String::new();
    let mut units = 0;
    for block in blocks {
        for ch in block.chars().chain("\n\n".chars()) {
            if units + ch.len_utf16() > part_size {
                parts.push(std::mem::take(&mut part));
                units = 0;
            }
            part.push(ch);
            units += ch.len_utf16();
        }
    }
    if !part.is_empty() {
        parts.push(part);
    }
    let mut prompt = PROMPT.to_owned();
    if let Some(ghost) = ghost {
        prompt.push_str(&format!(" This chat keeps a fuller memory: write a thorough summary, about {} words where there is that much to keep. Lose no detail the work may need later.",ghost.words));
    }
    if let Some(instructions) = instructions.filter(|text| !text.is_empty()) {
        prompt.push_str(" The user's rules ask this of the summary: ");
        prompt.push_str(instructions);
    }
    let options = CompletionOptions {
        tools: Vec::new(),
        window: Some(window),
        copilot_side_job: true,
        max_tokens: Some(most.min(u32::MAX as u64) as u32),
        ..completion.clone()
    };
    let mut summary = String::new();
    let mut usage = Vec::new();
    for part in parts {
        if cancel.load(Ordering::Acquire) {
            bail!("Request cancelled");
        }
        let input = if summary.is_empty() {
            part
        } else {
            format!("[Summary of what came before]\n{summary}\n\n{part}")
        };
        let prior = if summary.is_empty() {
            messages
                .iter()
                .rev()
                .find(|entry| entry["role"] == "compact")
                .and_then(|entry| entry["summary"].as_str())
                .unwrap_or_default()
                .to_owned()
        } else {
            summary.clone()
        };
        let result = providers::complete_with_options(
            config,
            &[json!({"role":"user","content":&input})],
            &prompt,
            &options,
            |_| {},
            cancel,
        )?;
        summary = result["content"]
            .as_str()
            .filter(|summary| !summary.trim().is_empty())
            .context("The model returned an empty summary; conversation was preserved")?
            .to_owned();
        usage.push(result["usage"].clone());
        let lost = dropped(&prior, &summary);
        if !lost.is_empty() {
            let again = format!(
                "{input}\n\n[Your summary of all this]\n{summary}\n\n[Items of the summary before it that yours left out]\n{}\n\nWrite the summary again, whole: keep every one of these items that the work still needs, written out exactly as above, along with everything else your summary keeps.",
                lost.join("\n")
            );
            let result = providers::complete_with_options(
                config,
                &[json!({"role":"user","content":again})],
                &prompt,
                &options,
                |_| {},
                cancel,
            )?;
            if let Some(rewritten) = result["content"].as_str().filter(|rewritten| {
                !rewritten.trim().is_empty() && dropped(&prior, rewritten).len() < lost.len()
            }) {
                summary = rewritten.to_owned();
            }
            usage.push(result["usage"].clone());
        }
    }
    let turns = kept_span(
        messages,
        ghost.map(|ghost| ghost.turns).unwrap_or(2),
        ghost.map(|ghost| ghost.turns).unwrap_or(2),
    )
    .len();
    let kept_room = ghost
        .map(|ghost| ((window as f64 * ghost.kept).floor() as u64).min(ghost.kept_most))
        .unwrap_or((window as f64 * 0.1).floor() as u64);
    let mut entry = json!({"role":"compact","summary":summary,"resume":false,"model":config.model,"turns":turns,"room":kept_room,"count":messages[start..].iter().filter(|entry|matches!(entry["role"].as_str(),Some("user"|"assistant"))).count(),"nativeSummaryUsage":usage});
    let skills: Vec<_> = messages
        .iter()
        .filter_map(|message| {
            message["nativeSkillInstructions"].as_str().or_else(|| {
                if message["role"] == "compact" {
                    message["skills"].as_str()
                } else {
                    None
                }
            })
        })
        .collect();
    if !skills.is_empty() {
        entry["skills"] = json!(skills.join("\n\n"));
    }
    Ok(entry)
}
