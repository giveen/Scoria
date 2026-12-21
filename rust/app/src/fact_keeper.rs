//! Native port of `src/agent/fact-keeper.js` and the per-chat `record` tool.
use crate::{
    crypto::{Sealed, SecretKey},
    memory::Memory,
    store::Store,
};
use anyhow::{Context, Result, ensure};
use chrono::Local;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::collections::{BTreeMap, BTreeSet};

pub const KEEP_PART: usize = 200_000;
pub const KEEP_RECORD: usize = 40_000;
pub const KEEP_MEMORY: usize = 4_000;
pub const KEEP_ARGS: usize = 160;
pub const KEEP_RESULT: usize = 260;
pub const KEEP_ANSWER: usize = 900;
pub const KEEP_LINES: usize = 8;
pub const KEEP_SAVES: usize = 6;
pub const KEEP_LINE: usize = 400;
pub const KEEP_WORDS: usize = 4;

const OWN_TOOLS: &[&str] = &["record", "memory", "plan", "notepad", "skill"];

pub const SYSTEM: &str = "\
You keep two stores for an AI assistant, from the latest exchange between the user and the assistant. Facts come from the exchange alone: what the stores hold already is shown so that nothing is written twice, never as a source.\n\
\n\
1. The chat's record: a private file of this chat that outlives the summaries the chat is cut down to. It holds the exact facts a summary would blur and that would still matter in two weeks: what the user wants and why, what they liked and did not; decisions, constraints, names, prices, dates, addresses, numbers, versions, paths and ports; what was tried, what came of it and why it failed; what a test or a page showed. One fact a line, short. Never the date or the time of the moment: the app stamps every line. No diary of steps, no retelling of the chat, no small talk, no secrets (passwords, keys, card and document numbers).\n\
\n\
2. The memory of the user, shared by all their chats: who they are (name, work, languages, where they live, what they are building), their computer and the tools they use, how they want answers and work done, and corrections of the assistant they would not want to make twice. One thing a record: who they are, what they work with and how they want answers are separate records. One or two plain sentences each, in the third person, that read right alone a year from now. Not what belongs to this task or this chat alone (that goes into the record), not guesses, and health, money, beliefs or family only when the user asked to remember them.\n\
\n\
Write in the language the user writes in, with names spelled as they spell them.\n\
\n\
A request goes in only for the lasting goal or constraint it holds (dates, a budget, what they want made), never as a report that it was asked. A request that came to nothing, a refusal, a question answered from general knowledge: there is nothing to keep, and both lists stay empty.\n\
\n\
Look at what each store holds already and put in only what this exchange adds. A fact already there, in any words, is not written again. A fact that changed is an edit, so that no two lines ever disagree: in the record, \"old\" is the exact text to replace, copied from it, and \"new\" what replaces it; to take out a line no longer true, \"old\" is that whole line and \"new\" is empty. In the memory, \"id\" is the record's id and \"text\" its whole new wording. Keep what the user said and what the work established, never what you guess. When unsure whether a fact will matter later, keep it in the record: a line too many costs little, a lost fact costs much.\n\
\n\
Answer with JSON only, nothing around it: {\"record\":[{\"add\":\"...\"},{\"old\":\"...\",\"new\":\"...\"}],\"memory\":[{\"save\":\"...\"},{\"id\":\"m3\",\"text\":\"...\"}]}. Leave a list empty when there is nothing for it.";

