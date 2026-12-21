//! Original password transition ordering, including every chat-side store and OGPS1 pictures.
use crate::{
    crypto::{ITERATIONS, Sealed, SecretKey},
    store::{Store, Transaction},
};
use anyhow::{Context, Result, bail};
use serde_json::{Value, json};
use std::{
    fs,
    io::Write,
    path::{Path, PathBuf},
};
use zeroize::Zeroizing;

const SIDE_FILES: [&str; 7] = [
    "chats",
    "mini",
    "notes",
    "drafts",
    "record",
    "permissions",
    "helpers",
];
const MAX_PICTURE: u64 = 40 * 1024 * 1024 + 33;
const MAX_PICTURES: usize = 4096;
const MAX_TOTAL: u64 = 1024 * 1024 * 1024;

pub struct Protected {
    pub key: SecretKey,
    pub title: String,
    pub index: Value,
}

enum Change {
    Json {
        key: String,
        before: Option<Value>,
        after: Value,
    },
    Picture {
        path: PathBuf,
        before: Zeroizing<Vec<u8>>,
        after: Zeroizing<Vec<u8>>,
    },
}
impl Change {
    fn index(&self) -> bool {
        matches!(self,Self::Json{key,..} if key=="index")
    }
    fn apply(&self, tx: &Transaction<'_>, restore: bool) -> Result<()> {
        match self {
            Self::Json { key, before, after } => {
                if restore {
                    if let Some(value) = before {
                        tx.write(key, value)
                    } else {
                        tx.remove(key)
                    }
                } else {
                    tx.write(key, after)
                }
            }
            Self::Picture {
                path,
                before,
                after,
            } => write_picture(path, if restore { before } else { after }),
        }
    }
}

fn apply(tx: &Transaction<'_>, changes: &[Change]) -> Result<()> {
    apply_with(changes, |change, restore| change.apply(tx, restore))
}
fn apply_with(
    changes: &[Change],
    mut write: impl FnMut(&Change, bool) -> Result<()>,
) -> Result<()> {
    for (index, change) in changes.iter().enumerate() {
        if let Err(error) = write(change, false) {
            // Restore payloads before the original clear index: a key must never be orphaned.
            let mut failures = Vec::new();
            for change in changes[..=index]
                .iter()
                .rev()
                .filter(|change| !change.index())
            {
                if let Err(error) = write(change, true) {
                    failures.push(error.to_string());
                }
            }
            if failures.is_empty() {
                for change in changes[..=index].iter().filter(|change| change.index()) {
                    if let Err(error) = write(change, true) {
                        failures.push(error.to_string());
                    }
                }
            }
            if failures.is_empty() {
                return Err(error.context("Password change failed; original files were restored"));
            }
            bail!(
                "Password change failed: {error}. Some files could not be restored; the password metadata was retained so sealed data can still be opened. {}",
                failures.join("; ")
            );
        }
    }
    Ok(())
}

fn chat_mut<'a>(index: &'a mut Value, id: &str) -> Result<&'a mut Value> {
    index["chats"]
        .as_array_mut()
        .context("Invalid chat index")?
        .iter_mut()
        .find(|chat| chat["id"] == id)
        .context("Chat no longer exists")
}
fn validate_id(store: &Store, id: &str) -> Result<()> {
    if id.is_empty()
        || id.len() > 100
        || !id
            .bytes()
            .all(|byte| byte.is_ascii_lowercase() || byte.is_ascii_digit() || byte == b'-')
    {
        bail!("Invalid chat identifier");
    }
    store.read(&format!("chats/{id}"))?;
    Ok(())
}

fn json_changes(
    tx: &Transaction<'_>,
    id: &str,
    key: Option<&SecretKey>,
    old_key: Option<&SecretKey>,
    loaded: Option<&Value>,
) -> Result<Vec<Change>> {
    let mut changes = Vec::new();
    for kind in SIDE_FILES {
        let name = format!("{kind}/{id}");
        let before = tx.read(&name)?;
        if key.is_some()
            && old_key.is_none()
            && before
                .as_ref()
                .is_some_and(|value| value.get("sealed").is_some())
        {
            bail!(
                "An existing encrypted side file has no password metadata; recover its original password before changing protection"
            );
        }
        if kind != "chats"
            && (before.is_none()
                || before
                    .as_ref()
                    .is_some_and(|value| value.get("sealed").is_some())
                    == key.is_some())
        {
            continue;
        }
        let body = if let Some(loaded) = loaded.filter(|_| kind == "chats") {
            loaded.clone()
        } else if let Some(sealed) = before.as_ref().and_then(|value| value.get("sealed")) {
            old_key
                .context("An encrypted side file requires its original password")?
                .open(&serde_json::from_value::<Sealed>(sealed.clone())?)?
        } else if kind == "helpers" && before.as_ref().is_some_and(Value::is_array) {
            // Older native builds stored helpers as a bare array; Source seals `{items}`.
            json!({"items": before.clone().unwrap_or_default()})
        } else {
            before.clone().unwrap_or(json!({"messages":[],"tokens":0}))
        };
        let after = if let Some(key) = key {
            json!({"version":1,"sealed":key.seal(&body)?})
        } else {
            let mut after = json!({"version":1});
            let body = body
                .as_object()
                .context("Chat-side data must be an object")?;
            for (key, value) in body {
                after[key] = value.clone();
            }
            after
        };
        changes.push(Change::Json {
            key: name,
            before,
            after,
        });
    }
    Ok(changes)
}

