//! Conversation-scoped ASK exceptions in the original permissions/<id> format.
//! Reads are deliberately uncached so another pane's reset applies to the next tool.
use crate::{
    crypto::{Sealed, SecretKey},
    store::{Store, Transaction},
};
use anyhow::{Context, Result, ensure};
use serde_json::{Value, json};
use std::sync::{
    Arc, Mutex,
    atomic::{AtomicBool, Ordering},
};

const MAX_RULES: usize = 128;
const MAX_KEY: usize = 16_000;

struct Access {
    key: Option<SecretKey>,
}
/// Application-owned access, shared only by this conversation's live owners.
/// Revocation drops the protected key for every clone, including a waiting worker.
#[derive(Clone)]
pub struct Grants {
    store: Store,
    id: String,
    access: Arc<Mutex<Option<Access>>>,
}
impl Grants {
    pub fn new(store: Store, id: String, key: Option<SecretKey>) -> Self {
        Self {
            store,
            id,
            access: Arc::new(Mutex::new(Some(Access { key }))),
        }
    }
    pub fn revoke(&self) {
        if let Ok(mut access) = self.access.lock() {
            *access = None;
        }
    }
    pub fn rules(&self) -> Result<Vec<String>> {
        let access = self
            .access
            .lock()
            .map_err(|_| anyhow::anyhow!("Permission access is unavailable"))?;
        let access = access.as_ref().context("Permission access was revoked")?;
        self.store.transaction(|tx| {
            let key = key_for(tx, &self.id, access.key.as_ref())?;
            read(tx, &self.id, key)
        })
    }
    /// Storage/lock failures never grant permission.
    pub fn contains(&self, rule: &str) -> bool {
        self.rules()
            .is_ok_and(|rules| rules.iter().any(|key| key == rule))
    }
    /// Save atomically before the caller answers Allow. Failure must leave its card pending.
    pub fn allow(&self, rule: &str, cancel: &AtomicBool) -> Result<()> {
        self.allow_unless(rule, || cancel.load(Ordering::Acquire))
    }
    pub fn allow_unless(&self, rule: &str, cancelled: impl Fn() -> bool) -> Result<()> {
        ensure!(
            !rule.is_empty() && rule.encode_utf16().count() <= MAX_KEY,
            "Invalid permission rule"
        );
        let access = self
            .access
            .lock()
            .map_err(|_| anyhow::anyhow!("Permission access is unavailable"))?;
        let access = access.as_ref().context("Permission access was revoked")?;
        self.store.transaction(|tx| {
            let key = key_for(tx, &self.id, access.key.as_ref())?;
            let mut rules = read(tx, &self.id, key)?;
            if !rules.iter().any(|saved| saved == rule) {
                ensure!(
                    rules.len() < MAX_RULES,
                    "This conversation already has 128 permission rules"
                );
                rules.push(rule.to_owned());
            }
            let body = json!({"rules":rules});
            let value = if let Some(key) = key {
                json!({"version":1,"sealed":key.seal(&body)?})
            } else {
                json!({"version":1,"rules":rules})
            };
            ensure!(!cancelled(), "Request cancelled");
            tx.write(&format!("permissions/{}", self.id), &value)
        })
    }
    pub fn reset(&self) -> Result<()> {
        let access = self
            .access
            .lock()
            .map_err(|_| anyhow::anyhow!("Permission access is unavailable"))?;
        let access = access.as_ref().context("Permission access was revoked")?;
        self.store.transaction(|tx| {
            key_for(tx, &self.id, access.key.as_ref())?;
            tx.remove(&format!("permissions/{}", self.id))
        })
    }
}
fn key_for<'a>(
    tx: &Transaction<'_>,
    id: &str,
    key: Option<&'a SecretKey>,
) -> Result<Option<&'a SecretKey>> {
    ensure!(
        !id.is_empty()
            && id
                .bytes()
                .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == b'-'),
        "Invalid conversation identifier"
    );
    let index = tx.read("index")?.context("Conversation is gone")?;
    let chat = index["chats"]
        .as_array()
        .and_then(|chats| chats.iter().find(|chat| chat["id"] == id))
        .context("Conversation is gone")?;
    if chat.get("lock").is_some() {
        Ok(Some(key.context("Conversation is locked")?))
    } else {
        Ok(None)
    }
}
fn read(tx: &Transaction<'_>, id: &str, key: Option<&SecretKey>) -> Result<Vec<String>> {
    let Some(value) = tx.read(&format!("permissions/{id}"))? else {
        return Ok(Vec::new());
    };
    let body = if let Some(sealed) = value.get("sealed") {
        key.context("Conversation is locked")?
            .open(&serde_json::from_value::<Sealed>(sealed.clone())?)?
    } else {
        value
    };
    let mut rules = Vec::new();
    if let Some(values) = body.get("rules").and_then(Value::as_array) {
        for value in values {
            if let Some(key) = value.as_str()
                && key.encode_utf16().count() <= MAX_KEY
                && !rules.iter().any(|saved| saved == key)
            {
                rules.push(key.to_owned());
                if rules.len() == MAX_RULES {
                    break;
                }
            }
        }
    }
    Ok(rules)
}
