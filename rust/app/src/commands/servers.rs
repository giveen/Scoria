//! Read-only observations of listeners adopted from an app-owned command.
//! Model-produced metadata is only a hint: kernel process identity and the
//! still-anchored private session must establish ownership before adoption.
use anyhow::{Result, ensure};
use serde_json::Value;
#[cfg(target_os = "linux")]
use std::collections::BTreeMap;
use std::{
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering},
    },
    time::Instant,
};

pub fn server_command(
    name: &str,
    args: &Value,
    cancel: &AtomicBool,
    deadline: Instant,
) -> Result<bool> {
    ensure!(
        !cancel.load(Ordering::Acquire) && Instant::now() < deadline,
        "Server command classification cancelled or timed out"
    );
    if name == "git" {
        return Ok(false);
    }
    let text = args
        .get("command")
        .filter(|v| crate::js_value::truthy(v))
        .map(crate::js_value::string)
        .unwrap_or_default();
    ensure!(
        text.len() <= 4 * 1024 * 1024 && text.encode_utf16().count() <= 1024 * 1024,
        "Command exceeds the owned-listener classification budget"
    );
    static REGEX: std::sync::LazyLock<regress::Regex> = std::sync::LazyLock::new(|| {
        let source: Value =
            serde_json::from_str(include_str!("../../../assets/command-servers.json"))
                .expect("Source server classifier");
        // This fixed Source expression contains ASCII literals only. Fold its
        // ASCII literals/input ourselves: regress currently also folds U+017F
        // to ASCII s in a non-Unicode /i search, unlike JavaScript.
        let pattern = source["pattern"].as_str().unwrap();
        assert!(pattern.is_ascii());
        assert_eq!(source["flags"], "im");
        regress::Regex::from_unicode(
            pattern.to_ascii_lowercase().encode_utf16().map(u32::from),
            regress::Flags {
                multiline: true,
                ..Default::default()
            },
        )
        .expect("Fixed Source server classifier")
    });
    let units = text.to_ascii_lowercase().encode_utf16().collect::<Vec<_>>();
    let found = REGEX.find_from_ucs2_budgeted(&units, 0, 4_000_000);
    ensure!(
        !cancel.load(Ordering::Acquire) && Instant::now() < deadline,
        "Server command classification cancelled or timed out"
    );
    match found {
        regress::BudgetedMatch::Match(_) => Ok(true),
        regress::BudgetedMatch::NoMatch => Ok(false),
        regress::BudgetedMatch::BudgetExhausted => {
            anyhow::bail!("Server command classifier exceeded its match budget")
        }
    }
}
pub(super) fn settle() -> std::time::Duration {
    let source: Value = serde_json::from_str(include_str!("../../../assets/command-servers.json"))
        .expect("Source server classifier");
    std::time::Duration::from_millis(
        source["settle"]
            .as_u64()
            .expect("Source listener settling deadline"),
    )
}

