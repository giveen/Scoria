//! Native turn message queue, mid-turn interjections, send-now, predictions, and ghost-thinking
//! (`queued-ring.js`, `predictions.js`, `ghost-thinking.js`).
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::{
    collections::VecDeque,
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering},
    },
};

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct QueuedTurn {
    pub id: String,
    pub text: String,
    #[serde(default)]
    pub attachments: Vec<Value>,
    pub created_ms: i64,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct QueueRingSnapshot {
    pub pending: usize,
    pub active: bool,
}

/// Thread-safe turn queue shared between composer UI and the running agent loop.
#[derive(Clone, Default)]
pub struct TurnQueue {
    inner: Arc<Mutex<QueueInner>>,
}

#[derive(Default)]
struct QueueInner {
    turns: VecDeque<QueuedTurn>,
    interjections: VecDeque<QueuedTurn>,
    active: bool,
}

impl TurnQueue {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn set_active(&self, active: bool) {
        if let Ok(mut guard) = self.inner.lock() {
            guard.active = active;
        }
    }

    pub fn snapshot(&self) -> QueueRingSnapshot {
        self.inner
            .lock()
            .map(|g| QueueRingSnapshot {
                pending: g.turns.len(),
                active: g.active,
            })
            .unwrap_or_default()
    }

    pub fn enqueue(&self, text: impl Into<String>, attachments: Vec<Value>, now_ms: i64) -> String {
        let id = uuid::Uuid::new_v4().to_string();
        let turn = QueuedTurn {
            id: id.clone(),
            text: text.into(),
            attachments,
            created_ms: now_ms,
        };
        if let Ok(mut guard) = self.inner.lock() {
            guard.turns.push_back(turn);
        }
        id
    }

    pub fn list(&self) -> Vec<QueuedTurn> {
        self.inner
            .lock()
            .map(|g| g.turns.iter().cloned().collect())
            .unwrap_or_default()
    }

    pub fn remove(&self, id: &str) -> bool {
        self.inner
            .lock()
            .map(|mut g| {
                let before = g.turns.len();
                g.turns.retain(|t| t.id != id);
                g.turns.len() != before
            })
            .unwrap_or(false)
    }

    pub fn edit(&self, id: &str, new_text: impl Into<String>) -> bool {
        let text = new_text.into();
        self.inner
            .lock()
            .map(|mut g| {
                if let Some(t) = g.turns.iter_mut().find(|t| t.id == id) {
                    t.text = text;
                    true
                } else {
                    false
                }
            })
            .unwrap_or(false)
    }

    /// Move a queued item (or all queued items) into the in-loop interjection buffer.
    pub fn promote_interjection(&self, id: Option<&str>) -> usize {
        let Ok(mut guard) = self.inner.lock() else {
            return 0;
        };
        match id {
            Some(target) => {
                if let Some(pos) = guard.turns.iter().position(|t| t.id == target)
                    && let Some(item) = guard.turns.remove(pos)
                {
                    guard.interjections.push_back(item);
                    return 1;
                }
                0
            }
            None => {
                let count = guard.turns.len();
                while let Some(item) = guard.turns.pop_front() {
                    guard.interjections.push_back(item);
                }
                count
            }
        }
    }

    /// Drained by the agent loop between tool batches.
    pub fn take_interjections(&self) -> Vec<QueuedTurn> {
        self.inner
            .lock()
            .map(|mut g| g.interjections.drain(..).collect())
            .unwrap_or_default()
    }

    /// Popped when the current turn finishes normally.
    pub fn pop_next_turn(&self) -> Option<QueuedTurn> {
        self.inner.lock().ok().and_then(|mut g| g.turns.pop_front())
    }

    /// Cancel an active turn immediately and return the queued item (or all items) to send now.
    pub fn prepare_send_now(
        &self,
        id: Option<&str>,
        active_cancel: &AtomicBool,
    ) -> Option<QueuedTurn> {
        active_cancel.store(true, Ordering::Release);
        let Ok(mut guard) = self.inner.lock() else {
            return None;
        };
        if let Some(target) = id {
            let pos = guard.turns.iter().position(|t| t.id == target)?;
            guard.turns.remove(pos)
        } else {
            guard.turns.pop_front()
        }
    }
}

/// Build follow-up prediction prompt (`src/agent/predictions.js`).
pub fn prediction_messages(last_user: &str, last_assistant: &str, locale: &str) -> Vec<Value> {
    let prompt = format!(
        "Suggest up to 3 short, natural next follow-up messages the user might send next, in locale '{locale}'.\n\
        Return JSON array of strings only, each under 80 characters. No numbering, no explanations.\n\n\
        User: {last_user}\nAssistant: {last_assistant}"
    );
    vec![json!({"role": "user", "content": prompt})]
}

/// Parse, deduplicate, and bound predicted follow-up suggestions.
pub fn parse_predictions(raw: &str) -> Vec<String> {
    let trimmed = raw.trim();
    let candidate = if let (Some(a), Some(b)) = (trimmed.find('['), trimmed.rfind(']'))
        && b > a
    {
        &trimmed[a..=b]
    } else {
        trimmed
    };
    let mut out = Vec::new();
    if let Ok(Value::Array(items)) = serde_json::from_str::<Value>(candidate) {
        for item in items {
            if let Some(s) = item.as_str() {
                let clean = s.split_whitespace().collect::<Vec<_>>().join(" ");
                if !clean.is_empty()
                    && clean.chars().count() <= 96
                    && !out
                        .iter()
                        .any(|prev: &String| prev.eq_ignore_ascii_case(&clean))
                {
                    out.push(clean);
                    if out.len() >= 3 {
                        break;
                    }
                }
            }
        }
    }
    out
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ThinkingPhase {
    Connecting,
    Reasoning,
    Tool(usize),
    Writing,
}

impl ThinkingPhase {
    pub fn label(&self) -> String {
        match self {
            Self::Connecting => "Connecting".into(),
            Self::Reasoning => "Thinking".into(),
            Self::Tool(1) => "Running tool".into(),
            Self::Tool(n) => format!("Running {n} tools"),
            Self::Writing => "Writing".into(),
        }
    }
}

pub fn format_thinking_elapsed(ms: u64) -> String {
    let secs = (ms as f64 / 1000.0).max(0.1);
    if secs < 10.0 {
        format!("{secs:.1}s")
    } else if secs < 60.0 {
        format!("{}s", secs.round() as u64)
    } else {
        let total = secs.round() as u64;
        format!("{}m {}s", total / 60, total % 60)
    }
}
