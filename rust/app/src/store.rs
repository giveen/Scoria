//! Electron-compatible JSON store; writes replace whole files atomically.
use anyhow::{Context, Result, bail};
use serde_json::Value;
use std::{
    fs,
    io::Write,
    path::{Path, PathBuf},
    sync::{
        Arc, Mutex,
        atomic::{AtomicU64, Ordering},
    },
};

#[derive(Clone, Debug)]
pub struct Store {
    root: PathBuf,
    writes: Arc<Mutex<()>>,
    revision: Arc<AtomicU64>,
}

pub(crate) struct Transaction<'a> {
    store: &'a Store,
}
impl Transaction<'_> {
    pub(crate) fn root(&self) -> &Path {
        self.store.root()
    }
    pub(crate) fn read(&self, key: &str) -> Result<Option<Value>> {
        self.store.read(key)
    }
    pub(crate) fn write(&self, key: &str, value: &Value) -> Result<()> {
        self.store.write_locked(key, value)
    }
    pub(crate) fn write_pretty(&self, key: &str, value: &Value) -> Result<()> {
        self.store.write_formatted(key, value, true)
    }
    pub(crate) fn remove(&self, key: &str) -> Result<()> {
        self.store.remove_locked(key)
    }
}

impl Store {
    /// `root` is the original profile's `store` directory, not the profile itself.
    pub fn new(root: PathBuf) -> Self {
        Self {
            root,
            writes: Arc::new(Mutex::new(())),
            revision: Arc::new(AtomicU64::new(0)),
        }
    }

    pub fn root(&self) -> &Path {
        &self.root
    }
    pub fn revision(&self) -> u64 {
        self.revision.load(Ordering::Acquire)
    }
    /// Hold the shared writer lock across an ordered, recoverable multi-file operation.
    pub(crate) fn transaction<T>(
        &self,
        work: impl FnOnce(&Transaction<'_>) -> Result<T>,
    ) -> Result<T> {
        let _guard = self
            .writes
            .lock()
            .map_err(|_| anyhow::anyhow!("Store write lock is poisoned"))?;
        work(&Transaction { store: self })
    }

    pub(crate) fn file(&self, key: &str) -> Result<PathBuf> {
        let parts: Vec<_> = key.split('/').collect();
        if parts.is_empty()
            || parts.len() > 2
            || parts.iter().any(|part| {
                part.is_empty()
                    || !part
                        .bytes()
                        .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == b'-')
            })
        {
            bail!("Bad store key: {key}");
        }
        let file = self.root.join(format!("{key}.json"));
        // Existing links must never redirect a store key outside the store.
        let mut at = self.root.clone();
        for component in file.strip_prefix(&self.root)?.components() {
            at.push(component);
            match fs::symlink_metadata(&at) {
                Ok(meta) if meta.file_type().is_symlink() => {
                    bail!("Store path is a symbolic link: {key}")
                }
                Ok(_) => {}
                Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
                Err(error) => return Err(error.into()),
            }
        }
        Ok(file)
    }

    pub fn read(&self, key: &str) -> Result<Option<Value>> {
        let file = self.file(key)?;
        match fs::read(&file) {
            Ok(bytes) => {
                Ok(Some(serde_json::from_slice(&bytes).with_context(|| {
                    format!("Invalid JSON in store key {key}")
                })?))
            }
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(None),
            Err(error) => Err(error).with_context(|| format!("Read store key {key}")),
        }
    }

    pub fn write(&self, key: &str, value: &Value) -> Result<()> {
        let _guard = self
            .writes
            .lock()
            .map_err(|_| anyhow::anyhow!("Store write lock is poisoned"))?;
        self.write_locked(key, value)
    }
    /// An atomic read/modify/write for panes sharing this Store, with no lost update.
    pub fn update(
        &self,
        key: &str,
        update: impl FnOnce(Option<Value>) -> Result<Value>,
    ) -> Result<Value> {
        let _guard = self
            .writes
            .lock()
            .map_err(|_| anyhow::anyhow!("Store write lock is poisoned"))?;
        let before = self.read(key)?;
        let after = update(before.clone())?;
        if before.as_ref() != Some(&after) {
            self.write_locked(key, &after)?;
        }
        Ok(after)
    }
    fn write_locked(&self, key: &str, value: &Value) -> Result<()> {
        self.write_formatted(key, value, false)
    }
    fn write_formatted(&self, key: &str, value: &Value, pretty: bool) -> Result<()> {
        let file = self.file(key)?;
        let parent = file.parent().context("Store path has no parent")?;
        fs::create_dir_all(parent)?;
        let temporary = parent.join(format!(".{}.tmp", uuid::Uuid::new_v4()));
        let result = (|| -> Result<()> {
            let mut options = fs::OpenOptions::new();
            options.write(true).create_new(true);
            #[cfg(unix)]
            {
                use std::os::unix::fs::OpenOptionsExt;
                options.mode(0o600);
            }
            let mut output = options.open(&temporary)?;
            if pretty {
                serde_json::to_writer_pretty(&mut output, value)?;
                output.write_all(b"\n")?;
            } else {
                serde_json::to_writer(&mut output, value)?;
            }
            output.flush()?;
            output.sync_all()?;
            drop(output);
            fs::rename(&temporary, &file)?;
            self.revision.fetch_add(1, Ordering::AcqRel);
            Ok(())
        })();
        if result.is_err() {
            let _ = fs::remove_file(&temporary);
        }
        result.with_context(|| format!("Write store key {key}"))
    }

    pub fn remove(&self, key: &str) -> Result<()> {
        let _guard = self
            .writes
            .lock()
            .map_err(|_| anyhow::anyhow!("Store write lock is poisoned"))?;
        self.remove_locked(key)
    }
    fn remove_locked(&self, key: &str) -> Result<()> {
        match fs::remove_file(self.file(key)?) {
            Ok(()) => {
                self.revision.fetch_add(1, Ordering::AcqRel);
                Ok(())
            }
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(()),
            Err(error) => Err(error).with_context(|| format!("Remove store key {key}")),
        }
    }
}
