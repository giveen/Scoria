use crate::store::Store;
use anyhow::{Result, bail};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::collections::BTreeMap;

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Chat {
    pub id: String,
    pub title: String,
    pub folder: String,
    pub space: Option<String>,
    pub created: i64,
    pub updated: i64,
    pub pinned: bool,
    pub archived: bool,
    pub trashed: bool,
    pub temporary: bool,
    #[serde(flatten)]
    pub extra: BTreeMap<String, Value>,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Conversation {
    pub version: u32,
    pub messages: Vec<Value>,
    pub tokens: u64,
    #[serde(flatten)]
    pub extra: BTreeMap<String, Value>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(default)]
pub struct Library {
    pub version: u32,
    pub folders: Vec<Value>,
    pub chats: Vec<Chat>,
    pub home: Value,
    #[serde(flatten)]
    pub extra: BTreeMap<String, Value>,
    #[serde(skip)]
    baseline: Value,
}

impl Default for Library {
    fn default() -> Self {
        Self {
            version: 1,
            folders: Vec::new(),
            chats: Vec::new(),
            home: json!({"collapsed": false}),
            extra: BTreeMap::new(),
            baseline: Value::Null,
        }
    }
}

impl Library {
    pub fn load(store: &Store) -> Result<Self> {
        let mut library: Self = store
            .read("index")?
            .map(serde_json::from_value)
            .transpose()
            .map(|v| v.unwrap_or_default())
            .map_err(anyhow::Error::from)?;
        library.baseline = serde_json::to_value(&library)?;
        Ok(library)
    }
    pub fn save(&mut self, store: &Store) -> Result<()> {
        let mut saved = self.clone();
        saved.chats.retain(|c| !c.temporary);
        let local = serde_json::to_value(&saved)?;
        let baseline = if self.baseline.is_null() {
            serde_json::to_value(Self::default())?
        } else {
            self.baseline.clone()
        };
        let merged = store.update("index", |latest| {
            let current = latest
                .map(serde_json::from_value::<Self>)
                .transpose()?
                .unwrap_or_default();
            let mut current = serde_json::to_value(current)?;
            for key in ["chats", "folders"] {
                current[key] = merge_records(
                    &baseline[key],
                    &local[key],
                    &current[key],
                    if key == "chats" { "id" } else { "path" },
                )?;
            }
            let mut before = baseline.clone();
            let mut after = local.clone();
            for key in ["chats", "folders"] {
                let _ = before.as_object_mut().map(|v| v.remove(key));
                let _ = after.as_object_mut().map(|v| v.remove(key));
            }
            Ok(
                merge_value(Some(&before), Some(&after), Some(&current), "index")?
                    .unwrap_or(current),
            )
        })?;
        let temporary: Vec<_> = self.chats.iter().filter(|c| c.temporary).cloned().collect();
        let mut next: Self = serde_json::from_value(merged.clone())?;
        next.baseline = merged;
        next.chats.extend(temporary);
        *self = next;
        Ok(())
    }
    pub fn create(&mut self, text: &str, temporary: bool, folder: &str) -> String {
        let now = chrono::Utc::now().timestamp_millis();
        let id = uuid::Uuid::new_v4().to_string();
        let title = title_from(text);
        let (folder, space) = if folder.is_empty() {
            (
                std::env::var_os("SCORIA_CHATS_HOME")
                    .map(std::path::PathBuf::from)
                    .unwrap_or_else(|| dirs::home_dir().unwrap_or_default().join("Scoria/Chats"))
                    .to_string_lossy()
                    .into_owned(),
                Some(id.clone()),
            )
        } else {
            (folder.into(), None)
        };
        self.chats.push(Chat {
            id: id.clone(),
            space,
            title,
            folder,
            created: now,
            updated: now,
            temporary,
            ..Chat::default()
        });
        id
    }
    pub fn conversation(&self, store: &Store, id: &str) -> Result<Conversation> {
        let chat = self
            .chats
            .iter()
            .find(|c| c.id == id)
            .ok_or_else(|| anyhow::anyhow!("Chat does not exist"))?;
        if chat.extra.contains_key("lock") {
            bail!("This chat is password protected. Unlock it before reading its conversation.");
        }
        match store.read(&format!("chats/{id}"))? {
            Some(value) if value.get("sealed").is_some() => {
                bail!("Cannot open encrypted chat without its key")
            }
            Some(value) => Ok(serde_json::from_value(value)?),
            None => Ok(Conversation {
                version: 1,
                ..Conversation::default()
            }),
        }
    }
    pub fn save_conversation(
        &self,
        store: &Store,
        id: &str,
        conversation: &Conversation,
    ) -> Result<()> {
        let chat = self
            .chats
            .iter()
            .find(|c| c.id == id)
            .ok_or_else(|| anyhow::anyhow!("Chat does not exist"))?;
        if chat.temporary {
            return Ok(());
        }
        if chat.extra.contains_key("lock") {
            bail!("Refusing to overwrite protected chat");
        }
        store.write(&format!("chats/{id}"), &serde_json::to_value(conversation)?)
    }
}

fn merge_value(
    before: Option<&Value>,
    after: Option<&Value>,
    current: Option<&Value>,
    path: &str,
) -> Result<Option<Value>> {
    if before == after {
        return Ok(current.cloned());
    }
    if let (Some(Value::Object(before)), Some(Value::Object(after)), Some(Value::Object(current))) =
        (before, after, current)
    {
        let mut result = current.clone();
        let keys: std::collections::BTreeSet<_> = before.keys().chain(after.keys()).collect();
        for key in keys {
            match merge_value(
                before.get(key),
                after.get(key),
                current.get(key),
                &format!("{path}.{key}"),
            )? {
                Some(value) => {
                    result.insert(key.clone(), value);
                }
                None => {
                    result.remove(key);
                }
            }
        }
        return Ok(Some(Value::Object(result)));
    }
    if current != before && current != after {
        bail!("Another pane changed {path}; reload before replacing it");
    }
    Ok(after.cloned())
}
fn merge_records(before: &Value, after: &Value, current: &Value, key: &str) -> Result<Value> {
    fn keyed(value: &Value, key: &str) -> Result<BTreeMap<String, Value>> {
        let mut out = BTreeMap::new();
        for item in value
            .as_array()
            .ok_or_else(|| anyhow::anyhow!("Invalid library records"))?
        {
            let id = item[key]
                .as_str()
                .filter(|s| !s.is_empty())
                .ok_or_else(|| anyhow::anyhow!("Library record has no {key}"))?;
            if out.insert(id.into(), item.clone()).is_some() {
                bail!("Duplicate library record {id}");
            }
        }
        Ok(out)
    }
    let old = keyed(before, key)?;
    let new = keyed(after, key)?;
    let mut result = current
        .as_array()
        .cloned()
        .ok_or_else(|| anyhow::anyhow!("Invalid current library records"))?;
    let _ = keyed(current, key)?;
    for (id, was) in &old {
        if !new.contains_key(id)
            && let Some(at) = result.iter().position(|r| r[key].as_str() == Some(id))
        {
            if result[at] != *was {
                bail!("Another pane changed {id}; reload before deleting it");
            }
            result.remove(at);
        }
    }
    for item in after.as_array().into_iter().flatten() {
        let id = item[key]
            .as_str()
            .ok_or_else(|| anyhow::anyhow!("Invalid record identifier"))?;
        let before = old.get(id);
        if before == Some(item) {
            continue;
        }
        let at = result.iter().position(|r| r[key].as_str() == Some(id));
        let merged = merge_value(before, Some(item), at.map(|i| &result[i]), id)?;
        if let Some(merged) = merged {
            if let Some(at) = at {
                result[at] = merged;
            } else {
                result.push(merged);
            }
        }
    }
    Ok(Value::Array(result))
}

pub fn title_from(text: &str) -> String {
    let lines: Vec<_> = text
        .lines()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .collect();
    let line = lines
        .iter()
        .find(|s| !s.starts_with('>'))
        .copied()
        .or_else(|| lines.first().copied())
        .unwrap_or("New chat");
    if line.chars().count() > 60 {
        format!("{}…", line.chars().take(59).collect::<String>().trim_end())
    } else {
        line.into()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn quoted_lines_do_not_name_chat_when_a_plain_line_exists() {
        assert_eq!(
            title_from("> quoted text\n\nA new question"),
            "A new question"
        );
    }
    #[test]
    fn unknown_library_fields_survive_roundtrip() -> Result<()> {
        let value = json!({"version":1,"chats":[{"id":"one","title":"Hi","folder":"/x","lock":{"salt":"test"},"future":42}],"futureIndex":{"x":2}});
        let lib: Library = serde_json::from_value(value)?;
        let saved = serde_json::to_value(lib)?;
        assert_eq!(saved["futureIndex"]["x"], 2);
        assert_eq!(saved["chats"][0]["future"], 42);
        assert_eq!(saved["chats"][0]["lock"]["salt"], "test");
        Ok(())
    }
}