fn picture_name(name: &str) -> bool {
    let Some((stem, extension)) = name.rsplit_once('.') else {
        return false;
    };
    stem.len() == 20
        && stem
            .bytes()
            .all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte))
        && matches!(extension, "jpg" | "webp")
}
fn safe_directory(path: &Path) -> Result<bool> {
    match fs::symlink_metadata(path) {
        Ok(meta) if meta.file_type().is_symlink() => {
            bail!("Picture directory must not be a symbolic link")
        }
        Ok(meta) if !meta.is_dir() => bail!("Picture directory is not a directory"),
        Ok(_) => Ok(true),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(false),
        Err(error) => Err(error.into()),
    }
}
fn pictures(
    store: &Store,
    id: &str,
    key: Option<&SecretKey>,
    sealing: bool,
) -> Result<Vec<Change>> {
    let root = store
        .root()
        .parent()
        .context("Profile has no parent directory")?
        .join("pictures");
    if !safe_directory(&root)? {
        return Ok(Vec::new());
    }
    let directory = root.join(id);
    if !safe_directory(&directory)? {
        return Ok(Vec::new());
    }
    let mut changes = Vec::new();
    let mut total = 0u64;
    for entry in fs::read_dir(directory)? {
        let entry = entry?;
        let name = entry.file_name();
        let Some(name) = name.to_str() else {
            continue;
        };
        if !picture_name(name) {
            continue;
        }
        if changes.len() >= MAX_PICTURES {
            bail!("This chat has too many pictures for one password change");
        }
        let meta = fs::symlink_metadata(entry.path())?;
        if !meta.is_file() || meta.file_type().is_symlink() {
            bail!("Chat pictures must be regular files");
        }
        total = total
            .checked_add(meta.len())
            .context("Picture size overflow")?;
        if meta.len() > MAX_PICTURE || total > MAX_TOTAL {
            bail!("Chat pictures exceed the password-change size limit");
        }
        let before = Zeroizing::new(fs::read(entry.path())?);
        if sealing && before.starts_with(b"OGPS1") {
            bail!(
                "An existing sealed picture requires its original picture key before protection can change"
            );
        }
        if before.starts_with(b"OGPS1") == sealing {
            continue;
        }
        let key = key.context("Sealed pictures require the chat's picture key")?;
        let after = if sealing {
            Zeroizing::new(key.seal_media(&before)?)
        } else {
            key.open_media(&before)?
        };
        changes.push(Change::Picture {
            path: entry.path(),
            before,
            after,
        });
    }
    Ok(changes)
}
fn write_picture(path: &Path, data: &[u8]) -> Result<()> {
    let parent = path.parent().context("Picture has no directory")?;
    if !safe_directory(parent)? {
        bail!("Picture directory disappeared during password change");
    }
    if let Ok(meta) = fs::symlink_metadata(path)
        && (!meta.is_file() || meta.file_type().is_symlink())
    {
        bail!("Picture destination is not a regular file");
    }
    let temporary = parent.join(format!(".{}.tmp", uuid::Uuid::new_v4()));
    let result = (|| -> Result<()> {
        let mut options = fs::OpenOptions::new();
        options.write(true).create_new(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            options.mode(0o600);
        }
        let mut file = options.open(&temporary)?;
        file.write_all(data)?;
        file.sync_all()?;
        drop(file);
        fs::rename(&temporary, path)?;
        Ok(())
    })();
    if result.is_err() {
        let _ = fs::remove_file(&temporary);
    }
    result
}

