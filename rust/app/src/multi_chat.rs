//! Native multi-model slots, concurrent comparison/fusion, side chat, and sealed mini chat
//! (`chat-multi.js`, `multi-chat.js`, `side-chat.js`, `mini-chat.js`).
use crate::{
    crypto::{Sealed, SecretKey},
    providers::{self, CompletionOptions, ProviderConfig},
    store::Store,
};
use anyhow::{Context, Result, ensure};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};
use std::{
    collections::{BTreeMap, BTreeSet},
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    thread,
};

pub const MAX_MODELS: usize = 4;
pub const FUSE_SLOT: &str = "fuse";

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ModelSlot {
    pub id: String,
    pub model: String,
    #[serde(default)]
    pub effort: String,
    #[serde(default = "default_speed")]
    pub speed: String,
}

fn default_speed() -> String {
    "standard".into()
}

/// Multi-model slot list (1..=4 slots, deduplicated by `(model, effort, speed)`).
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct MultiSelection {
    pub slots: Vec<ModelSlot>,
}

impl MultiSelection {
    pub fn add(
        &mut self,
        model: impl Into<String>,
        effort: impl Into<String>,
        speed: impl Into<String>,
    ) -> Result<String> {
        ensure!(
            self.slots.len() < MAX_MODELS,
            "At most {MAX_MODELS} models can run side by side"
        );
        let model = model.into();
        let effort = effort.into();
        let speed = speed.into();
        let id = next_slot_id(&self.slots);
        self.slots.push(ModelSlot {
            id: id.clone(),
            model,
            effort,
            speed,
        });
        Ok(id)
    }

    pub fn remove(&mut self, slot_id: &str) -> bool {
        let before = self.slots.len();
        self.slots.retain(|s| s.id != slot_id);
        self.slots.len() != before
    }

    pub fn toggle(&mut self, model: &str, effort: &str, speed: &str) -> Result<bool> {
        if let Some(pos) = self
            .slots
            .iter()
            .position(|s| s.model == model && s.effort == effort && s.speed == speed)
        {
            if self.slots.len() > 1 {
                self.slots.remove(pos);
                return Ok(false);
            }
            return Ok(true);
        }
        self.add(model, effort, speed)?;
        Ok(true)
    }
}

fn next_slot_id(existing: &[ModelSlot]) -> String {
    let used: BTreeSet<&str> = existing.iter().map(|s| s.id.as_str()).collect();
    for k in 1..1000 {
        let id = format!("s{k}");
        if !used.contains(id.as_str()) {
            return id;
        }
    }
    format!("s{}", uuid::Uuid::new_v4().simple())
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct MultiResponse {
    pub slot: String,
    pub model: String,
    #[serde(default)]
    pub content: String,
    #[serde(default)]
    pub reasoning: String,
    #[serde(default)]
    pub error: Option<String>,
    #[serde(default)]
    pub usage: Value,
    #[serde(flatten)]
    pub extra: BTreeMap<String, Value>,
}

/// Source `role: "multi"` message shape.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct MultiEntry {
    pub responses: Vec<MultiResponse>,
    pub picked: Option<usize>,
    pub fused: Option<Box<MultiResponse>>,
    #[serde(flatten)]
    pub extra: BTreeMap<String, Value>,
}

impl MultiEntry {
    pub fn picked_response(&self) -> Option<&MultiResponse> {
        if let Some(idx) = self.picked
            && let Some(r) = self.responses.get(idx)
            && !r.content.trim().is_empty()
        {
            return Some(r);
        }
        if let Some(f) = &self.fused
            && !f.content.trim().is_empty()
        {
            return Some(f);
        }
        self.responses.iter().find(|r| !r.content.trim().is_empty())
    }

