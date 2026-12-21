use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::BTreeMap;

#[derive(Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct Preferences {
    pub theme: String,
    pub language: String,
    pub instructions: String,
    pub compact_at: f64,
    pub predictions: bool,
    pub notifications: bool,
    pub sound: bool,
    pub memory: bool,
    pub width: String,
    pub transparency: bool,
    pub model: String,
    pub effort: String,
    pub mode: String,
    pub provider: String,
    pub workspace: String,
    pub memories: Vec<String>,
    pub rules: Vec<String>,
    pub files: Vec<String>,
    pub notes: BTreeMap<String, String>,
    #[serde(flatten)]
    pub extra: BTreeMap<String, Value>,
}

impl Default for Preferences {
    fn default() -> Self {
        Self {
            theme: "basalt".into(),
            language: "en".into(),
            instructions: String::new(),
            compact_at: 0.9,
            predictions: true,
            notifications: true,
            sound: true,
            memory: true,
            width: "narrow".into(),
            transparency: true,
            model: String::new(),
            effort: "high".into(),
            mode: "ask".into(),
            provider: "basalt".into(),
            workspace: String::new(),
            memories: Vec::new(),
            rules: Vec::new(),
            files: Vec::new(),
            notes: BTreeMap::new(),
            extra: BTreeMap::new(),
        }
    }
}

impl Preferences {
    /// Remove stale legacy memory fields after migration or when the shared
    /// store exists. Clean preferences are left untouched.
    pub fn clear_legacy_memory(&mut self, store: &scoria::store::Store) -> anyhow::Result<bool> {
        if self.memory && self.memories.is_empty() {
            return Ok(false);
        }
        let mut baseline = serde_json::to_value(&*self)?;
        self.memory = true;
        self.memories.clear();
        self.save(store, &mut baseline)?;
        Ok(true)
    }

    /// Merge only fields edited by this pane; another pane may have saved meanwhile.
    pub fn save(
        &mut self,
        store: &scoria::store::Store,
        baseline: &mut Value,
    ) -> anyhow::Result<()> {
        let local = serde_json::to_value(&*self)?;
        let before = baseline
            .as_object()
            .ok_or_else(|| anyhow::anyhow!("Invalid preferences baseline"))?;
        let after = local
            .as_object()
            .ok_or_else(|| anyhow::anyhow!("Invalid preferences"))?;
        let saved = store.update("native-preferences", |latest| {
            let current: Self = latest
                .map(serde_json::from_value)
                .transpose()?
                .unwrap_or_default();
            let mut current = serde_json::to_value(current)?;
            let current = current
                .as_object_mut()
                .ok_or_else(|| anyhow::anyhow!("Invalid stored preferences"))?;
            for (key, value) in after {
                if before.get(key) != Some(value) {
                    current.insert(key.clone(), value.clone());
                }
            }
            for key in before.keys() {
                if !after.contains_key(key) {
                    current.remove(key);
                }
            }
            Ok(Value::Object(current.clone()))
        })?;
        *self = serde_json::from_value(saved.clone())?;
        *baseline = saved;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn stale_panes_preserve_independent_preference_changes() {
        let root = std::env::temp_dir().join(format!("scoria-prefs-{}", uuid::Uuid::new_v4()));
        let store = scoria::store::Store::new(root.clone());
        let mut first = Preferences::default();
        let mut second = first.clone();
        let mut a = serde_json::to_value(&first).unwrap();
        let mut b = a.clone();
        first.instructions = "Changed in pane one".into();
        first.save(&store, &mut a).unwrap();
        second.theme = "light".into();
        second.save(&store, &mut b).unwrap();
        assert_eq!(second.instructions, "Changed in pane one");
        first.sound = false;
        first.save(&store, &mut a).unwrap();
        assert_eq!(first.theme, "light");
        assert!(!first.sound);
        assert_eq!(first.instructions, "Changed in pane one");
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn legacy_memory_cleanup_only_writes_stale_fields() {
        let root =
            std::env::temp_dir().join(format!("scoria-prefs-memory-{}", uuid::Uuid::new_v4()));
        let store = scoria::store::Store::new(root.clone());
        let mut prefs = Preferences::default();
        assert!(!prefs.clear_legacy_memory(&store).unwrap());
        assert!(store.read("native-preferences").unwrap().is_none());
        prefs.memory = false;
        prefs.memories = vec!["Old record".into()];
        assert!(prefs.clear_legacy_memory(&store).unwrap());
        assert!(prefs.memory);
        assert!(prefs.memories.is_empty());
        let saved = store.read("native-preferences").unwrap().unwrap();
        assert_eq!(saved["memory"], true);
        assert_eq!(saved["memories"], serde_json::json!([]));
        assert!(!prefs.clear_legacy_memory(&store).unwrap());
        std::fs::remove_dir_all(root).unwrap();
    }
}
