//! Source rules files, exact-content project trust and read-only import discovery.
use crate::{js_value, store::Store, tools};
use anyhow::{Context, Result, ensure};
use serde::Serialize;
use serde_json::{Map, Value, json};
use sha2::{Digest, Sha256};
use std::{
    collections::{BTreeMap, VecDeque},
    fs,
    io::{Read, Write},
    path::{Path, PathBuf},
    sync::{Arc, Mutex},
};

pub const LOG_MOST: u64 = 2 * 1024 * 1024;
const PROJECT: &str = ".openghost/rules.json";
#[derive(Clone)]
pub struct RulesStore {
    inner: Arc<Inner>,
}
struct Inner {
    home: PathBuf,
    private: PathBuf,
    user: Store,
    projects: Mutex<BTreeMap<PathBuf, Store>>,
}
#[derive(Clone, Debug, Serialize)]
pub struct Snapshot {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub file: Option<PathBuf>,
    pub rules: Vec<Value>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub hooks: Option<Value>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub trusted: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub digest: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
}
impl Snapshot {
    fn empty(file: Option<PathBuf>) -> Self {
        Self {
            file,
            rules: vec![],
            hooks: None,
            trusted: None,
            digest: None,
            error: None,
        }
    }
}
#[derive(Clone, Debug, Serialize)]
pub struct ImportSource {
    pub file: PathBuf,
    pub scope: &'static str,
    pub hooks: Value,
}
struct Document {
    value: Option<Value>,
    digest: Option<String>,
    error: Option<String>,
}
fn digest(bytes: &[u8]) -> String {
    format!("{:x}", Sha256::digest(bytes))
}
fn read_regular(path: &Path, max: u64) -> Result<Option<Vec<u8>>> {
    let mut options = fs::OpenOptions::new();
    options.read(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.custom_flags(nix::libc::O_NONBLOCK | nix::libc::O_NOFOLLOW);
    }
    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt;
        options.custom_flags(0x00200000); // FILE_FLAG_OPEN_REPARSE_POINT
    }
    if let Ok(meta) = fs::symlink_metadata(path) {
        ensure!(
            meta.is_file() && !meta.file_type().is_symlink(),
            "Rules path must be a regular file"
        );
    }
    let mut file = match options.open(path) {
        Ok(file) => file,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(error) => return Err(error.into()),
    };
    let metadata = file.metadata()?;
    ensure!(
        metadata.is_file() && !metadata.file_type().is_symlink(),
        "Rules path must be a regular file"
    );
    ensure!(
        metadata.len() <= max,
        "Rules file exceeds the native private-reader limit"
    );
    let mut bytes = Vec::new();
    Read::by_ref(&mut file)
        .take(max + 1)
        .read_to_end(&mut bytes)?;
    ensure!(
        bytes.len() as u64 <= max,
        "Rules file exceeds the native private-reader limit"
    );
    Ok(Some(bytes))
}
fn read_json(path: &Path) -> Document {
    match read_regular(path, tools::MAX_FILE) {
        Ok(Some(bytes)) => {
            let hash = digest(&bytes);
            let text = String::from_utf8_lossy(&bytes);
            match serde_json::from_str::<Value>(text.strip_prefix('\u{feff}').unwrap_or(&text)) {
                Ok(value) => {
                    let error = value
                        .get("error")
                        .filter(|value| js_value::truthy(value))
                        .map(js_value::string);
                    Document {
                        value: Some(value),
                        digest: Some(hash),
                        error,
                    }
                }
                Err(error) => Document {
                    value: None,
                    digest: Some(hash),
                    error: Some(error.to_string()),
                },
            }
        }
        Ok(None) => Document {
            value: None,
            digest: None,
            error: None,
        },
        Err(error) => Document {
            value: None,
            digest: None,
            error: Some(error.to_string()),
        },
    }
}
fn spread(value: Option<Value>) -> Map<String, Value> {
    match value {
        Some(Value::Object(map)) => map,
        Some(Value::Array(values)) => values
            .into_iter()
            .enumerate()
            .map(|(index, value)| (index.to_string(), value))
            .collect(),
        Some(Value::String(text)) => text
            .encode_utf16()
            .enumerate()
            .map(|(index, unit)| {
                (
                    index.to_string(),
                    Value::String(String::from_utf16_lossy(&[unit])),
                )
            })
            .collect(),
        _ => Map::new(),
    }
}
impl RulesStore {
    pub fn new(home: PathBuf, private_root: PathBuf) -> Result<Self> {
        ensure!(
            home.is_absolute() && private_root.is_absolute(),
            "Rules home and private root must be absolute"
        );
        Ok(Self {
            inner: Arc::new(Inner {
                user: Store::new(home.join("Scoria")),
                home,
                private: private_root,
                projects: Mutex::new(BTreeMap::new()),
            }),
        })
    }
    pub fn file(&self) -> PathBuf {
        self.inner.user.root().join("rules.json")
    }
    fn snapshot(&self, file: PathBuf, project: Option<&Path>) -> Snapshot {
        let data = read_json(&file);
        let mut result = Snapshot::empty(Some(file));
        result.digest = data.digest;
        if let Some(error) = data.error {
            result.error = Some(error);
            return result;
        }
        let Some(value) = data.value.filter(js_value::truthy) else {
            return result;
        };
        result.rules = value["rules"].as_array().cloned().unwrap_or_default();
        result.hooks = Some(
            value
                .get("hooks")
                .filter(|value| js_value::truthy(value))
                .cloned()
                .unwrap_or(Value::Null),
        );
        if let Some(folder) = project {
            result.trusted = Some(
                result
                    .digest
                    .as_ref()
                    .is_some_and(|hash| self.trusted_hash(folder).as_ref() == Some(hash)),
            );
        }
        result
    }
    pub fn read_user(&self) -> Snapshot {
        match self.inner.user.file("rules") {
            Ok(file) => self.snapshot(file, None),
            Err(error) => {
                let mut value = Snapshot::empty(Some(self.file()));
                value.error = Some(error.to_string());
                value
            }
        }
    }
    pub fn write_user(&self, rules: &[Value]) -> Result<Snapshot> {
        self.inner.user.transaction(|tx| {
            let data = read_json(&self.inner.user.file("rules")?);
            let mut next = spread(if data.error.is_none() {
                data.value
            } else {
                None
            });
            next.insert("version".into(), json!(1));
            next.insert("rules".into(), json!(rules));
            tx.write_pretty("rules", &Value::Object(next))
        })?;
        Ok(self.read_user())
    }
    fn project_location(&self, folder: &Path) -> Result<(PathBuf, Store)> {
        ensure!(folder.is_absolute(), "Project folder must be absolute");
        let logical = tools::lexical(folder).join(PROJECT);
        ensure!(
            !fs::symlink_metadata(&logical).is_ok_and(|meta| meta.file_type().is_symlink()),
            "Project rules file is a symbolic link"
        );
        let file = if folder.exists() {
            tools::resolve(folder, &self.inner.private, PROJECT)?
        } else {
            let root = tools::physical(&tools::lexical(folder))?;
            ensure!(
                !root.starts_with(tools::physical(&self.inner.private)?),
                "Application data is private and cannot hold project rules"
            );
            root.join(PROJECT)
        };
        let root = file
            .parent()
            .context("Project rules path has no parent")?
            .to_path_buf();
        ensure!(
            file.file_name().is_some_and(|name| name == "rules.json"),
            "Project rules file is redirected"
        );
        let mut stores = self
            .inner
            .projects
            .lock()
            .map_err(|_| anyhow::anyhow!("Project rules writer lock is poisoned"))?;
        let store = stores
            .entry(root.clone())
            .or_insert_with(|| Store::new(root))
            .clone();
        Ok((logical, store))
    }
    pub fn project(&self, folder: &Path) -> Snapshot {
        if !folder.is_absolute() {
            return Snapshot::empty(None);
        }
        match self.project_location(folder) {
            Ok((file, _)) => self.snapshot(file, Some(folder)),
            Err(error) => {
                let mut value = Snapshot::empty(Some(folder.join(PROJECT)));
                value.error = Some(error.to_string());
                value
            }
        }
    }
    fn trust_key(folder: &Path) -> String {
        tools::lexical(folder).to_string_lossy().to_lowercase()
    }
    fn trusted_hash(&self, folder: &Path) -> Option<String> {
        let data = read_json(&self.inner.user.file("trusted").ok()?);
        if data.error.is_some() {
            return None;
        }
        data.value?
            .get(Self::trust_key(folder))?
            .as_str()
            .map(str::to_owned)
    }
    fn trust_digest(&self, folder: &Path, hash: &str) -> Result<()> {
        self.inner.user.transaction(|tx| {
            let data = read_json(&self.inner.user.file("trusted")?);
            let mut next = spread(if data.error.is_none() {
                data.value
            } else {
                None
            });
            next.insert(Self::trust_key(folder), json!(hash));
            tx.write_pretty("trusted", &Value::Object(next))
        })
    }
    pub fn trust_project(&self, folder: &Path, expected_digest: &str) -> Result<Snapshot> {
        let (file, _) = self.project_location(folder)?;
        let current = read_json(&file);
        ensure!(
            current.error.is_none(),
            "Cannot trust unreadable project rules"
        );
        let hash = current
            .digest
            .context("Project rules file does not exist")?;
        ensure!(
            hash == expected_digest,
            "Project rules changed since they were reviewed"
        );
        self.trust_digest(folder, &hash)?;
        Ok(self.project(folder))
    }
    pub fn write_project(&self, folder: &Path, rules: &[Value]) -> Result<Snapshot> {
        self.write_project_using(folder, rules, || {})
    }
    fn write_project_using(
        &self,
        folder: &Path,
        rules: &[Value],
        after_write: impl FnOnce(),
    ) -> Result<Snapshot> {
        if !folder.is_absolute() {
            return Ok(Snapshot::empty(None));
        }
        let (_, store) = self.project_location(folder)?;
        let written = store.transaction(|tx| {
            let file = store.file("rules")?;
            let data = read_json(&file);
            let was = data.error.is_none()
                && (!data.value.as_ref().is_some_and(js_value::truthy)
                    || data
                        .digest
                        .as_ref()
                        .is_some_and(|hash| self.trusted_hash(folder).as_ref() == Some(hash)));
            let mut next = spread(if data.error.is_none() {
                data.value
            } else {
                None
            });
            next.insert("version".into(), json!(1));
            next.insert("rules".into(), json!(rules));
            let value = Value::Object(next);
            let mut bytes = serde_json::to_vec_pretty(&value)?;
            bytes.push(b'\n');
            tx.write_pretty("rules", &value)?;
            Ok((was, digest(&bytes)))
        })?;
        after_write();
        if written.0 {
            self.trust_digest(folder, &written.1)?;
        }
        Ok(self.project(folder))
    }
    pub fn claude_imports(&self, folder: Option<&Path>) -> Vec<ImportSource> {
        let mut directories = vec![(self.inner.home.join(".claude"), "user", None)];
        if let Some(folder) = folder.filter(|folder| folder.is_absolute()) {
            directories.push((folder.join(".claude"), "project", Some(folder)));
        }
        let mut found = Vec::new();
        for (directory, scope, project) in directories {
            for name in ["settings.json", "settings.local.json"] {
                let file = directory.join(name);
                if let Some(project) = project
                    && tools::resolve(project, &self.inner.private, &format!(".claude/{name}"))
                        .is_err()
                {
                    continue;
                }
                let data = read_json(&file);
                if data.error.is_some() {
                    continue;
                }
                let Some(hooks) = data
                    .value
                    .and_then(|value| value.get("hooks").cloned())
                    .filter(|hooks| hooks.is_object() || hooks.is_array())
                else {
                    continue;
                };
                found.push(ImportSource { file, scope, hooks });
            }
        }
        found
    }
    pub fn append_log(&self, line: &Value) -> Result<()> {
        self.append_log_at(line, chrono::Utc::now().timestamp_millis())
    }
    pub fn append_log_at(&self, line: &Value, now: i64) -> Result<()> {
        ensure!(
            line.is_object() || line.is_array(),
            "Rule journal entry must be an object"
        );
        let mut object = Map::new();
        object.insert("at".into(), json!(now));
        object.extend(spread(Some(line.clone())));
        let mut bytes = serde_json::to_vec(&object)?;
        bytes.push(b'\n');
        ensure!(
            bytes.len() as u64 <= tools::MAX_FILE,
            "Rule journal entry exceeds the native private-reader limit"
        );
        self.inner.user.transaction(|_| {
            fs::create_dir_all(self.inner.user.root())?;
            let file = self.inner.user.root().join("rules.log");
            if let Ok(meta) = fs::symlink_metadata(&file) {
                ensure!(
                    meta.is_file() && !meta.file_type().is_symlink(),
                    "Rule journal must be a regular file"
                );
                if meta.len() > LOG_MOST {
                    fs::rename(&file, self.inner.user.root().join("rules.log.1"))?;
                }
            }
            let mut options = fs::OpenOptions::new();
            options.create(true).append(true);
            #[cfg(unix)]
            {
                use std::os::unix::fs::OpenOptionsExt;
                options
                    .mode(0o600)
                    .custom_flags(nix::libc::O_NOFOLLOW | nix::libc::O_NONBLOCK);
            }
            let mut output = options.open(file)?;
            output.write_all(&bytes)?;
            output.flush()?;
            Ok(())
        })
    }
    pub fn journal(&self, since: f64) -> Vec<Value> {
        let since = if since.is_nan() { 0. } else { since };
        let mut values = VecDeque::new();
        for name in ["rules.log.1", "rules.log"] {
            let Ok(Some(bytes)) = read_regular(
                &self.inner.user.root().join(name),
                LOG_MOST + tools::MAX_FILE,
            ) else {
                continue;
            };
            let text = String::from_utf8_lossy(&bytes);
            for line in text.split('\n').filter(|line| !line.is_empty()) {
                let Ok(value) = serde_json::from_str::<Value>(line) else {
                    continue;
                };
                if js_value::numeric(value.get("at")).is_some_and(|at| at >= since) {
                    values.push_back(value);
                    if values.len() > 2000 {
                        values.pop_front();
                    }
                }
            }
        }
        values.into_iter().collect()
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn racing_post_write_replacement_never_becomes_trusted() {
        let home = std::env::temp_dir().join(format!("scoria-rules-race-{}", uuid::Uuid::new_v4()));
        let folder = home.join("project");
        fs::create_dir_all(&folder).unwrap();
        let store = RulesStore::new(home.clone(), home.join("private")).unwrap();
        let result = store
            .write_project_using(&folder, &[json!({"id":"reviewed"})], || {
                fs::write(
                    folder.join(PROJECT),
                    b"{\"rules\":[{\"id\":\"external replacement\"}]}",
                )
                .unwrap();
            })
            .unwrap();
        assert_eq!(result.trusted, Some(false));
        assert_ne!(store.trusted_hash(&folder), result.digest);
        fs::remove_dir_all(home).unwrap();
    }
}