    pub fn to_value(&self) -> Value {
        let mut obj = Map::new();
        obj.insert("role".into(), json!("multi"));
        obj.insert(
            "responses".into(),
            serde_json::to_value(&self.responses).unwrap_or(json!([])),
        );
        if let Some(p) = self.picked {
            obj.insert("picked".into(), json!(p));
        }
        if let Some(f) = &self.fused {
            obj.insert(
                "fused".into(),
                serde_json::to_value(f).unwrap_or(Value::Null),
            );
        }
        for (k, v) in &self.extra {
            obj.entry(k.clone()).or_insert_with(|| v.clone());
        }
        Value::Object(obj)
    }

    pub fn from_value(value: &Value) -> Result<Self> {
        ensure!(
            value.get("role").and_then(Value::as_str) == Some("multi"),
            "Expected role=multi"
        );
        let responses: Vec<MultiResponse> = value
            .get("responses")
            .cloned()
            .map(serde_json::from_value)
            .transpose()?
            .unwrap_or_default();
        let picked = value
            .get("picked")
            .and_then(Value::as_u64)
            .map(|v| v as usize);
        let fused = value
            .get("fused")
            .filter(|v| !v.is_null())
            .cloned()
            .map(serde_json::from_value)
            .transpose()?
            .map(Box::new);
        let mut extra = BTreeMap::new();
        if let Some(map) = value.as_object() {
            for (k, v) in map {
                if !matches!(k.as_str(), "role" | "responses" | "picked" | "fused") {
                    extra.insert(k.clone(), v.clone());
                }
            }
        }
        Ok(Self {
            responses,
            picked,
            fused,
            extra,
        })
    }
}

#[derive(Clone, Debug)]
pub struct MultiSlotRequest {
    pub slot_id: String,
    pub config: ProviderConfig,
    pub options: CompletionOptions,
}

/// Run 1..=4 model completions concurrently, streaming per-slot deltas and returning `MultiEntry`.
pub fn run_multi(
    slots: &[MultiSlotRequest],
    history: &[Value],
    system: &str,
    on_delta: impl Fn(&str, &str) + Send + Sync,
    cancel: &AtomicBool,
) -> Result<MultiEntry> {
    ensure!(
        !slots.is_empty() && slots.len() <= MAX_MODELS,
        "Invalid slot count"
    );
    let on_delta = Arc::new(on_delta);
    let responses = thread::scope(|scope| {
        let mut handles = Vec::with_capacity(slots.len());
        for req in slots {
            let req = req.clone();
            let hist = history.to_vec();
            let sys = system.to_owned();
            let cb = on_delta.clone();
            let handle = scope.spawn(move || -> MultiResponse {
                if cancel.load(Ordering::Acquire) {
                    return MultiResponse {
                        slot: req.slot_id,
                        model: req.config.model,
                        error: Some("Request cancelled".into()),
                        ..Default::default()
                    };
                }
                let res = providers::complete_with_options(
                    &req.config,
                    &hist,
                    &sys,
                    &req.options,
                    |delta| cb(&req.slot_id, &delta),
                    cancel,
                );
                match res {
                    Ok(val) => MultiResponse {
                        slot: req.slot_id,
                        model: req.config.model,
                        content: val["content"].as_str().unwrap_or_default().to_owned(),
                        reasoning: val["reasoning"].as_str().unwrap_or_default().to_owned(),
                        error: None,
                        usage: val["usage"].clone(),
                        extra: BTreeMap::new(),
                    },
                    Err(err) => MultiResponse {
                        slot: req.slot_id,
                        model: req.config.model,
                        content: String::new(),
                        reasoning: String::new(),
                        error: Some(err.to_string()),
                        usage: Value::Null,
                        extra: BTreeMap::new(),
                    },
                }
            });
            handles.push(handle);
        }
        handles
            .into_iter()
            .map(|h| {
                h.join()
                    .map_err(|_| anyhow::anyhow!("Multi-model worker panicked"))
            })
            .collect::<Result<Vec<_>>>()
    })?;
    Ok(MultiEntry {
        responses,
        picked: None,
        fused: None,
        extra: BTreeMap::new(),
    })
}

