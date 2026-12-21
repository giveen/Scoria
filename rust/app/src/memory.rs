//! Source `store/memory`: one shared memory of the user, read and edited by
//! Settings → Memory and the memory tool of every chat.
use crate::store::Store;
use anyhow::Result;
use serde_json::{Value, json};

pub const KEY: &str = "memory";
pub const MAX_RECORDS: usize = 60;
pub const MAX_TEXT: usize = 400;

pub fn clean(text: &str) -> String {
    let collapsed = text.split_whitespace().collect::<Vec<_>>().join(" ");
    let mut units = 0;
    let mut out = String::new();
    for ch in collapsed.chars() {
        let width = ch.len_utf16();
        if units + width > MAX_TEXT {
            break;
        }
        units += width;
        out.push(ch);
    }
    out
}

fn now_ms() -> i64 {
    chrono::Utc::now().timestamp_millis()
}

/// Parse a saved memory value with Source's sanitizing and id rules.
#[derive(Clone, Debug, PartialEq)]
pub struct Memory {
    pub on: bool,
    pub next: u64,
    pub items: Vec<Value>,
}

impl Default for Memory {
    fn default() -> Self {
        Self {
            on: true,
            next: 1,
            items: Vec::new(),
        }
    }
}

impl Memory {
    pub fn from_value(previous: Option<Value>) -> Self {
        let Some(value) = previous else {
            return Self::default();
        };
        let on = value.get("on") != Some(&Value::Bool(false));
        let items: Vec<Value> = value["items"]
            .as_array()
            .into_iter()
            .flatten()
            .filter(|item| {
                item.get("id").is_some_and(crate::localization::js_truthy)
                    && item
                        .get("text")
                        .and_then(Value::as_str)
                        .is_some_and(|text| !text.trim().is_empty())
            })
            .take(MAX_RECORDS)
            .cloned()
            .collect();
        let mut next = value["next"].as_u64().unwrap_or(1).max(1);
        for item in &items {
            if let Some(number) = item["id"]
                .as_str()
                .and_then(|id| id.strip_prefix('m'))
                .and_then(|n| n.parse::<u64>().ok())
            {
                next = next.max(number.saturating_add(1));
            }
        }
        Self { on, next, items }
    }

    pub fn load(store: &Store) -> Result<Self> {
        Ok(Self::from_value(store.read(KEY)?))
    }

    pub fn save(&self, store: &Store) -> Result<()> {
        store.write(
            KEY,
            &json!({"version":1,"on":self.on,"next":self.next,"items":self.items}),
        )
    }

    /// Load, apply one change, and save only when the closure reports a change.
    pub fn mutate(store: &Store, change: impl FnOnce(&mut Self) -> bool) -> Result<bool> {
        let mut memory = Self::load(store)?;
        let changed = change(&mut memory);
        if changed {
            memory.save(store)?;
        }
        Ok(changed)
    }

    pub fn lines(&self) -> String {
        self.items
            .iter()
            .map(|item| {
                format!(
                    "- [{}] {}",
                    item["id"].as_str().unwrap_or(""),
                    item["text"].as_str().unwrap_or("")
                )
            })
            .collect::<Vec<_>>()
            .join("\n")
    }

    pub fn find(&self, id: &str) -> Option<&Value> {
        self.items
            .iter()
            .find(|item| item["id"].as_str() == Some(id))
    }

    pub fn find_index(&self, id: &str) -> Option<usize> {
        self.items
            .iter()
            .position(|item| item["id"].as_str() == Some(id))
    }

    pub fn full(&self) -> bool {
        self.items.len() >= MAX_RECORDS
    }

    pub fn add(&mut self, text: &str, by: &str) -> Option<Value> {
        self.add_with_now(text, by, now_ms())
    }

    pub fn add_with_now(&mut self, text: &str, by: &str, now: i64) -> Option<Value> {
        let value = clean(text);
        if value.is_empty() || self.full() {
            return None;
        }
        let item = json!({
            "id": format!("m{}", self.next),
            "text": value,
            "at": now,
            "by": by
        });
        self.next += 1;
        self.items.push(item.clone());
        Some(item)
    }

    pub fn update(&mut self, id: &str, text: &str, by: &str) -> Option<Value> {
        self.update_with_now(id, text, by, now_ms())
    }

    pub fn update_with_now(&mut self, id: &str, text: &str, by: &str, now: i64) -> Option<Value> {
        let index = self.find_index(id)?;
        let value = clean(text);
        if value.is_empty() {
            return None;
        }
        if self.items[index]["text"].as_str() == Some(value.as_str()) {
            return Some(self.items[index].clone());
        }
        self.items[index]["text"] = json!(value);
        self.items[index]["at"] = json!(now);
        self.items[index]["by"] = json!(by);
        Some(self.items[index].clone())
    }

