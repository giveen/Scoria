//! Source-compatible helper persistence, keyed per chat:
//! `store/helpers/<chat id>.json` holds `{version:1, items}` in the clear or
//! `{version:1, sealed}` with the chat's protection key. Old native raw arrays
//! stay readable and are rewritten in the Source envelope on the next save.
use crate::{
    crypto::{Sealed, SecretKey},
    store::Store,
};
use anyhow::Result;
use serde_json::{Value, json};

fn file_key(chat: &str) -> String {
    format!("helpers/{chat}")
}

fn items_of(body: &Value) -> Vec<Value> {
    if let Some(items) = body.as_array() {
        return items.clone();
    }
    body.get("items")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default()
}

/// Load the stored helper list for one chat. Missing keys mean no helpers.
/// Sealed records require the unlocked chat key; without it they read as empty.
pub fn load(store: &Store, chat: &str) -> Result<Vec<Value>> {
    load_with_key(store, chat, None)
}

pub fn load_with_key(store: &Store, chat: &str, key: Option<&SecretKey>) -> Result<Vec<Value>> {
    anyhow::ensure!(!chat.is_empty(), "Helper chat identity is empty");
    let Some(value) = store.read(&file_key(chat))? else {
        return Ok(Vec::new());
    };
    if value.is_array() {
        return Ok(items_of(&value));
    }
    if let Some(sealed) = value.get("sealed") {
        let Some(key) = key else {
            return Ok(Vec::new());
        };
        let body = key.open(&serde_json::from_value::<Sealed>(sealed.clone())?)?;
        return Ok(items_of(&body));
    }
    Ok(items_of(&value))
}

/// `Some(locked)` when the chat exists in the index; `None` when the chat is gone.
/// A profile without an index (unit tests, new profiles) behaves as a plain chat.
fn chat_locked(store: &Store, chat: &str) -> Result<Option<bool>> {
    let Some(index) = store.read("index")? else {
        return Ok(Some(false));
    };
    let Some(entry) = index
        .get("chats")
        .and_then(Value::as_array)
        .and_then(|chats| chats.iter().find(|entry| entry["id"] == chat))
    else {
        return Ok(None);
    };
    Ok(Some(entry.get("lock").is_some()))
}

/// Save the stored helper list for one chat. An empty list removes the key.
/// A locked chat without its key keeps its existing (sealed) file unchanged,
/// matching Source `saveHelpers`.
pub fn save(store: &Store, chat: &str, helpers: &[Value]) -> Result<()> {
    save_with_key(store, chat, helpers, None)
}

pub fn save_with_key(
    store: &Store,
    chat: &str,
    helpers: &[Value],
    key: Option<&SecretKey>,
) -> Result<()> {
    anyhow::ensure!(!chat.is_empty(), "Helper chat identity is empty");
    let locked = match chat_locked(store, chat)? {
        Some(locked) => locked,
        None => return Ok(()),
    };
    if locked && key.is_none() {
        return Ok(());
    }
    if helpers.is_empty() {
        return store.remove(&file_key(chat));
    }
    let body = json!({"items": helpers});
    let value = if let Some(key) = key.filter(|_| locked) {
        json!({"version": 1, "sealed": key.seal(&body)?})
    } else {
        let mut value = json!({"version": 1});
        value["items"] = json!(helpers);
        value
    };
    store.write(&file_key(chat), &value)
}

/// Remove a chat's helper record regardless of protection (permanent deletion).
pub fn remove(store: &Store, chat: &str) -> Result<()> {
    anyhow::ensure!(!chat.is_empty(), "Helper chat identity is empty");
    store.remove(&file_key(chat))
}
