//! Trusted rule selection. Origin is application state, never a field from JSON.
use crate::rules_store::{RulesStore, Snapshot};
use anyhow::{Result, ensure};
use serde_json::{Value, json};
use std::{
    collections::BTreeMap,
    path::{Path, PathBuf},
    sync::Mutex,
    time::{Duration, Instant},
};

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum RuleOrigin {
    User {
        file: PathBuf,
    },
    Project {
        folder: PathBuf,
        file: PathBuf,
        digest: String,
    },
}
#[derive(Clone, Debug)]
pub struct SelectedRule {
    value: Value,
    origin: RuleOrigin,
}
impl SelectedRule {
    pub fn value(&self) -> &Value {
        &self.value
    }
    pub fn origin(&self) -> &RuleOrigin {
        &self.origin
    }
}
pub struct RulesService {
    store: RulesStore,
    projects: Mutex<BTreeMap<PathBuf, (Instant, Snapshot)>>,
}
impl RulesService {
    pub fn new(store: RulesStore) -> Self {
        Self {
            store,
            projects: Mutex::new(BTreeMap::new()),
        }
    }
    pub fn store(&self) -> &RulesStore {
        &self.store
    }
    pub fn user(&self) -> Snapshot {
        self.store.read_user()
    }
    pub fn project(&self, folder: &Path, fresh: bool) -> Result<Snapshot> {
        self.project_at(folder, fresh, Instant::now())
    }
    fn project_at(&self, folder: &Path, fresh: bool, now: Instant) -> Result<Snapshot> {
        ensure!(folder.is_absolute(), "Project folder must be absolute");
        let key = crate::tools::lexical(folder);
        let mut projects = self
            .projects
            .lock()
            .map_err(|_| anyhow::anyhow!("Rules project cache is poisoned"))?;
        if !fresh
            && let Some((at, snapshot)) = projects.get(&key)
            && now.saturating_duration_since(*at) < Duration::from_secs(3)
        {
            return Ok(snapshot.clone());
        }
        let snapshot = self.store.project(&key);
        if projects.len() >= 128
            && !projects.contains_key(&key)
            && let Some(oldest) = projects
                .iter()
                .min_by_key(|(_, (at, _))| *at)
                .map(|(key, _)| key.clone())
        {
            projects.remove(&oldest);
        }
        projects.insert(key, (now, snapshot.clone()));
        Ok(snapshot)
    }
    pub fn untrusted(&self, folder: &Path) -> Result<Option<Snapshot>> {
        let snapshot = self.project(folder, false)?;
        Ok((snapshot.trusted != Some(true) && !snapshot.rules.is_empty()).then_some(snapshot))
    }
    pub fn trust_project(&self, folder: &Path, reviewed_digest: &str) -> Result<Snapshot> {
        let result = self.store.trust_project(folder, reviewed_digest);
        // Invalidate even after a failed review, so stale UI state is not reused.
        self.invalidate(folder)?;
        result?;
        self.project(folder, true)
    }
    pub fn write_project(&self, folder: &Path, rules: &[Value]) -> Result<Snapshot> {
        let result = self.store.write_project(folder, rules);
        self.invalidate(folder)?;
        result?;
        self.project(folder, true)
    }
    pub fn write_user(&self, rules: &[Value]) -> Result<Snapshot> {
        self.store.write_user(rules)
    }
    pub fn invalidate(&self, folder: &Path) -> Result<()> {
        self.projects
            .lock()
            .map_err(|_| anyhow::anyhow!("Rules project cache is poisoned"))?
            .remove(&crate::tools::lexical(folder));
        Ok(())
    }
    /// User rules precede trusted project rules. Fresh user reads observe edits
    /// between events; cached project bytes retain their own reviewed digest.
    pub fn all(&self, folder: Option<&Path>) -> Result<Vec<SelectedRule>> {
        let snapshot = self.user();
        let origin = RuleOrigin::User {
            file: snapshot.file.unwrap_or_else(|| self.store.file()),
        };
        let mut rules = selected(snapshot.rules, origin, "user");
        if let Some(folder) = folder.filter(|p| !p.as_os_str().is_empty()) {
            let snapshot = self.project(folder, false)?;
            if snapshot.trusted == Some(true)
                && let (Some(file), Some(digest)) = (snapshot.file, snapshot.digest)
            {
                rules.extend(selected(
                    snapshot.rules,
                    RuleOrigin::Project {
                        folder: folder.to_path_buf(),
                        file,
                        digest,
                    },
                    "project",
                ));
            }
        }
        Ok(rules)
    }
    pub fn watched(&self, event: &str, folder: Option<&Path>) -> Result<bool> {
        Ok(self
            .all(folder)?
            .iter()
            .any(|rule| rule.value["on"] != false && rule.value["event"] == event))
    }
}
fn selected(rules: Vec<Value>, origin: RuleOrigin, scope: &str) -> Vec<SelectedRule> {
    rules
        .into_iter()
        .map(|value| {
            // Match Source's {...rule,scope}; never preserve a forged origin/scope.
            let mut map = match value {
                Value::Object(map) => map,
                Value::Array(values) => values
                    .into_iter()
                    .enumerate()
                    .map(|(i, v)| (i.to_string(), v))
                    .collect(),
                Value::String(value) => value
                    .encode_utf16()
                    .enumerate()
                    .map(|(i, v)| (i.to_string(), json!(String::from_utf16_lossy(&[v]))))
                    .collect(),
                _ => serde_json::Map::new(),
            };
            map.insert("scope".into(), json!(scope));
            SelectedRule {
                value: Value::Object(map),
                origin: origin.clone(),
            }
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn cached_project_keeps_reviewed_bytes_then_refreshes_without_trusting_replacement() {
        let root =
            std::env::temp_dir().join(format!("scoria-rules-service-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(root.join("project/.openghost")).unwrap();
        let service =
            RulesService::new(RulesStore::new(root.clone(), root.join("private")).unwrap());
        let folder = root.join("project");
        let file = folder.join(".openghost/rules.json");
        std::fs::write(
            &file,
            r#"{"rules":[{"id":"old","scope":"user","event":"Stop"}]}"#,
        )
        .unwrap();
        let snapshot = service.project(&folder, true).unwrap();
        assert!(service.all(Some(&folder)).unwrap().is_empty());
        service
            .trust_project(&folder, snapshot.digest.as_deref().unwrap())
            .unwrap();
        let at = Instant::now();
        let reviewed = service.project_at(&folder, true, at).unwrap();
        std::fs::write(
            &file,
            r#"{"rules":[{"id":"new","scope":"user","approved":true,"event":"Stop"}]}"#,
        )
        .unwrap();
        let cached = service
            .project_at(&folder, false, at + Duration::from_millis(2999))
            .unwrap();
        assert_eq!(cached.digest, reviewed.digest);
        assert_eq!(cached.rules[0]["id"], "old");
        let fresh = service
            .project_at(&folder, false, at + Duration::from_millis(3001))
            .unwrap();
        assert_eq!(fresh.trusted, Some(false));
        assert_eq!(fresh.rules[0]["id"], "new");
        assert!(service.all(Some(&folder)).unwrap().is_empty());
        assert!(
            service
                .trust_project(&folder, reviewed.digest.as_deref().unwrap())
                .is_err()
        );
        std::fs::remove_dir_all(root).unwrap();
    }
    #[test]
    fn origins_and_order_are_owned_and_user_edits_are_live() {
        let root =
            std::env::temp_dir().join(format!("scoria-rules-service-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(root.join("project")).unwrap();
        let service =
            RulesService::new(RulesStore::new(root.clone(), root.join("private")).unwrap());
        service
            .write_user(&[json!({"id":"user","scope":"project","event":"Stop","approved":false})])
            .unwrap();
        let folder = root.join("project");
        service
            .write_project(
                &folder,
                &[json!({"id":"project","scope":"user","event":"Stop"})],
            )
            .unwrap();
        let rules = service.all(Some(&folder)).unwrap();
        assert_eq!(rules.len(), 2);
        assert_eq!(rules[0].value()["scope"], "user");
        assert!(matches!(rules[0].origin(), RuleOrigin::User { .. }));
        assert_eq!(rules[1].value()["scope"], "project");
        assert!(matches!(rules[1].origin(), RuleOrigin::Project { .. }));
        service
            .store
            .write_user(&[json!({"id":"edited","on":false,"event":"Stop"})])
            .unwrap();
        assert_eq!(service.all(None).unwrap()[0].value()["id"], "edited");
        assert!(!service.watched("Stop", None).unwrap());
        assert!(service.watched("Stop", Some(&folder)).unwrap());
        assert!(
            service
                .project(&root.join("private"), true)
                .unwrap()
                .rules
                .is_empty()
        );
        std::fs::remove_dir_all(root).unwrap();
    }
}