/// Build synthesis/fusion messages combining all non-empty slot responses.
pub fn build_fuse_messages(question: &str, entry: &MultiEntry) -> Result<Vec<Value>> {
    let parts: Vec<String> = entry
        .responses
        .iter()
        .enumerate()
        .filter(|(_, r)| !r.content.trim().is_empty())
        .map(|(i, r)| format!("Model {} ({}):\n{}", i + 1, r.model, r.content.trim()))
        .collect();
    ensure!(
        parts.len() >= 2,
        "Need at least two non-empty model answers to fuse"
    );
    let prompt = format!(
        "Original question:\n{question}\n\nAnswers from different models:\n\n{}\n\nSynthesize one clear, accurate, complete answer taking the strongest parts of each and resolving any discrepancies.",
        parts.join("\n\n---\n\n")
    );
    Ok(vec![json!({"role": "user", "content": prompt})])
}

pub fn run_fuse(
    config: &ProviderConfig,
    options: &CompletionOptions,
    question: &str,
    entry: &MultiEntry,
    on_delta: impl FnMut(String),
    cancel: &AtomicBool,
) -> Result<MultiResponse> {
    let msgs = build_fuse_messages(question, entry)?;
    let val = providers::complete_with_options(config, &msgs, "", options, on_delta, cancel)?;
    Ok(MultiResponse {
        slot: FUSE_SLOT.into(),
        model: config.model.clone(),
        content: val["content"].as_str().unwrap_or_default().to_owned(),
        reasoning: val["reasoning"].as_str().unwrap_or_default().to_owned(),
        error: None,
        usage: val["usage"].clone(),
        extra: BTreeMap::new(),
    })
}

/// Side / Mini chat store (`store/mini/<chat>.json`), supporting optional AES-GCM sealing.
#[derive(Clone)]
pub struct MiniChatStore {
    store: Store,
    chat: String,
    key: Option<SecretKey>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct MiniChatState {
    #[serde(default)]
    pub quote: String,
    #[serde(default)]
    pub message_index: Option<usize>,
    #[serde(default)]
    pub messages: Vec<Value>,
    #[serde(default)]
    pub apart: String,
}

impl MiniChatStore {
    pub fn new(store: Store, chat: impl Into<String>, key: Option<SecretKey>) -> Self {
        Self {
            store,
            chat: chat.into(),
            key,
        }
    }

    fn store_key(&self) -> String {
        format!("mini/{}", self.chat)
    }

    pub fn load(&self) -> Result<MiniChatState> {
        let Some(value) = self.store.read(&self.store_key())? else {
            return Ok(MiniChatState::default());
        };
        let body = if let Some(sealed) = value.get("sealed") {
            let key = self.key.as_ref().context("Conversation is locked")?;
            key.open(&serde_json::from_value::<Sealed>(sealed.clone())?)?
        } else {
            value
        };
        serde_json::from_value(body).context("Invalid mini chat state")
    }

    pub fn save(&self, state: &MiniChatState) -> Result<()> {
        if state.messages.is_empty() && state.quote.trim().is_empty() {
            self.store.remove(&self.store_key())?;
            return Ok(());
        }
        let body = serde_json::to_value(state)?;
        let value = if let Some(key) = &self.key {
            json!({"version": 1, "sealed": key.seal(&body)?})
        } else {
            body
        };
        self.store.write(&self.store_key(), &value)
    }

    pub fn remove(&self) -> Result<()> {
        self.store.remove(&self.store_key())?;
        Ok(())
    }

    pub fn reseal(&self, new_key: Option<&SecretKey>) -> Result<()> {
        let state = self.load()?;
        let next = MiniChatStore::new(self.store.clone(), self.chat.clone(), new_key.cloned());
        next.save(&state)
    }
}