pub const OFF: &str = "The memory is not yours to change this time: leave \"memory\" empty.";

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum RecordOp {
    Add { add: String },
    Edit { old: String, new: String },
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum MemoryOp {
    Save { save: String },
    Update { id: String, text: String },
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Verdict {
    pub record: Vec<RecordOp>,
    pub memory: Vec<MemoryOp>,
}

fn utf16_len(s: &str) -> usize {
    s.encode_utf16().count()
}

fn utf16_slice(s: &str, start_units: usize, end_units: usize) -> String {
    if start_units >= end_units {
        return String::new();
    }
    let mut out = String::new();
    let mut pos = 0usize;
    for ch in s.chars() {
        let next = pos + ch.len_utf16();
        if next > start_units && pos < end_units {
            out.push(ch);
        }
        pos = next;
        if pos >= end_units {
            break;
        }
    }
    out
}

fn utf16_tail(s: &str, max_units: usize) -> String {
    let total = utf16_len(s);
    if total <= max_units {
        return s.to_owned();
    }
    utf16_slice(s, total - max_units, total)
}

fn text_of(value: &Value) -> String {
    match value {
        Value::String(text) => text.clone(),
        Value::Array(parts) => parts
            .iter()
            .map(|part| part.get("text").and_then(Value::as_str).unwrap_or(""))
            .collect::<Vec<_>>()
            .join(" "),
        _ => String::new(),
    }
}

fn squeeze(value: &Value, max: usize) -> String {
    let raw = match value {
        Value::String(s) => s.as_str(),
        Value::Null | Value::Bool(false) => "",
        _ => "",
    };
    let flat = raw.split_whitespace().collect::<Vec<_>>().join(" ");
    if utf16_len(&flat) > max {
        format!("{}…", utf16_slice(&flat, 0, max))
    } else {
        flat
    }
}

fn clean_verdict_text(value: Option<&Value>) -> String {
    let Some(Value::String(raw)) = value else {
        return String::new();
    };
    let trimmed = raw.trim();
    if utf16_len(trimmed) > KEEP_LINE {
        utf16_slice(trimmed, 0, KEEP_LINE)
    } else {
        trimmed.to_owned()
    }
}

/// Port of `FactKeeper.exchange(entries)`.
pub fn exchange(entries: &[Value]) -> String {
    let mut lines = Vec::new();
    for entry in entries {
        let role = entry.get("role").and_then(Value::as_str).unwrap_or("");
        if role == "user" {
            let said = entry
                .get("text")
                .filter(|v| !v.is_null())
                .map(text_of)
                .unwrap_or_else(|| text_of(entry.get("content").unwrap_or(&Value::Null)));
            let trimmed = said.trim();
            if !trimmed.is_empty() {
                lines.push(format!("User: {trimmed}"));
            }
            continue;
        }
        if role == "multi" {
            let responses = entry
                .get("responses")
                .and_then(Value::as_array)
                .map(Vec::as_slice)
                .unwrap_or(&[]);
            let picked_idx = entry
                .get("picked")
                .and_then(Value::as_u64)
                .map(|v| v as usize);
            let chosen = picked_idx
                .and_then(|idx| responses.get(idx))
                .filter(|r| !r["content"].as_str().unwrap_or("").trim().is_empty())
                .or_else(|| {
                    responses
                        .iter()
                        .find(|r| !r["content"].as_str().unwrap_or("").trim().is_empty())
                });
            if let Some(chosen) = chosen
                && let Some(text) = chosen["content"].as_str()
            {
                let trimmed = text.trim();
                if !trimmed.is_empty() {
                    lines.push(format!("Assistant: {trimmed}"));
                }
            }
            continue;
        }
        if role != "assistant" {
            continue;
        }
        let steps = entry
            .get("steps")
            .and_then(Value::as_array)
            .map(Vec::as_slice)
            .unwrap_or(&[]);
        let mut results = BTreeMap::new();
        for step in steps {
            if step.get("role").and_then(Value::as_str) == Some("tool")
                && let Some(id) = step.get("tool_call_id").and_then(Value::as_str)
            {
                results.insert(
                    id.to_owned(),
                    text_of(step.get("content").unwrap_or(&Value::Null)),
                );
            }
        }
        for step in steps {
            if let Some(calls) = step.get("tool_calls").and_then(Value::as_array) {
                for call in calls {
                    let name = call
                        .pointer("/function/name")
                        .and_then(Value::as_str)
                        .unwrap_or("");
                    if OWN_TOOLS.contains(&name) {
                        continue;
                    }
                    let id = call.get("id").and_then(Value::as_str).unwrap_or("");
                    let args = squeeze(
                        call.pointer("/function/arguments").unwrap_or(&Value::Null),
                        KEEP_ARGS,
                    );
                    let result = results
                        .get(id)
                        .map(|s| squeeze(&Value::String(s.clone()), KEEP_RESULT))
                        .unwrap_or_default();
                    lines.push(format!("Tool {name} {args} → {result}"));
                }
            }
        }
        if let Some(content) = entry.get("content").and_then(Value::as_str) {
            let trimmed = content.trim();
            if !trimmed.is_empty() {
                lines.push(format!("Assistant: {trimmed}"));
            }
        }
    }
    lines.join("\n")
}

/// Port of `FactKeeper.pieces(said)`.
pub fn pieces(said: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut now = String::new();
    let mut now_len = 0usize;
    for line in said.split('\n') {
        let line_len = utf16_len(line);
        let total = line_len.max(1);
        let mut at = 0usize;
        while at < total {
            let end = (at + KEEP_PART).min(line_len);
            let slice = utf16_slice(line, at, end);
            let slice_len = utf16_len(&slice);
            if !now.is_empty() && now_len + slice_len + 1 > KEEP_PART {
                out.push(std::mem::take(&mut now));
                now_len = 0;
            }
            if !now.is_empty() {
                now.push('\n');
                now_len += 1;
            }
            now.push_str(&slice);
            now_len += slice_len;
            at += KEEP_PART;
        }
    }
    if !now.is_empty() || out.is_empty() {
        out.push(now);
    }
    out
}

/// Port of `FactKeeper.touched(entries, name)`.
pub fn touched(entries: &[Value], name: &str) -> bool {
    entries.iter().any(|entry| {
        entry.get("role").and_then(Value::as_str) == Some("assistant")
            && entry
                .get("steps")
                .and_then(Value::as_array)
                .is_some_and(|steps| {
                    steps.iter().any(|step| {
                        step.get("tool_calls")
                            .and_then(Value::as_array)
                            .is_some_and(|calls| {
                                calls.iter().any(|call| {
                                    call.pointer("/function/name").and_then(Value::as_str)
                                        == Some(name)
                                })
                            })
                    })
                })
    })
}

/// Port of `FactKeeper.worth(entries)`.
pub fn worth(entries: &[Value]) -> bool {
    let words: usize = entries
        .iter()
        .filter(|entry| entry.get("role").and_then(Value::as_str) == Some("user"))
        .map(|entry| {
            let said = entry
                .get("text")
                .filter(|v| !v.is_null())
                .map(text_of)
                .unwrap_or_else(|| text_of(entry.get("content").unwrap_or(&Value::Null)));
            said.split_whitespace().count()
        })
        .sum();
    let worked = entries.iter().any(|entry| {
        entry.get("role").and_then(Value::as_str) == Some("assistant")
            && entry
                .get("steps")
                .and_then(Value::as_array)
                .is_some_and(|steps| {
                    steps.iter().any(|step| {
                        step.get("tool_calls")
                            .and_then(Value::as_array)
                            .is_some_and(|calls| {
                                calls.iter().any(|call| {
                                    let name = call
                                        .pointer("/function/name")
                                        .and_then(Value::as_str)
                                        .unwrap_or("");
                                    !OWN_TOOLS.contains(&name)
                                })
                            })
                    })
                })
    });
    words >= KEEP_WORDS || worked
}

/// Port of `FactKeeper.messages(...)`.
pub fn messages(
    said: &str,
    record: &str,
    memory: &str,
    memory_on: bool,
    most: usize,
) -> Vec<Value> {
    let brief = if utf16_len(record) > most {
        format!("[…]\n{}", utf16_tail(record, most))
    } else {
        record.to_owned()
    };
    let kept = if utf16_len(memory) > KEEP_MEMORY {
        utf16_slice(memory, 0, KEEP_MEMORY)
    } else {
        memory.to_owned()
    };
    let brief_trimmed = brief.trim();
    let kept_trimmed = kept.trim();
    let part1 = format!(
        "The chat's record now:\n{}",
        if brief_trimmed.is_empty() {
            "(empty)"
        } else {
            brief_trimmed
        }
    );
    let part2 = if memory_on {
        format!(
            "The memory now, a record a line with its id:\n{}",
            if kept_trimmed.is_empty() {
                "(empty)"
            } else {
                kept_trimmed
            }
        )
    } else {
        OFF.to_owned()
    };
    let part3 = format!("The exchange:\n{said}");
    vec![
        json!({"role": "system", "content": SYSTEM}),
        json!({"role": "user", "content": format!("{part1}\n\n{part2}\n\n{part3}")}),
    ]
}

/// Port of `FactKeeper.verdict(answer)`.
pub fn verdict(answer: &str) -> Verdict {
    let mut out = Verdict::default();
    let Some(from) = answer.find('{') else {
        return out;
    };
    let Some(to) = answer.rfind('}') else {
        return out;
    };
    if to <= from {
        return out;
    }
    let Ok(found) = serde_json::from_str::<Value>(&answer[from..=to]) else {
        return out;
    };
    if let Some(items) = found.get("record").and_then(Value::as_array) {
        for fact in items {
            if out.record.len() >= KEEP_LINES {
                break;
            }
            let add = clean_verdict_text(fact.get("add"));
            if !add.is_empty() {
                out.record.push(RecordOp::Add { add });
            } else if let (Some(old), Some(new)) = (
                fact.get("old").and_then(Value::as_str),
                fact.get("new").and_then(Value::as_str),
            ) && !old.trim().is_empty()
            {
                let new_cut = if utf16_len(new) > KEEP_LINE {
                    utf16_slice(new, 0, KEEP_LINE)
                } else {
                    new.to_owned()
                };
                out.record.push(RecordOp::Edit {
                    old: old.to_owned(),
                    new: new_cut,
                });
            }
        }
    }
    if let Some(items) = found.get("memory").and_then(Value::as_array) {
        for fact in items {
            if out.memory.len() >= KEEP_SAVES {
                break;
            }
            let save = clean_verdict_text(fact.get("save"));
            if !save.is_empty() {
                out.memory.push(MemoryOp::Save { save });
            } else {
                let raw_id = fact.get("id").and_then(Value::as_str).unwrap_or("").trim();
                let clean_id = raw_id
                    .strip_prefix('[')
                    .unwrap_or(raw_id)
                    .strip_suffix(']')
                    .unwrap_or(raw_id);
                let valid_id = clean_id.starts_with('m')
                    && clean_id.len() > 1
                    && clean_id[1..].bytes().all(|b| b.is_ascii_digit());
                let text = clean_verdict_text(fact.get("text"));
                if valid_id && !text.is_empty() {
                    out.memory.push(MemoryOp::Update {
                        id: clean_id.to_owned(),
                        text,
                    });
                }
            }
        }
    }
    out
}

/// Source `AgentToolSchemas` `record` schema (`src/agent/agent-tool-schemas.js:167-172`).
pub fn schema() -> Value {
    json!({
        "type": "function",
        "function": {
            "name": "record",
            "description": "This chat's private record, a short file only this chat can read or write. Other chats never see it, even in the same folder, and it is not a file in the folder: read_file and the shell cannot open it, and write_file must not be used instead of it. What it holds comes in a note from the app. add: put new lines at its end; the app puts this computer's date and time before them. edit: replace old_text, copied exactly from the record, with new_text; an empty new_text deletes it. write: replace the whole record with text, already shortened, with anything no longer true taken out; empty text clears it. At most 40000 characters. Use it for the facts of this chat. When the user says to write them down, save them or put them in a file without naming a path, this is the tool; in their notes or notepad is the notepad tool.",
            "parameters": {
                "type": "object",
                "properties": {
                    "action": { "type": "string", "enum": ["add", "edit", "write"] },
                    "text": { "type": "string", "description": "For add: the new lines. For write: the whole record as it should stand after this call. In the user's language." },
                    "old_text": { "type": "string", "description": "For edit: the exact piece of the record to change, long enough to be found in one place only" },
                    "new_text": { "type": "string", "description": "For edit: what stands instead of old_text, empty to delete it" }
                },
                "required": ["action"]
            }
        }
    })
}

/// Per-chat private record store (`store/record/<chat>.json`), with optional AES-GCM sealing.
#[derive(Clone)]
pub struct RecordStore {
    store: Store,
    chat: String,
    key: Option<SecretKey>,
}

impl RecordStore {
    pub fn new(store: Store, chat: impl Into<String>, key: Option<SecretKey>) -> Self {
        Self {
            store,
            chat: chat.into(),
            key,
        }
    }

    fn store_key(&self) -> String {
        format!("record/{}", self.chat)
    }

    pub fn read(&self) -> Result<String> {
        let Some(value) = self.store.read(&self.store_key())? else {
            return Ok(String::new());
        };
        let body = if let Some(sealed) = value.get("sealed") {
            let key = self.key.as_ref().context("Conversation is locked")?;
            key.open(&serde_json::from_value::<Sealed>(sealed.clone())?)?
        } else {
            value
        };
        Ok(body
            .get("text")
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_owned())
    }

    pub fn write_raw(&self, text: &str) -> Result<()> {
        if text.trim().is_empty() {
            self.store.remove(&self.store_key())?;
            return Ok(());
        }
        let body = json!({"text": text});
        let value = if let Some(key) = &self.key {
            json!({"version": 1, "sealed": key.seal(&body)?})
        } else {
            json!({"version": 1, "text": text})
        };
        self.store.write(&self.store_key(), &value)
    }

    pub fn context_note(&self) -> Result<Option<String>> {
        let text = self.read()?;
        let trimmed = text.trim();
        if trimmed.is_empty() {
            return Ok(None);
        }
        Ok(Some(format!(
            "This note comes from the app, not from the user: this chat's private record, as it stands now:\n{trimmed}"
        )))
    }

    pub fn execute_tool(&self, args: &Value, max_chars: usize) -> Result<String> {
        let limit = if max_chars == 0 {
            KEEP_RECORD
        } else {
            max_chars
        };
        let action = args.get("action").and_then(Value::as_str).unwrap_or("");
        let mut current = self.read()?;
        match action {
            "add" => {
                let text = args
                    .get("text")
                    .and_then(Value::as_str)
                    .unwrap_or("")
                    .trim();
                ensure!(!text.is_empty(), "text is empty");
                let stamp = Local::now().format("%Y-%m-%d %H:%M").to_string();
                let added = text
                    .lines()
                    .map(str::trim)
                    .filter(|line| !line.is_empty())
                    .map(|line| format!("[{stamp}] {line}"))
                    .collect::<Vec<_>>()
                    .join("\n");
                let next = if current.trim().is_empty() {
                    added
                } else {
                    format!("{}\n{added}", current.trim_end())
                };
                ensure!(
                    utf16_len(&next) <= limit,
                    "The record is at its {limit}-character limit. Use edit or write to shorten it first."
                );
                self.write_raw(&next)?;
                Ok(format!(
                    "Added to this chat's record ({} characters total).",
                    utf16_len(&next)
                ))
            }
            "edit" => {
                let old_text = args.get("old_text").and_then(Value::as_str).unwrap_or("");
                let new_text = args.get("new_text").and_then(Value::as_str).unwrap_or("");
                ensure!(!old_text.is_empty(), "old_text is empty");
                let count = current.matches(old_text).count();
                ensure!(count > 0, "old_text was not found in the record");
                ensure!(
                    count == 1,
                    "old_text appears {count} times in the record; include more surrounding text"
                );
                current = current.replacen(old_text, new_text, 1);
                // Clean up blank lines left by deletions.
                let cleaned = current
                    .lines()
                    .filter(|line| !line.trim().is_empty())
                    .collect::<Vec<_>>()
                    .join("\n");
                ensure!(
                    utf16_len(&cleaned) <= limit,
                    "The record exceeds its {limit}-character limit."
                );
                self.write_raw(&cleaned)?;
                Ok(if new_text.trim().is_empty() {
                    format!(
                        "Removed from this chat's record ({} characters total).",
                        utf16_len(&cleaned)
                    )
                } else {
                    format!(
                        "Updated this chat's record ({} characters total).",
                        utf16_len(&cleaned)
                    )
                })
            }
            "write" => {
                let text = args
                    .get("text")
                    .and_then(Value::as_str)
                    .unwrap_or("")
                    .trim();
                ensure!(
                    utf16_len(text) <= limit,
                    "text exceeds the {limit}-character record limit."
                );
                self.write_raw(text)?;
                Ok(if text.is_empty() {
                    "Cleared this chat's record.".into()
                } else {
                    format!(
                        "Replaced this chat's record ({} characters total).",
                        utf16_len(text)
                    )
                })
            }
            _ => anyhow::bail!("action must be add, edit, or write"),
        }
    }

    pub fn apply_verdict(
        &self,
        verdict: &Verdict,
        memory_store: Option<&Store>,
        max_chars: usize,
    ) -> Result<()> {
        let limit = if max_chars == 0 {
            KEEP_RECORD
        } else {
            max_chars
        };
        if !verdict.record.is_empty() {
            let mut text = self.read()?;
            let stamp = Local::now().format("%Y-%m-%d %H:%M").to_string();
            let existing: BTreeSet<String> = text
                .lines()
                .map(|line| {
                    let trimmed = line.trim();
                    if let Some(rest) = trimmed.strip_prefix('[')
                        && let Some((_, body)) = rest.split_once("] ")
                    {
                        body.trim().to_owned()
                    } else {
                        trimmed.to_owned()
                    }
                })
                .collect();
            for op in &verdict.record {
                match op {
                    RecordOp::Add { add } => {
                        let line = add.trim();
                        if line.is_empty() || existing.contains(line) {
                            continue;
                        }
                        let entry = format!("[{stamp}] {line}");
                        let candidate = if text.trim().is_empty() {
                            entry
                        } else {
                            format!("{}\n{entry}", text.trim_end())
                        };
                        if utf16_len(&candidate) <= limit {
                            text = candidate;
                        }
                    }
                    RecordOp::Edit { old, new } => {
                        if !old.trim().is_empty() && text.matches(old.as_str()).count() == 1 {
                            let next = text.replacen(old.as_str(), new.as_str(), 1);
                            let cleaned = next
                                .lines()
                                .filter(|l| !l.trim().is_empty())
                                .collect::<Vec<_>>()
                                .join("\n");
                            if utf16_len(&cleaned) <= limit {
                                text = cleaned;
                            }
                        }
                    }
                }
            }
            self.write_raw(&text)?;
        }
        if !verdict.memory.is_empty()
            && let Some(store) = memory_store
        {
            Memory::mutate(store, |mem| {
                let mut changed = false;
                for op in &verdict.memory {
                    match op {
                        MemoryOp::Save { save } => {
                            if !mem.full() && mem.add(save, "fact-keeper").is_some() {
                                changed = true;
                            }
                        }
                        MemoryOp::Update { id, text } => {
                            if mem.update(id, text, "fact-keeper").is_some() {
                                changed = true;
                            }
                        }
                    }
                }
                changed
            })?;
        }
        Ok(())
    }
}
