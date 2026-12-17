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
    #[serde(skip)]
    inferred_folders: BTreeMap<String, Value>,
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
            inferred_folders: BTreeMap::new(),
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
        library.restore_source_folders(
            chrono::Utc::now().timestamp_millis(),
            if cfg!(target_os = "windows") {
                "win32"
            } else if cfg!(target_os = "macos") {
                "darwin"
            } else {
                "linux"
            },
        );
        Ok(library)
    }
    /// Library.load/reload register every legacy project path, even without a folder row.
    /// Changes stay local until an authorized save, preserving read-only profile bytes.
    pub fn restore_source_folders(&mut self, now: i64, platform: &str) {
        static SEP: std::sync::LazyLock<regex::Regex> =
            std::sync::LazyLock::new(|| regex::Regex::new(r"[/\\]+").unwrap());
        let migrate = |path: &str| {
            let mut parts: Vec<_> = SEP.split(path).collect();
            if let Some(index) = parts
                .windows(2)
                .position(|pair| pair == ["OpenGhost", "Chats"])
            {
                parts.splice(index..index + 2, ["Scoria", "Chats"]);
                parts.join(if platform == "win32" { "\\" } else { "/" })
            } else {
                path.to_owned()
            }
        };
        for chat in &mut self.chats {
            chat.folder = migrate(&chat.folder);
        }
        // Source's moved(holder) rewrites holder.folder, including this optional legacy field.
        for folder in &mut self.folders {
            if let Some(path) = folder["folder"].as_str() {
                folder["folder"] = json!(migrate(path));
            }
        }
        for chat in &self.chats {
            if chat.space.is_some() {
                continue;
            }
            let same = |path: &str| {
                if platform == "linux" {
                    path == chat.folder
                } else {
                    path.to_lowercase() == chat.folder.to_lowercase()
                }
            };
            if !self
                .folders
                .iter()
                .any(|folder| folder["path"].as_str().is_some_and(same))
            {
                let name = chat
                    .folder
                    .rsplit(['/', '\\'])
                    .find(|part| !part.is_empty())
                    .unwrap_or(&chat.folder);
                let folder = json!({"path":chat.folder,"name":name,"collapsed":false,"added":now});
                self.inferred_folders
                    .insert(chat.folder.clone(), folder.clone());
                self.folders.push(folder);
            }
        }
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
        let inferred = &self.inferred_folders;
        let merged = store.update("index", |latest| {
            let current = latest
                .map(serde_json::from_value::<Self>)
                .transpose()?
                .unwrap_or_default();
            let mut current = serde_json::to_value(current)?;
            for key in ["chats", "folders"] {
                let mut before = baseline[key].clone();
                if key == "folders"
                    && let Some(rows) = before.as_array_mut()
                {
                    for (path, snapshot) in inferred {
                        if !rows.iter().any(|row| row["path"].as_str() == Some(path))
                            && current[key].as_array().is_some_and(|rows| {
                                rows.iter().any(|row| row["path"].as_str() == Some(path))
                            })
                        {
                            rows.push(snapshot.clone());
                        }
                    }
                }
                current[key] = merge_records(
                    &before,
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
                chats_home().to_string_lossy().into_owned(),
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

pub fn chats_home() -> std::path::PathBuf {
    std::env::var_os("SCORIA_CHATS_HOME")
        .map(std::path::PathBuf::from)
        .unwrap_or_else(|| dirs::home_dir().unwrap_or_default().join("Scoria/Chats"))
}

/// Source Tools.release removes only an empty app-owned workspace; agent-created files remain the user's.
pub fn release_chat_folder(chat: &Chat, home: &std::path::Path) -> bool {
    let Some(space) = &chat.space else {
        return false;
    };
    let mut components = std::path::Path::new(space).components();
    if !matches!(components.next(), Some(std::path::Component::Normal(_)))
        || components.next().is_some()
    {
        return false;
    }
    let Ok(root) = home.canonicalize() else {
        return false;
    };
    if std::path::Path::new(&chat.folder)
        .canonicalize()
        .ok()
        .as_ref()
        != Some(&root)
    {
        return false;
    }
    let folder = root.join(space);
    if std::fs::symlink_metadata(&folder).is_ok_and(|metadata| metadata.file_type().is_symlink()) {
        return false;
    }
    std::fs::remove_dir(folder).is_ok()
}

/// Permanently delete the source chat stores while preserving other panes' index updates.
/// The caller must first stop and release every editable owner of this chat. `finish`
/// runs inside the store writer lock and must not reenter Store mutation methods.
/// A failure restores the index and all seven chat stores.
pub fn delete_permanently(
    store: &Store,
    id: &str,
    finish: impl FnOnce() -> Result<()>,
) -> Result<Option<DeletedChat>> {
    store.transaction(|tx| delete_within(tx, id, finish))
}
pub(crate) fn delete_within(
    tx: &crate::store::Transaction<'_>,
    id: &str,
    finish: impl FnOnce() -> Result<()>,
) -> Result<Option<DeletedChat>> {
    delete_within_using(tx, id, finish, |pictures| pictures.remove())
}
fn delete_within_using(
    tx: &crate::store::Transaction<'_>,
    id: &str,
    finish: impl FnOnce() -> Result<()>,
    cleanup: impl FnOnce(PictureQuarantine) -> Result<()>,
) -> Result<Option<DeletedChat>> {
    let Some(before) = tx.read("index")? else {
        return Ok(None);
    };
    let mut next = before.clone();
    let chats = next["chats"]
        .as_array_mut()
        .ok_or_else(|| anyhow::anyhow!("Chat index has no chat list"))?;
    let Some(at) = chats
        .iter()
        .position(|chat| chat["id"].as_str() == Some(id))
    else {
        return Ok(None);
    };
    let chat = serde_json::from_value::<Chat>(chats.remove(at))?;
    let mut backups = vec![("index".to_owned(), Some(before))];
    for kind in [
        "chats",
        "mini",
        "notes",
        "record",
        "drafts",
        "permissions",
        "helpers",
    ] {
        let key = format!("{kind}/{id}");
        backups.push((key.clone(), tx.read(&key)?));
    }
    let pictures = PictureQuarantine::stage(tx.root().parent(), id)?;
    let result = (|| {
        for (key, _) in backups.iter().skip(1) {
            tx.remove(key)?;
        }
        tx.write("index", &next)?;
        finish()
    })();
    if let Err(error) = result {
        let mut failures = Vec::new();
        for (key, value) in backups.iter().rev() {
            let restore = match value {
                Some(value) => tx.write(key, value),
                None => tx.remove(key),
            };
            if let Err(error) = restore {
                failures.push(format!("{key}: {error}"));
            }
        }
        if let Some(pictures) = &pictures
            && let Err(error) = pictures.restore()
        {
            failures.push(format!("pictures: {error}"));
        }
        if !failures.is_empty() {
            bail!(
                "Deletion failed: {error}; restoration failed: {}",
                failures.join("; ")
            );
        }
        return Err(error);
    }
    let cleanup_error =
        pictures.and_then(|pictures| cleanup(pictures).err().map(|error| error.to_string()));
    Ok(Some(DeletedChat {
        chat,
        cleanup_error,
    }))
}

/// A post-commit cleanup failure must never cause an old UI owner to recreate a deleted chat.
#[derive(Debug)]
pub struct DeletedChat {
    pub chat: Chat,
    pub cleanup_error: Option<String>,
}

pub(crate) fn project_chat_ids(
    index: &Value,
    path: &str,
    case_insensitive: bool,
) -> Result<Vec<String>> {
    let same = |value: &str| {
        if case_insensitive {
            value.to_lowercase() == path.to_lowercase()
        } else {
            value == path
        }
    };
    let chats = index["chats"]
        .as_array()
        .ok_or_else(|| anyhow::anyhow!("Chat index has no chat list"))?;
    chats
        .iter()
        .filter(|chat| {
            !chat.get("space").is_some_and(Value::is_string)
                && chat["folder"].as_str().is_some_and(same)
        })
        .map(|chat| {
            chat["id"]
                .as_str()
                .filter(|id| !id.is_empty())
                .map(str::to_owned)
                .ok_or_else(|| anyhow::anyhow!("Project chat has no id"))
        })
        .collect()
}
/// Delete the project's app records only; the selected project directory is never opened.
pub fn delete_project_permanently(
    store: &Store,
    path: &str,
    case_insensitive: bool,
    finish: impl FnOnce() -> Result<()>,
) -> Result<Vec<DeletedChat>> {
    store.transaction(|tx| delete_project_within(tx, path, case_insensitive, finish))
}
pub(crate) fn delete_project_within(
    tx: &crate::store::Transaction<'_>,
    path: &str,
    case_insensitive: bool,
    finish: impl FnOnce() -> Result<()>,
) -> Result<Vec<DeletedChat>> {
    anyhow::ensure!(!path.is_empty(), "A project path is required");
    let before = tx
        .read("index")?
        .ok_or_else(|| anyhow::anyhow!("Chat index no longer exists"))?;
    let mut next = before.clone();
    let same = |value: &str| {
        if case_insensitive {
            value.to_lowercase() == path.to_lowercase()
        } else {
            value == path
        }
    };
    let folders = next["folders"]
        .as_array_mut()
        .ok_or_else(|| anyhow::anyhow!("Chat index has no folder list"))?;
    anyhow::ensure!(
        folders
            .iter()
            .any(|folder| folder["path"].as_str().is_some_and(same)),
        "The project folder no longer exists"
    );
    folders.retain(|folder| !folder["path"].as_str().is_some_and(same));
    let ids = project_chat_ids(&before, path, case_insensitive)?;
    let unique: std::collections::BTreeSet<_> = ids.iter().collect();
    anyhow::ensure!(
        unique.len() == ids.len(),
        "Project contains duplicate chat ids"
    );
    let selected: Vec<Chat> = before["chats"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|chat| {
            chat["id"]
                .as_str()
                .is_some_and(|id| ids.iter().any(|selected| selected == id))
        })
        .cloned()
        .map(serde_json::from_value)
        .collect::<std::result::Result<_, _>>()?;
    next["chats"].as_array_mut().unwrap().retain(|chat| {
        !chat["id"]
            .as_str()
            .is_some_and(|id| ids.iter().any(|selected| selected == id))
    });
    let mut backups = vec![("index".to_owned(), Some(before))];
    for id in &ids {
        for kind in [
            "chats",
            "mini",
            "notes",
            "record",
            "drafts",
            "permissions",
            "helpers",
        ] {
            let key = format!("{kind}/{id}");
            backups.push((key.clone(), tx.read(&key)?));
        }
    }
    let mut pictures = Vec::new();
    let restore = |pictures: &[(String, PictureQuarantine)]| -> Vec<String> {
        pictures
            .iter()
            .rev()
            .filter_map(|(_, picture)| picture.restore().err().map(|error| error.to_string()))
            .collect()
    };
    for id in &ids {
        match PictureQuarantine::stage(tx.root().parent(), id) {
            Ok(Some(picture)) => pictures.push((id.clone(), picture)),
            Ok(None) => {}
            Err(error) => {
                let failures = restore(&pictures);
                if !failures.is_empty() {
                    bail!(
                        "Could not stage project deletion: {error}; picture restoration failed: {}",
                        failures.join("; ")
                    );
                }
                return Err(error);
            }
        }
    }
    let result = (|| {
        for (key, _) in backups.iter().skip(1) {
            tx.remove(key)?;
        }
        tx.write("index", &next)?;
        finish()
    })();
    if let Err(error) = result {
        let mut failures = Vec::new();
        for (key, value) in backups.iter().rev() {
            let result = match value {
                Some(value) => tx.write(key, value),
                None => tx.remove(key),
            };
            if let Err(error) = result {
                failures.push(format!("{key}: {error}"));
            }
        }
        failures.extend(restore(&pictures));
        if !failures.is_empty() {
            bail!(
                "Project deletion failed: {error}; restoration failed: {}",
                failures.join("; ")
            );
        }
        return Err(error);
    }
    let cleanup: std::collections::BTreeMap<_, _> = pictures
        .into_iter()
        .filter_map(|(id, picture)| picture.remove().err().map(|error| (id, error.to_string())))
        .collect();
    Ok(selected
        .into_iter()
        .map(|chat| DeletedChat {
            cleanup_error: cleanup.get(&chat.id).cloned(),
            chat,
        })
        .collect())
}
struct PictureQuarantine {
    original: std::path::PathBuf,
    quarantine: std::path::PathBuf,
}
impl PictureQuarantine {
    fn stage(profile: Option<&std::path::Path>, id: &str) -> Result<Option<Self>> {
        // desktop/main.js invokes picture cleanup only for this source chat-id shape.
        if id.is_empty()
            || !id
                .bytes()
                .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
        {
            return Ok(None);
        }
        let root = profile
            .ok_or_else(|| anyhow::anyhow!("Chat profile has no parent"))?
            .join("pictures");
        let safe_directory = |path: &std::path::Path| -> Result<bool> {
            match std::fs::symlink_metadata(path) {
                Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(false),
                Err(error) => Err(error.into()),
                Ok(meta) if meta.is_dir() && !meta.file_type().is_symlink() => Ok(true),
                Ok(_) => bail!(
                    "Chat picture directory must be an owned directory: {}",
                    path.display()
                ),
            }
        };
        if !safe_directory(&root)? {
            return Ok(None);
        }
        let original = root.join(id);
        if !safe_directory(&original)? {
            return Ok(None);
        }
        let quarantine = root.join(format!(".scoria-deleted-{id}-{}", uuid::Uuid::new_v4()));
        std::fs::rename(&original, &quarantine)?;
        Ok(Some(Self {
            original,
            quarantine,
        }))
    }
    fn restore(&self) -> Result<()> {
        anyhow::ensure!(
            std::fs::symlink_metadata(&self.original)
                .is_err_and(|error| error.kind() == std::io::ErrorKind::NotFound),
            "Refusing to replace a picture directory created during deletion"
        );
        std::fs::rename(&self.quarantine, &self.original)?;
        Ok(())
    }
    fn remove(&self) -> Result<()> {
        std::fs::remove_dir_all(&self.quarantine).map_err(|error| {
            anyhow::anyhow!(
                "Chat deleted, but picture cleanup failed at {}: {error}",
                self.quarantine.display()
            )
        })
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
    fn committed_picture_cleanup_failure_retains_quarantine_and_never_restores_deleted_owner()
    -> Result<()> {
        let temp =
            std::env::temp_dir().join(format!("scoria-delete-warning-{}", uuid::Uuid::new_v4()));
        let store = Store::new(temp.join("store"));
        let mut library = Library::default();
        let id = library.create("fixture", false, "/owned");
        library.save(&store)?;
        store.write(&format!("chats/{id}"), &json!({"messages":[]}))?;
        let pictures = temp.join("pictures").join(&id);
        std::fs::create_dir_all(&pictures)?;
        std::fs::write(pictures.join("opaque.webp"), b"OGPS1 private fixture")?;
        let deleted = store
            .transaction(|tx| {
                delete_within_using(
                    tx,
                    &id,
                    || Ok(()),
                    |_| bail!("Fixture refused final picture cleanup"),
                )
            })?
            .unwrap();
        assert!(
            deleted
                .cleanup_error
                .unwrap()
                .contains("refused final picture cleanup")
        );
        assert!(Library::load(&store)?.chats.is_empty());
        assert!(store.read(&format!("chats/{id}"))?.is_none());
        assert!(!pictures.exists());
        let quarantine = std::fs::read_dir(temp.join("pictures"))?
            .next()
            .unwrap()?
            .path();
        assert_eq!(
            std::fs::read(quarantine.join("opaque.webp"))?,
            b"OGPS1 private fixture"
        );
        std::fs::remove_dir_all(temp)?;
        Ok(())
    }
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
