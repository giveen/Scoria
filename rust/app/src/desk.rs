//! App-owned peer file claims and shared-work leases.
//! This coordinator grants no filesystem or tool permission. Callers must retain
//! normal admission and recheck an effective path after rule/permission rewrites.
use crate::permissions::Platform;
use anyhow::{Result, ensure};
use serde_json::Value;
use std::{
    sync::{
        Arc, Mutex, Weak,
        atomic::{AtomicBool, Ordering},
    },
    time::{Duration, Instant},
};

const MAX_ACTORS: usize = 256;
const MAX_FILES: usize = 4096;
const RECENT: Duration = Duration::from_secs(30 * 60);

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Brief {
    pub chat: String,
    pub helper: Option<String>,
    pub title: String,
    pub task: String,
    pub cwd: String,
}
impl Brief {
    fn validate(&self) -> Result<()> {
        ensure!(
            !self.chat.is_empty() && self.chat.len() <= 1024,
            "Invalid Desk chat identity"
        );
        ensure!(
            self.helper
                .as_ref()
                .is_none_or(|id| !id.is_empty() && id.len() <= 1024),
            "Invalid Desk helper identity"
        );
        ensure!(
            self.title.len() <= 16 * 1024
                && self.task.len() <= 64 * 1024
                && self.cwd.len() <= 32 * 1024,
            "Desk metadata exceeds its budget"
        );
        Ok(())
    }
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Build,
    Git,
}
impl Kind {
    fn index(self) -> usize {
        match self {
            Self::Build => 0,
            Self::Git => 1,
        }
    }
}