#[derive(Default)]
struct State {
    stopped: AtomicBool,
    #[cfg(target_os = "linux")]
    records: Mutex<BTreeMap<uuid::Uuid, Vec<Arc<Observed>>>>,
}
pub trait KeepAlive: Send + Sync {}
impl<T: Send + Sync> KeepAlive for T {}
#[cfg(target_os = "linux")]
struct Observed {
    process: linux::Process,
    _keep_alive: Option<Arc<dyn KeepAlive>>,
}
#[derive(Clone, Default)]
pub struct Registry {
    state: Arc<State>,
}
/// Opaque app-owned conversation principal. Never deserialized from arguments.
#[derive(Clone)]
pub struct Owner {
    admission: Arc<Mutex<bool>>,
    #[cfg(target_os = "linux")]
    id: uuid::Uuid,
    chat: Arc<str>,
    state: Arc<State>,
    #[cfg(target_os = "linux")]
    keep_alive: Option<std::sync::Weak<dyn KeepAlive>>,
}
impl Owner {
    /// Revoke observations without signalling completed background services.
    /// Serializes with command admission and releases any pinned journal.
    pub fn revoke(&self) {
        let mut admitted = self
            .admission
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        *admitted = false;
        #[cfg(target_os = "linux")]
        self.state
            .records
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .remove(&self.id);
    }
    pub(super) fn admit(&self) -> Result<std::sync::MutexGuard<'_, bool>> {
        let admitted = self
            .admission
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        ensure!(
            *admitted && !self.state.stopped.load(Ordering::Acquire),
            "Conversation listener owner is revoked or closed"
        );
        Ok(admitted)
    }
    pub fn active(&self) -> bool {
        self.admit().is_ok()
    }
    pub fn chat(&self) -> &str {
        &self.chat
    }
    pub fn ports(&self, cancel: &AtomicBool, deadline: Instant) -> Result<Vec<u16>> {
        ensure!(
            self.active(),
            "Conversation listener owner is revoked or closed"
        );
        ensure!(
            !self.state.stopped.load(Ordering::Acquire),
            "Listener observation registry is closed"
        );
        ensure!(
            !cancel.load(Ordering::Acquire) && Instant::now() < deadline,
            "Listener observation cancelled or timed out"
        );
        #[cfg(not(target_os = "linux"))]
        anyhow::bail!("Owned listener observation is not implemented on this platform");
        #[cfg(target_os = "linux")]
        {
            let deadline = deadline.min(Instant::now() + std::time::Duration::from_secs(3));
            let records = self
                .state
                .records
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .get(&self.id)
                .cloned()
                .unwrap_or_default();
            let mut ports = std::collections::BTreeSet::new();
            let mut alive = vec![];
            let mut queue = records.clone();
            let mut seen = std::collections::BTreeSet::new();
            while let Some(record) = queue.pop() {
                ensure!(
                    !self.state.stopped.load(Ordering::Acquire)
                        && !cancel.load(Ordering::Acquire)
                        && Instant::now() < deadline,
                    "Listener observation cancelled or timed out"
                );
                if !seen.insert(record.process.identity()) {
                    continue;
                }
                ensure!(
                    seen.len() <= 512,
                    "Conversation listener process budget exceeded"
                );
                if !record.process.live()? {
                    continue;
                }
                ports.extend(record.process.ports(cancel, deadline)?);
                for pid in record.process.children()? {
                    if let Some(child) = record.process.child(pid)? {
                        queue.push(Arc::new(Observed {
                            process: child,
                            _keep_alive: record._keep_alive.clone(),
                        }));
                    }
                }
                alive.push(record);
            }
            let mut stored = self
                .state
                .records
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            // Admission lock precedes records lock everywhere. Do not acquire
            // it here; the final active check below rejects a revoked snapshot.
            let additions = alive
                .iter()
                .filter(|record| {
                    !stored.get(&self.id).is_some_and(|current| {
                        current
                            .iter()
                            .any(|old| old.process.identity() == record.process.identity())
                    })
                })
                .count();
            ensure!(
                stored.values().map(Vec::len).sum::<usize>() + additions <= 512,
                "Application listener process budget exceeded"
            );
            if let Some(current) = stored.get_mut(&self.id) {
                current.retain(|p| {
                    !records
                        .iter()
                        .any(|old| old.process.identity() == p.process.identity())
                        || alive
                            .iter()
                            .any(|a| a.process.identity() == p.process.identity())
                });
                for record in alive {
                    if !current
                        .iter()
                        .any(|old| old.process.identity() == record.process.identity())
                    {
                        current.push(record);
                    }
                }
            }
            drop(stored);
            ensure!(
                self.active(),
                "Conversation listener owner is revoked or closed"
            );
            ensure!(
                !self.state.stopped.load(Ordering::Acquire)
                    && !cancel.load(Ordering::Acquire)
                    && Instant::now() < deadline,
                "Listener observation cancelled or timed out"
            );
            Ok(ports.into_iter().collect())
        }
    }
}
impl Registry {
    pub fn owner(&self, chat: impl Into<String>) -> Result<Owner> {
        self.owner_with_pin(chat, None)
    }
    pub fn owner_with_pin(
        &self,
        chat: impl Into<String>,
        _keep_alive: Option<std::sync::Weak<dyn KeepAlive>>,
    ) -> Result<Owner> {
        ensure!(
            !self.state.stopped.load(Ordering::Acquire),
            "Listener observation registry is closed"
        );
        let chat = chat.into();
        ensure!(
            !chat.is_empty() && chat.len() <= 1024,
            "Conversation owner is invalid"
        );
        Ok(Owner {
            admission: Arc::new(Mutex::new(true)),
            #[cfg(target_os = "linux")]
            id: uuid::Uuid::new_v4(),
            chat: chat.into(),
            state: self.state.clone(),
            #[cfg(target_os = "linux")]
            keep_alive: _keep_alive,
        })
    }
    pub fn owns(&self, owner: &Owner) -> bool {
        Arc::ptr_eq(&self.state, &owner.state)
    }
    pub fn close(&self) {
        self.state.stopped.store(true, Ordering::Release);
        #[cfg(target_os = "linux")]
        self.state
            .records
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .clear();
    }
    #[cfg(target_os = "linux")]
    pub(super) fn adopt(
        &self,
        owner: &Owner,
        anchor: &linux::Anchor,
        pids: &[u32],
        cancel: &AtomicBool,
        deadline: Instant,
    ) -> Result<()> {
        let processes = self.validate(owner, anchor, pids, cancel, deadline)?;
        self.insert(owner, processes, cancel, deadline)
    }
    #[cfg(target_os = "linux")]
    fn validate(
        &self,
        owner: &Owner,
        anchor: &linux::Anchor,
        pids: &[u32],
        cancel: &AtomicBool,
        deadline: Instant,
    ) -> Result<Vec<linux::Process>> {
        ensure!(
            self.owns(owner) && owner.active(),
            "Listener owner is stale or belongs to another command manager"
        );
        ensure!(
            pids.len() <= 256,
            "Command reported too many background processes"
        );
        let mut admitted = vec![];
        let mut queue = pids.to_vec();
        let mut seen = std::collections::BTreeSet::new();
        while let Some(pid) = queue.pop() {
            ensure!(
                !cancel.load(Ordering::Acquire) && Instant::now() < deadline,
                "Listener adoption cancelled or timed out"
            );
            if !seen.insert(pid) {
                continue;
            }
            ensure!(
                seen.len() <= 512,
                "Command descendant observation budget exceeded"
            );
            if let Some(process) = anchor.adopt(pid)? {
                queue.extend(process.children()?);
                admitted.push(process);
            }
        }
        self.prune(cancel, deadline)?;
        Ok(admitted)
    }
    #[cfg(target_os = "linux")]
    fn insert(
        &self,
        owner: &Owner,
        processes: Vec<linux::Process>,
        cancel: &AtomicBool,
        deadline: Instant,
    ) -> Result<()> {
        // Only the final in-memory commit holds admission. Revocation must not
        // wait behind bounded proc/socket reads on the UI thread. Recheck after
        // those reads so an already validated old principal cannot reappear.
        let _admitted = owner.admit()?;
        ensure!(
            !cancel.load(Ordering::Acquire) && Instant::now() < deadline,
            "Listener adoption cancelled or timed out"
        );
        ensure!(
            self.owns(owner),
            "Listener owner belongs to another command manager"
        );
        let mut records = self
            .state
            .records
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        ensure!(
            !self.state.stopped.load(Ordering::Acquire),
            "Listener observation registry is closed"
        );
        ensure!(
            records.values().map(Vec::len).sum::<usize>() + processes.len() <= 512,
            "Application listener process budget exceeded"
        );
        let list = records.entry(owner.id).or_default();
        for process in processes {
            if !list
                .iter()
                .any(|old| old.process.identity() == process.identity())
            {
                list.push(Arc::new(Observed {
                    process,
                    _keep_alive: owner.keep_alive.as_ref().and_then(std::sync::Weak::upgrade),
                }));
            }
        }
        Ok(())
    }
    #[cfg(target_os = "linux")]
    fn prune(&self, cancel: &AtomicBool, deadline: Instant) -> Result<()> {
        let snapshot = self
            .state
            .records
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .values()
            .flatten()
            .cloned()
            .collect::<Vec<_>>();
        let mut dead = std::collections::BTreeSet::new();
        for record in snapshot {
            ensure!(
                !cancel.load(Ordering::Acquire) && Instant::now() < deadline,
                "Listener observation cancelled or timed out"
            );
            if !record.process.live()? {
                dead.insert(record.process.identity());
            }
        }
        let mut stored = self
            .state
            .records
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        for records in stored.values_mut() {
            records.retain(|record| !dead.contains(&record.process.identity()));
        }
        stored.retain(|_, records| !records.is_empty());
        Ok(())
    }
}

#[cfg(target_os = "linux")]
pub(super) mod capture;
#[cfg(target_os = "linux")]
pub(super) mod linux;
#[cfg(target_os = "linux")]
pub(in crate::commands) use capture::Capture;
#[cfg(not(target_os = "linux"))]
pub(in crate::commands) struct Capture(std::convert::Infallible);
#[cfg(target_os = "linux")]
pub(in crate::commands) type Reader = tokio::net::UnixStream;
#[cfg(not(target_os = "linux"))]
pub(in crate::commands) type Reader = tokio::io::Empty;
#[cfg(not(target_os = "linux"))]
impl Capture {
    pub fn add(&mut self, _: &[u8]) {
        match self.0 {}
    }
    pub fn pids(&self) -> Result<Vec<u32>> {
        match self.0 {}
    }
}