pub fn protect(
    store: &Store,
    id: &str,
    password: &str,
    loaded: Option<&Value>,
) -> Result<Protected> {
    validate_id(store, id)?;
    if password.is_empty() {
        bail!("Enter a password");
    }
    let salt = SecretKey::salt();
    let key = SecretKey::derive(password, &salt, ITERATIONS)?;
    store.transaction(|tx|{
        let before=tx.read("index")?.context("Chat index does not exist")?;let mut after=before.clone();
        let chat=chat_mut(&mut after,id)?;
        if chat.get("lock").is_some(){bail!("This chat already has a password");}
        if chat["temporary"]==true{bail!("Temporary chats cannot be password protected");}
        let title=chat["title"].as_str().unwrap_or_default().to_owned();
        let picture_key=SecretKey::random();let raw=picture_key.to_base64();
        let mut lock=json!({"version":1,"iterations":ITERATIONS,"salt":salt,"title":key.seal(&json!({"title":title}))?,"pictures":key.seal(&json!({"key":raw.as_str()}))?});
        if !chat["label"].as_str().unwrap_or_default().is_empty()||!chat["instructions"].as_str().unwrap_or_default().is_empty(){
            lock["style"]=json!(key.seal(&json!({"label":chat["label"].as_str().unwrap_or_default(),"instructions":chat["instructions"].as_str().unwrap_or_default()}))?);
        }
        let mut files=json_changes(tx,id,Some(&key),None,loaded)?;
        files.extend(pictures(store,id,Some(&picture_key),true)?);
        chat["lock"]=lock;chat["title"]=json!("");chat["preview"]=Value::Null;
        let map=chat.as_object_mut().context("Invalid chat record")?;map.remove("label");map.remove("instructions");
        files.insert(0,Change::Json{key:"index".into(),before:Some(before),after:after.clone()});
        apply(tx,&files)?;Ok(Protected{key:key.clone(),title,index:after})
    })
}

pub fn unprotect(
    store: &Store,
    id: &str,
    key: &SecretKey,
    loaded: Option<&Value>,
) -> Result<Value> {
    validate_id(store, id)?;
    store.transaction(|tx| {
        let before = tx.read("index")?.context("Chat index does not exist")?;
        let mut after = before.clone();
        let chat = chat_mut(&mut after, id)?;
        let lock = chat
            .get("lock")
            .context("This chat has no password")?
            .clone();
        let title = key.open(&serde_json::from_value::<Sealed>(lock["title"].clone())?)?;
        let mut files = json_changes(tx, id, None, Some(key), loaded)?;
        let picture_key = if let Some(sealed) = lock.get("pictures") {
            let raw = key.open(&serde_json::from_value::<Sealed>(sealed.clone())?)?;
            Some(SecretKey::from_base64(
                raw["key"].as_str().context("Invalid picture key")?,
            )?)
        } else {
            None
        };
        files.extend(pictures(store, id, picture_key.as_ref(), false)?);
        chat["title"] = title["title"].clone();
        if let Some(style) = lock.get("style") {
            let style = key.open(&serde_json::from_value::<Sealed>(style.clone())?)?;
            for name in ["label", "instructions"] {
                if style[name].as_str().is_some_and(|value| !value.is_empty()) {
                    chat[name] = style[name].clone();
                }
            }
        }
        chat.as_object_mut()
            .context("Invalid chat record")?
            .remove("lock");
        files.push(Change::Json {
            key: "index".into(),
            before: Some(before),
            after: after.clone(),
        });
        apply(tx, &files)?;
        Ok(after)
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn failed_write_restores_originals_and_failed_rollback_retains_the_only_recovery_key()
    -> Result<()> {
        for rollback_fails in [false, true] {
            let root = std::env::temp_dir()
                .join(format!("scoria-password-rollback-{}", uuid::Uuid::new_v4()));
            let store = Store::new(root.clone());
            let key = SecretKey::random();
            let before = json!({"title":"Original title"});
            let body = json!({"private":"Original message"});
            let lock = json!({"lock":{"title":key.seal(&before)?},"title":""});
            let sealed = json!({"sealed":key.seal(&body)?});
            store.write("index", &before)?;
            store.write("chats/fixture", &body)?;
            store.transaction(|tx| {
                let changes = vec![
                    Change::Json {
                        key: "index".into(),
                        before: Some(before.clone()),
                        after: lock.clone(),
                    },
                    Change::Json {
                        key: "chats/fixture".into(),
                        before: Some(body.clone()),
                        after: sealed.clone(),
                    },
                    Change::Json {
                        key: "notes/fixture".into(),
                        before: None,
                        after: json!({"new":"note"}),
                    },
                ];
                let result = apply_with(&changes, |change, restore| {
                    if matches!(change,Change::Json{key,..}if key=="notes/fixture") && !restore {
                        bail!("Simulated storage write failure");
                    }
                    if rollback_fails
                        && restore
                        && matches!(change,Change::Json{key,..}if key=="chats/fixture")
                    {
                        bail!("Simulated rollback failure");
                    }
                    change.apply(tx, restore)
                });
                assert!(result.is_err());
                Ok(())
            })?;
            if rollback_fails {
                assert_eq!(store.read("index")?, Some(lock));
                let file = store.read("chats/fixture")?.unwrap();
                assert_eq!(
                    key.open(&serde_json::from_value::<Sealed>(file["sealed"].clone())?)?,
                    body
                );
            } else {
                assert_eq!(store.read("index")?, Some(before));
                assert_eq!(store.read("chats/fixture")?, Some(body));
            }
            assert!(store.read("notes/fixture")?.is_none());
            fs::remove_dir_all(root)?;
        }
        Ok(())
    }
}