    pub fn remove(&mut self, id: &str) -> Option<Value> {
        let index = self.find_index(id)?;
        Some(self.items.remove(index))
    }

    pub fn clear(&mut self) {
        self.items.clear();
    }
}

/// Move a pre-store profile's `native-preferences.json` records into the Source
/// memory store once. An existing store file is never overwritten.
pub fn migrate_legacy(store: &Store, legacy_on: bool, legacy_items: &[String]) -> Result<bool> {
    if store.read(KEY)?.is_some() {
        return Ok(false);
    }
    if legacy_items.is_empty() && legacy_on {
        return Ok(false);
    }
    let mut memory = Memory {
        on: legacy_on,
        ..Memory::default()
    };
    for text in legacy_items {
        memory.add(text, "user");
    }
    memory.save(store)?;
    Ok(true)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fixture(name: &str) -> (std::path::PathBuf, Store) {
        let root =
            std::env::temp_dir().join(format!("scoria-memory-{name}-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&root).unwrap();
        let store = Store::new(root.clone());
        (root, store)
    }

    #[test]
    fn store_round_trip_matches_source_schema_and_operations() {
        let (root, store) = fixture("round-trip");
        let mut memory = Memory::default();
        let first = memory
            .add_with_now("Likes  coffee\nand tea.", "agent", 10)
            .unwrap();
        assert_eq!(first["id"], "m1");
        assert_eq!(first["text"], "Likes coffee and tea.");
        assert_eq!(first["by"], "agent");
        let second = memory
            .add_with_now("Works as a designer", "user", 11)
            .unwrap();
        assert_eq!(second["id"], "m2");
        memory.save(&store).unwrap();
        let saved = store.read("memory").unwrap().unwrap();
        assert_eq!(
            saved,
            json!({"version":1,"on":true,"next":3,"items":[
                {"id":"m1","text":"Likes coffee and tea.","at":10,"by":"agent"},
                {"id":"m2","text":"Works as a designer","at":11,"by":"user"}
            ]})
        );
        let loaded = Memory::load(&store).unwrap();
        assert_eq!(loaded, memory);
        let mut loaded = loaded;
        let updated = loaded
            .update_with_now("m1", "Likes tea", "user", 12)
            .unwrap();
        assert_eq!(updated["text"], "Likes tea");
        assert_eq!(updated["by"], "user");
        assert_eq!(updated["at"], 12);
        let same = loaded
            .update_with_now("m1", "Likes tea", "agent", 13)
            .unwrap();
        assert_eq!(same["at"], 12);
        assert_eq!(loaded.remove("m1").unwrap()["id"], "m1");
        assert!(loaded.remove("m1").is_none());
        loaded.clear();
        assert!(loaded.items.is_empty());
        assert_eq!(loaded.next, 3);
        loaded.save(&store).unwrap();
        let changed = Memory::mutate(&store, |memory| {
            memory.add("Mutated record", "user").is_some()
        })
        .unwrap();
        assert!(changed);
        assert_eq!(Memory::load(&store).unwrap().items.len(), 1);
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn clean_limits_utf16_units_and_load_accepts_truthy_ids() {
        assert_eq!(clean(&"a".repeat(401)).len(), MAX_TEXT);
        let emoji = clean(&"😀".repeat(201));
        assert_eq!(emoji.encode_utf16().count(), MAX_TEXT);
        assert_eq!(emoji.chars().count(), 200);
        let mixed = clean(&format!("{}😀", "a".repeat(399)));
        assert_eq!(mixed.encode_utf16().count(), 399);
        assert_eq!(mixed, "a".repeat(399));
        let memory = Memory::from_value(Some(json!({
            "version": 1,
            "on": true,
            "next": 1,
            "items": [
                {"id": 7, "text": "Numbered"},
                {"id": "m2", "text": "String"},
                {"id": 0, "text": "Dropped"},
                {"id": "", "text": "Dropped"}
            ]
        })));
        assert_eq!(memory.items.len(), 2);
        assert_eq!(memory.items[0]["id"], 7);
        assert_eq!(memory.next, 3);
    }

    #[test]
    fn migration_keeps_existing_store_and_defaults_to_on() {
        let (root, store) = fixture("migrate");
        assert!(!migrate_legacy(&store, true, &[]).unwrap());
        assert!(store.read("memory").unwrap().is_none());
        assert!(migrate_legacy(&store, false, &["Old record".into()]).unwrap());
        let memory = Memory::load(&store).unwrap();
        assert!(!memory.on);
        assert_eq!(memory.items[0]["text"], "Old record");
        assert_eq!(memory.next, 2);
        assert!(!migrate_legacy(&store, true, &["Ignored".into()]).unwrap());
        assert_eq!(Memory::load(&store).unwrap().items.len(), 1);
        std::fs::remove_dir_all(root).unwrap();
    }
}