/// Only `resolve` constructs a production claim key. Model strings are not
/// ownership; resolution uses the existing project/private-data admission.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ClaimPath(String);
impl ClaimPath {
    pub fn resolve(
        cwd: &std::path::Path,
        private_root: &std::path::Path,
        given: &str,
    ) -> Result<Self> {
        let path = crate::tools::resolve(cwd, private_root, given)?;
        Ok(Self(
            path.to_str()
                .ok_or_else(|| anyhow::anyhow!("Claim path is not Unicode"))?
                .to_owned(),
        ))
    }
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Peer {
    pub actor: uuid::Uuid,
    pub brief: Brief,
    pub files: Vec<String>,
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Named {
    pub peer: Peer,
    pub shown: String,
}
struct Seat {
    id: uuid::Uuid,
    brief: Brief,
    files: Vec<(String, String)>,
    running: [Option<uuid::Uuid>; 2],
}
impl Seat {
    fn peer(&self) -> Peer {
        Peer {
            actor: self.id,
            brief: self.brief.clone(),
            files: self.files.iter().map(|(_, shown)| shown.clone()).collect(),
        }
    }
}
struct Recent {
    peer: Peer,
    at: Instant,
}
#[derive(Default)]
struct State {
    seats: Vec<Seat>,
    recent: Vec<Recent>,
    closed: bool,
}
struct Shared {
    state: Mutex<State>,
    changed: tokio::sync::Notify,
    platform: Platform,
}
#[derive(Clone)]
pub struct Desk(Arc<Shared>);
struct Principal {
    desk: Weak<Shared>,
    id: uuid::Uuid,
}
#[derive(Clone)]
pub struct Actor(Arc<Principal>);
pub struct Lease {
    desk: Weak<Shared>,
    actor: uuid::Uuid,
    kind: Kind,
    job: uuid::Uuid,
}

fn overlap(platform: Platform, a: &str, b: &str) -> bool {
    !a.is_empty()
        && !b.is_empty()
        && (crate::permissions::inside(platform, a, &Value::String(b.into()))
            || crate::permissions::inside(platform, b, &Value::String(a.into())))
}
fn leave(shared: &Shared, id: uuid::Uuid, remember: bool) {
    let mut state = shared
        .state
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    if !remember {
        state.recent.retain(|old| old.peer.actor != id);
    }
    if let Some(index) = state.seats.iter().position(|seat| seat.id == id) {
        let seat = state.seats.remove(index);
        if remember && !seat.files.is_empty() && !state.closed {
            state.recent.retain(|recent| recent.at.elapsed() <= RECENT);
            if state.recent.len() == MAX_ACTORS {
                state.recent.remove(0);
            }
            state.recent.push(Recent {
                peer: seat.peer(),
                at: Instant::now(),
            });
        }
    }
    drop(state);
    shared.changed.notify_waiters();
}
impl Drop for Principal {
    fn drop(&mut self) {
        if let Some(shared) = self.desk.upgrade() {
            leave(&shared, self.id, false);
        }
    }
}
impl Desk {
    pub fn new(platform: Platform) -> Self {
        Self(Arc::new(Shared {
            state: Mutex::new(State::default()),
            changed: tokio::sync::Notify::new(),
            platform,
        }))
    }
    pub fn enter(&self, brief: Brief) -> Result<Actor> {
        brief.validate()?;
        let mut state = self
            .0
            .state
            .lock()
            .map_err(|_| anyhow::anyhow!("Desk state poisoned"))?;
        ensure!(!state.closed, "Desk is closed");
        ensure!(
            state.seats.len() < MAX_ACTORS,
            "Desk active actor budget exceeded"
        );
        let id = uuid::Uuid::new_v4();
        // Reentering a conversation/helper removes its recent completion note.
        state.recent.retain(|old| {
            old.peer.brief.chat != brief.chat || old.peer.brief.helper != brief.helper
        });
        state.seats.push(Seat {
            id,
            brief,
            files: vec![],
            running: [None; 2],
        });
        Ok(Actor(Arc::new(Principal {
            desk: Arc::downgrade(&self.0),
            id,
        })))
    }
    pub fn close(&self) {
        let mut state = self
            .0
            .state
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        state.closed = true;
        state.seats.clear();
        state.recent.clear();
        drop(state);
        self.0.changed.notify_waiters();
    }
    /// Called by an app-owned lock/delete boundary, never a model argument.
    pub fn revoke_chat(&self, chat: &str) {
        let mut state = self
            .0
            .state
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        state.seats.retain(|seat| seat.brief.chat != chat);
        state.recent.retain(|old| old.peer.brief.chat != chat);
        drop(state);
        self.0.changed.notify_waiters();
    }
}
impl Actor {
    pub fn id(&self) -> uuid::Uuid {
        self.0.id
    }
    fn shared(&self) -> Result<Arc<Shared>> {
        self.0
            .desk
            .upgrade()
            .ok_or_else(|| anyhow::anyhow!("Desk is closed"))
    }
    pub fn active(&self) -> bool {
        self.shared().is_ok_and(|shared| {
            shared.state.lock().is_ok_and(|state| {
                !state.closed && state.seats.iter().any(|seat| seat.id == self.id())
            })
        })
    }
    pub fn leave(&self) {
        if let Some(shared) = self.0.desk.upgrade() {
            leave(&shared, self.id(), true);
        }
    }
    /// Privacy/lifecycle revocation releases work without retaining its task in
    /// recent peer notes. Normal completion may call `leave` explicitly.
    pub fn revoke(&self) {
        if let Some(shared) = self.0.desk.upgrade() {
            leave(&shared, self.id(), false);
        }
    }
    pub fn update(&self, title: String, task: String) -> Result<()> {
        ensure!(
            title.len() <= 16 * 1024 && task.len() <= 64 * 1024,
            "Desk metadata exceeds its budget"
        );
        let shared = self.shared()?;
        let mut state = shared
            .state
            .lock()
            .map_err(|_| anyhow::anyhow!("Desk state poisoned"))?;
        let seat = state
            .seats
            .iter_mut()
            .find(|seat| seat.id == self.id())
            .ok_or_else(|| anyhow::anyhow!("Desk actor is revoked"))?;
        seat.brief.title = title;
        seat.brief.task = task;
        Ok(())
    }
    pub fn peers(&self) -> Result<Vec<Peer>> {
        let shared = self.shared()?;
        let state = shared
            .state
            .lock()
            .map_err(|_| anyhow::anyhow!("Desk state poisoned"))?;
        let own = state
            .seats
            .iter()
            .find(|seat| seat.id == self.id())
            .ok_or_else(|| anyhow::anyhow!("Desk actor is revoked"))?;
        Ok(state
            .seats
            .iter()
            .filter(|seat| {
                seat.id != self.id() && overlap(shared.platform, &own.brief.cwd, &seat.brief.cwd)
            })
            .map(Seat::peer)
            .collect())
    }
    pub fn finished(&self) -> Result<Vec<Peer>> {
        let shared = self.shared()?;
        let mut state = shared
            .state
            .lock()
            .map_err(|_| anyhow::anyhow!("Desk state poisoned"))?;
        let own = state
            .seats
            .iter()
            .find(|seat| seat.id == self.id())
            .ok_or_else(|| anyhow::anyhow!("Desk actor is revoked"))?
            .brief
            .clone();
        state.recent.retain(|old| old.at.elapsed() <= RECENT);
        Ok(state
            .recent
            .iter()
            .filter(|old| {
                old.peer.actor != self.id()
                    && overlap(shared.platform, &own.cwd, &old.peer.brief.cwd)
            })
            .map(|old| old.peer.clone())
            .collect())
    }
    pub fn holder(&self, path: &ClaimPath) -> Result<Option<Peer>> {
        let shared = self.shared()?;
        let state = shared
            .state
            .lock()
            .map_err(|_| anyhow::anyhow!("Desk state poisoned"))?;
        ensure!(
            state.seats.iter().any(|seat| seat.id == self.id()),
            "Desk actor is revoked"
        );
        let key = if shared.platform == Platform::Windows {
            path.0.replace('/', "\\").to_lowercase()
        } else {
            path.0.clone()
        };
        Ok(state
            .seats
            .iter()
            .find(|seat| seat.id != self.id() && seat.files.iter().any(|(old, _)| old == &key))
            .map(Seat::peer))
    }
    /// Claims are intent, not proof that a write succeeded. A claim lasts until
    /// this actor leaves, matching Source's pre-rule file ownership.
    pub fn claim(&self, path: &ClaimPath, shown: String) -> Result<Option<Peer>> {
        ensure!(
            shown.len() <= 32 * 1024,
            "Desk shown path exceeds its budget"
        );
        let shared = self.shared()?;
        let mut state = shared
            .state
            .lock()
            .map_err(|_| anyhow::anyhow!("Desk state poisoned"))?;
        ensure!(
            state.seats.iter().any(|seat| seat.id == self.id()),
            "Desk actor is revoked"
        );
        let key = if shared.platform == Platform::Windows {
            path.0.replace('/', "\\").to_lowercase()
        } else {
            path.0.clone()
        };
        // JavaScript's holder→claim pair has no await between its operations.
        // Combine them under one lock so native workers keep that atomicity.
        if let Some(other) = state
            .seats
            .iter()
            .find(|seat| seat.id != self.id() && seat.files.iter().any(|(path, _)| path == &key))
        {
            return Ok(Some(other.peer()));
        }
        let seat = state
            .seats
            .iter_mut()
            .find(|seat| seat.id == self.id())
            .unwrap();
        if let Some((_, value)) = seat.files.iter_mut().find(|(old, _)| old == &key) {
            *value = shown;
        } else {
            ensure!(
                seat.files.len() < MAX_FILES,
                "Desk file claim budget exceeded"
            );
            seat.files.push((key, shown));
        }
        Ok(None)
    }
    pub fn named(&self, command: &str) -> Result<Option<Named>> {
        ensure!(
            command.len() <= 4 * 1024 * 1024,
            "Desk command exceeds its budget"
        );
        for peer in self.peers()? {
            for shown in &peer.files {
                let base = shown.rsplit(['\\', '/']).next().unwrap_or("");
                if command.contains(shown)
                    || (base.encode_utf16().count() > 3
                        && base.contains('.')
                        && command.contains(base))
                {
                    return Ok(Some(Named {
                        peer: peer.clone(),
                        shown: shown.clone(),
                    }));
                }
            }
        }
        Ok(None)
    }
    /// Wait off the UI thread. No callback, sleep, process or I/O holds the lock.
    pub async fn take(
        &self,
        kind: Kind,
        cancel: &AtomicBool,
        deadline: Instant,
        mut on_wait: impl FnMut(Peer),
    ) -> Result<Lease> {
        let shared = self.shared()?;
        let mut previous = None;
        loop {
            ensure!(
                !cancel.load(Ordering::Acquire) && Instant::now() < deadline,
                "Desk lease cancelled or timed out"
            );
            let other = {
                let mut state = shared
                    .state
                    .lock()
                    .map_err(|_| anyhow::anyhow!("Desk state poisoned"))?;
                let own = state
                    .seats
                    .iter()
                    .find(|seat| seat.id == self.id())
                    .ok_or_else(|| anyhow::anyhow!("Desk actor is revoked"))?;
                let other = state
                    .seats
                    .iter()
                    .find(|seat| {
                        seat.id != self.id()
                            && overlap(shared.platform, &own.brief.cwd, &seat.brief.cwd)
                            && seat.running[kind.index()].is_some()
                    })
                    .map(|seat| (seat.peer(), seat.running[kind.index()].unwrap()));
                if other.is_none() {
                    let job = uuid::Uuid::new_v4();
                    state
                        .seats
                        .iter_mut()
                        .find(|seat| seat.id == self.id())
                        .unwrap()
                        .running[kind.index()] = Some(job);
                    return Ok(Lease {
                        desk: Arc::downgrade(&shared),
                        actor: self.id(),
                        kind,
                        job,
                    });
                }
                other
            };
            let (peer, job) = other.unwrap();
            if previous != Some((peer.actor, job)) {
                previous = Some((peer.actor, job));
                on_wait(peer);
            }
            // A short timer also observes caller cancellation and closes a
            // notification-registration race without blocking executor threads.
            tokio::select! { _=shared.changed.notified()=>{}, _=tokio::time::sleep(Duration::from_millis(20).min(deadline.saturating_duration_since(Instant::now())))=>{} }
        }
    }
}
impl Drop for Lease {
    fn drop(&mut self) {
        if let Some(shared) = self.desk.upgrade() {
            let mut state = shared
                .state
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            if let Some(seat) = state.seats.iter_mut().find(|seat| seat.id == self.actor)
                && seat.running[self.kind.index()] == Some(self.job)
            {
                seat.running[self.kind.index()] = None;
            }
            drop(state);
            shared.changed.notify_waiters();
        }
    }
}
