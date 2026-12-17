//! Routine scheduling and durable native dispatch, compatible with desktop/routines.js.
//! The caller drives claim_due() every POLL_INTERVAL and on wake/resume; no models run on load.
use crate::{
    calendar::{Wall, known_zone, to_moment, to_wall},
    store::Store,
};
use anyhow::{Context, Result, anyhow, bail};
#[cfg(test)]
#[path = "routines/creation_tests.rs"]
mod creation_tests;
use chrono::{DateTime, Datelike, Duration, NaiveDate, NaiveDateTime, Utc};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};
use std::{
    collections::{BTreeMap, BTreeSet},
    fs::{self, File, OpenOptions, TryLockError},
    path::PathBuf,
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering},
    },
    time::Duration as StdDuration,
};

pub const POLL_INTERVAL: StdDuration = StdDuration::from_secs(20);
pub const MAX_ROUTINES: usize = 50;
const MINUTE: i64 = 60_000;
const KEY: &str = "routines";
fn all_days() -> Vec<u32> {
    (0..7).collect()
}
fn version() -> u32 {
    1
}

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(tag = "kind", rename_all = "lowercase")]
pub enum RoutineRule {
    Once {
        at: i64,
    },
    Every {
        minutes: u32,
        #[serde(default = "all_days")]
        days: Vec<u32>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        from: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        to: Option<String>,
    },
    Daily {
        time: String,
    },
    Weekly {
        #[serde(default = "all_days")]
        days: Vec<u32>,
        time: String,
    },
    Monthly {
        day: u32,
        time: String,
    },
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Routine {
    pub id: String,
    pub text: String,
    pub chat: String,
    pub own: bool,
    pub effort: String,
    pub rule: RoutineRule,
    pub paused: bool,
    pub by: String,
    pub created: i64,
    pub next: i64,
    pub last: i64,
    pub runs: u64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub active_run: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub last_run: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub last_status: Option<RunStatus>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub last_error: Option<String>,
    #[serde(flatten)]
    pub extra: Map<String, Value>,
}
impl Default for Routine {
    fn default() -> Self {
        Self {
            id: String::new(),
            text: String::new(),
            chat: String::new(),
            own: false,
            effort: String::new(),
            rule: RoutineRule::Once { at: 0 },
            paused: false,
            by: "user".into(),
            created: 0,
            next: 0,
            last: 0,
            runs: 0,
            active_run: None,
            last_run: None,
            last_status: None,
            last_error: None,
            extra: Map::new(),
        }
    }
}
impl Routine {
    pub fn enabled(&self) -> bool {
        !self.paused
    }
    pub fn live(&self) -> bool {
        !self.paused && self.next > 0
    }
}

#[derive(Clone, Copy, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum RunStatus {
    Queued,
    Running,
    Success,
    Error,
    Cancelled,
    Interrupted,
    Skipped,
}
impl RunStatus {
    pub fn terminal(self) -> bool {
        !matches!(self, Self::Queued | Self::Running)
    }
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RunRecord {
    pub id: String,
    pub routine_id: String,
    pub chat: String,
    pub owner: String,
    pub at: i64,
    pub scheduled_for: Option<i64>,
    pub manual: bool,
    pub status: RunStatus,
    pub started: Option<i64>,
    pub finished: Option<i64>,
    #[serde(default)]
    pub cancel_requested: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub result: Option<Value>,
}
#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(default)]
struct State {
    #[serde(default = "version")]
    version: u32,
    items: Vec<Routine>,
    #[serde(rename = "nativeRuns", skip_serializing_if = "Vec::is_empty")]
    native_runs: Vec<RunRecord>,
    #[serde(flatten)]
    extra: Map<String, Value>,
}
impl Default for State {
    fn default() -> Self {
        Self {
            version: 1,
            items: Vec::new(),
            native_runs: Vec::new(),
            extra: Map::new(),
        }
    }
}
fn read_state(value: Option<Value>) -> Result<State> {
    value
        .map(serde_json::from_value)
        .transpose()
        .context("Invalid routines store")
        .map(Option::unwrap_or_default)
}

pub trait Clock: Send + Sync {
    fn now_ms(&self) -> i64;
}
pub struct SystemClock;
impl Clock for SystemClock {
    fn now_ms(&self) -> i64 {
        Utc::now().timestamp_millis()
    }
}

#[derive(Clone, Debug)]
pub struct RunTicket {
    pub id: String,
    pub routine_id: String,
    pub chat: String,
    pub at: i64,
    pub manual: bool,
}
impl From<&RunRecord> for RunTicket {
    fn from(r: &RunRecord) -> Self {
        Self {
            id: r.id.clone(),
            routine_id: r.routine_id.clone(),
            chat: r.chat.clone(),
            at: r.at,
            manual: r.manual,
        }
    }
}
#[derive(Clone, Debug)]
pub struct RunRequest {
    pub run_id: String,
    pub routine_id: String,
    pub chat: String,
    pub text: String,
    pub effort: String,
    pub own: bool,
    pub at: i64,
    pub manual: bool,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ChatAvailability {
    Ready,
    Busy,
    Locked,
    Trashed,
    Missing,
}
pub struct StartedRun {
    pub request: RunRequest,
    pub cancel: Arc<AtomicBool>,
    owner: String,
}
pub enum BeginResult {
    Started(StartedRun),
    Deferred,
    Finished(RunRecord),
}
pub enum DispatchResult {
    Deferred,
    Finished(Box<RunRecord>),
}

struct Owner {
    id: String,
    path: PathBuf,
    // Held for the service's entire lifetime; OS locks release even after a crash.
    _lease: File,
    cancellations: Mutex<BTreeMap<String, Arc<AtomicBool>>>,
}
impl Drop for Owner {
    fn drop(&mut self) {
        if let Ok(tokens) = self.cancellations.lock() {
            for token in tokens.values() {
                token.store(true, Ordering::Release);
            }
        }
        let _ = fs::remove_file(&self.path);
    }
}
#[derive(Clone)]
pub struct RoutineService {
    store: Store,
    owner: Arc<Owner>,
    clock: Arc<dyn Clock>,
    zone: Value,
}

impl RoutineService {
    pub fn new(store: Store) -> Result<Self> {
        Self::with_clock(store, Arc::new(SystemClock), "local")
    }
    pub fn with_clock(store: Store, clock: Arc<dyn Clock>, zone: &str) -> Result<Self> {
        if !known_zone(zone) {
            bail!("Unknown routine time zone: {zone}");
        }
        fs::create_dir_all(store.root())?;
        let id = uuid::Uuid::new_v4().simple().to_string();
        let path = store.root().join(format!(".routines-owner-{id}.lock"));
        let lease = open_lock(&path, true)?;
        lease.lock()?;
        let service = Self {
            store,
            owner: Arc::new(Owner {
                id,
                path,
                _lease: lease,
                cancellations: Mutex::new(BTreeMap::new()),
            }),
            clock,
            zone: json!(zone),
        };
        service.recover_interrupted()?;
        Ok(service)
    }
    pub fn list(&self) -> Result<Vec<Routine>> {
        Ok(read_state(self.store.read(KEY)?)?.items)
    }
    pub fn records(&self) -> Result<Vec<RunRecord>> {
        Ok(read_state(self.store.read(KEY)?)?.native_runs)
    }
    pub fn alive(&self) -> Result<bool> {
        Ok(self.list()?.iter().any(Routine::live))
    }
    fn mutate<T>(&self, change: impl FnOnce(&mut State) -> Result<T>) -> Result<T> {
        let lock = open_lock(&self.store.root().join(".routines-scheduler.lock"), false)?;
        lock.lock()?;
        let mut result = None;
        self.store.update(KEY, |before| {
            let mut state = read_state(before)?;
            result = Some(change(&mut state)?);
            prune_history(&mut state);
            serde_json::to_value(state).map_err(Into::into)
        })?;
        result.context("Routine transaction did not produce a result")
    }
    pub fn add(&self, data: Value) -> Result<Routine> {
        let now = self.clock.now_ms();
        let text = clean_text(&data["text"]);
        if text.is_empty() {
            bail!("A routine needs task text");
        }
        let rule = RoutineRule::clean(&data["rule"], now, &self.zone)?;
        let chat = data["chat"]
            .as_str()
            .filter(|s| !s.is_empty())
            .context("A routine needs a chat")?
            .to_owned();
        let next = rule.next_after(now, &self.zone)?;
        if next == 0 {
            bail!("The routine time is already past");
        }
        let item = Routine {
            id: format!("r{}", uuid::Uuid::new_v4().simple()),
            text,
            chat,
            own: truthy(&data["own"]),
            effort: data["effort"].as_str().unwrap_or("").into(),
            rule,
            by: if data["by"] == "agent" {
                "agent"
            } else {
                "user"
            }
            .into(),
            created: now,
            next,
            ..Default::default()
        };
        self.mutate(|state| {
            if state.items.len() >= MAX_ROUTINES {
                bail!("The routines list is full");
            }
            state.items.push(item.clone());
            Ok(item)
        })
    }
    /// Sidebar creation publishes its dedicated chat, initial event and schedule together.
    pub fn create_owned(&self, data: Value) -> Result<Routine> {
        self.create_owned_using(data, || Ok(()))
    }
    fn create_owned_using(
        &self,
        data: Value,
        finish: impl FnOnce() -> Result<()>,
    ) -> Result<Routine> {
        let now = self.clock.now_ms();
        let text = clean_text(&data["text"]);
        anyhow::ensure!(!text.is_empty(), "A routine needs task text");
        let rule = RoutineRule::clean(&data["rule"], now, &self.zone)?;
        let next = rule.next_after(now, &self.zone)?;
        anyhow::ensure!(next != 0, "The routine time is already past");
        let say = crate::routine_words::say(&rule, data["locale"].as_str().unwrap_or("en"), now)?;
        let lock = open_lock(&self.store.root().join(".routines-scheduler.lock"), false)?;
        lock.lock()?;
        self.store.transaction(|tx| {
            let before_index=tx.read("index")?;let before_routines=tx.read(KEY)?;let mut state=read_state(before_routines.clone())?;anyhow::ensure!(state.items.len()<MAX_ROUTINES,"The routines list is full");
            let mut library:crate::model::Library=before_index.clone().map(serde_json::from_value).transpose()?.unwrap_or_default();let id=library.create(&text,false,"");let chat=library.chats.last_mut().context("Could not create a routine chat")?;chat.created=now;chat.updated=now;chat.extra.insert("routine".into(),json!(true));
            for key in ["model","effort","nativeProvider"] {if let Some(value)=data.get(key).filter(|value|value.is_string()){chat.extra.insert(key.into(),value.clone());}}
            if data["kind"]=="chat"{chat.extra.insert("kind".into(),json!("chat"));}
            let item=Routine{id:format!("r{}",uuid::Uuid::new_v4().simple()),chat:id.clone(),text,own:true,effort:data["effort"].as_str().unwrap_or_default().into(),rule,created:now,next,..Default::default()};state.items.push(item.clone());
            let body_key=format!("chats/{id}");anyhow::ensure!(tx.read(&body_key)?.is_none(),"The new routine chat id is already in use");
            let result=(|| {tx.write(&body_key,&json!({"version":1,"messages":[{"role":"routine","kind":"set","routine":item.id,"text":item.text,"say":say}],"tokens":0}))?;tx.write(KEY,&serde_json::to_value(state)?)?;tx.write("index",&serde_json::to_value(library)?)?;finish()})();
            if let Err(error)=result {let mut failures=Vec::new();for (key,value) in [("index",before_index),(KEY,before_routines),(&body_key,None)]{let result=match value{Some(value)=>tx.write(key,&value),None=>tx.remove(key)};if let Err(error)=result{failures.push(format!("{key}: {error}"));}}if !failures.is_empty(){bail!("Could not create routine: {error}; restoration failed: {}",failures.join("; "));}return Err(error)}
            Ok(item)
        })
    }
    pub fn update(&self, id: &str, changes: &Value) -> Result<Routine> {
        let now = self.clock.now_ms();
        self.mutate(|state| {
            let item = state
                .items
                .iter_mut()
                .find(|item| item.id == id)
                .context("Routine does not exist")?;
            let mut updated = item.clone();
            if changes.get("text").is_some() {
                let text = clean_text(&changes["text"]);
                if text.is_empty() {
                    bail!("A routine needs task text");
                }
                updated.text = text;
            }
            if let Some(effort) = changes.get("effort").and_then(Value::as_str) {
                updated.effort = effort.into();
            }
            let mut moved = false;
            if let Some(rule) = changes.get("rule") {
                let rule = RoutineRule::clean(rule, now, &self.zone)?;
                if matches!(rule, RoutineRule::Once { .. })
                    && rule.next_after(now, &self.zone)? == 0
                {
                    bail!("The routine time is already past");
                }
                updated.rule = rule;
                moved = true;
            }
            if let Some(paused) = changes.get("paused") {
                let paused = truthy(paused);
                moved |= paused != updated.paused;
                updated.paused = paused;
            }
            if moved && !updated.paused {
                updated.next = updated.rule.next_after(now, &self.zone)?;
            }
            *item = updated.clone();
            Ok(updated)
        })
    }
    pub fn remove(&self, id: &str) -> Result<bool> {
        let now = self.clock.now_ms();
        let result = self.mutate(|state| {
            let before = state.items.len();
            state.items.retain(|item| item.id != id);
            for run in &mut state.native_runs {
                if run.routine_id == id {
                    request_cancel(run, now);
                }
            }
            Ok(state.items.len() != before)
        })?;
        self.refresh_cancellations()?;
        Ok(result)
    }
    /// Removing an owned routine never deletes its chat. Deleting a chat explicitly removes all its routines.
    pub fn forget_chat(&self, chat: &str) -> Result<usize> {
        let now = self.clock.now_ms();
        let removed = self.mutate(|state| {
            let before = state.items.len();
            state.items.retain(|item| item.chat != chat);
            for run in &mut state.native_runs {
                if run.chat == chat {
                    request_cancel(run, now);
                }
            }
            Ok(before - state.items.len())
        })?;
        self.refresh_cancellations()?;
        Ok(removed)
    }
    /// The scheduler lock precedes the store writer lock, matching normal routine mutation.
    /// Permanently deleting a chat and its routine links must not reenter Store.update.
    pub fn delete_chat(&self, chat: &str) -> Result<Option<crate::model::DeletedChat>> {
        let lock = open_lock(&self.store.root().join(".routines-scheduler.lock"), false)?;
        lock.lock()?;
        let result = self.store.transaction(|tx| {
            let mut state = read_state(tx.read(KEY)?)?;
            anyhow::ensure!(
                !state
                    .native_runs
                    .iter()
                    .any(|run| run.chat == chat && !run.status.terminal()),
                "A routine still owns this chat; stop it before deleting."
            );
            state.items.retain(|item| item.chat != chat);
            let routines = serde_json::to_value(state)?;
            crate::model::delete_within(tx, chat, || tx.write(KEY, &routines))
        })?;
        Ok(result)
    }
    pub fn delete_project(
        &self,
        path: &str,
        case_insensitive: bool,
    ) -> Result<Vec<crate::model::DeletedChat>> {
        let lock = open_lock(&self.store.root().join(".routines-scheduler.lock"), false)?;
        lock.lock()?;
        self.store.transaction(|tx| {
            let index = tx.read("index")?.context("Chat index no longer exists")?;
            let ids = crate::model::project_chat_ids(&index, path, case_insensitive)?;
            let mut state = read_state(tx.read(KEY)?)?;
            anyhow::ensure!(
                !state
                    .native_runs
                    .iter()
                    .any(|run| ids.contains(&run.chat) && !run.status.terminal()),
                "A routine still owns a project chat; stop it before deleting."
            );
            state.items.retain(|item| !ids.contains(&item.chat));
            let routines = serde_json::to_value(state)?;
            crate::model::delete_project_within(tx, path, case_insensitive, || {
                tx.write(KEY, &routines)
            })
        })
    }
    /// Advance and persist deadlines BEFORE returning tickets; each missed schedule coalesces into one run.
    pub fn claim_due(&self) -> Result<Vec<RunTicket>> {
        self.refresh_cancellations()?;
        let now = self.clock.now_ms();
        let owner = &self.owner.id;
        self.mutate(|state| {
            let mut tickets = Vec::new();
            for item in &mut state.items {
                if !item.live() || item.next > now {
                    continue;
                }
                let scheduled = item.next;
                item.next = item.rule.next_after(now, &self.zone)?;
                if state
                    .native_runs
                    .iter()
                    .any(|run| run.routine_id == item.id && run.scheduled_for == Some(scheduled))
                {
                    continue;
                }
                item.last = now;
                item.runs = item.runs.saturating_add(1);
                let run = new_record(item, owner, now, Some(scheduled), false);
                item.last_run = Some(run.id.clone());
                item.last_status = Some(RunStatus::Queued);
                item.last_error = None;
                tickets.push(RunTicket::from(&run));
                state.native_runs.push(run);
            }
            Ok(tickets)
        })
    }
    /// A manual run is allowed while paused or after a one-shot; its scheduled deadline is unchanged.
    pub fn run_now(&self, id: &str) -> Result<RunTicket> {
        let now = self.clock.now_ms();
        self.mutate(|state| {
            let item = state
                .items
                .iter_mut()
                .find(|item| item.id == id)
                .context("Routine does not exist")?;
            item.last = now;
            item.runs = item.runs.saturating_add(1);
            let run = new_record(item, &self.owner.id, now, None, true);
            item.last_run = Some(run.id.clone());
            item.last_status = Some(RunStatus::Queued);
            item.last_error = None;
            let ticket = RunTicket::from(&run);
            state.native_runs.push(run);
            Ok(ticket)
        })
    }
    pub fn pending(&self) -> Result<Vec<RunTicket>> {
        Ok(self
            .records()?
            .iter()
            .filter(|run| run.owner == self.owner.id && run.status == RunStatus::Queued)
            .map(RunTicket::from)
            .collect())
    }
    pub fn begin(&self, ticket: &RunTicket, availability: ChatAvailability) -> Result<BeginResult> {
        let now = self.clock.now_ms();
        let cancel = Arc::new(AtomicBool::new(false));
        let token = cancel.clone();
        let result = self.mutate(|state| {
            let index = state
                .native_runs
                .iter()
                .position(|run| run.id == ticket.id)
                .context("Routine run does not exist")?;
            if state.native_runs[index].owner != self.owner.id {
                bail!("Routine run belongs to another scheduler");
            }
            if state.native_runs[index].status.terminal() {
                return Ok(BeginResult::Finished(state.native_runs[index].clone()));
            }
            if state.native_runs[index].status != RunStatus::Queued {
                bail!("Routine run has already started");
            }
            let chat = state.native_runs[index].chat.clone();
            if availability == ChatAvailability::Busy
                || state
                    .native_runs
                    .iter()
                    .any(|run| run.chat == chat && run.status == RunStatus::Running)
            {
                return Ok(BeginResult::Deferred);
            }
            if availability == ChatAvailability::Missing {
                state.items.retain(|item| item.chat != chat);
                for run in &mut state.native_runs {
                    if run.chat == chat {
                        request_cancel(run, now);
                    }
                }
                return Ok(BeginResult::Finished(state.native_runs[index].clone()));
            }
            if matches!(
                availability,
                ChatAvailability::Locked | ChatAvailability::Trashed
            ) {
                let record = &mut state.native_runs[index];
                record.status = RunStatus::Skipped;
                record.finished = Some(now);
                record.error = Some(
                    if availability == ChatAvailability::Locked {
                        "The routine's chat is locked"
                    } else {
                        "The routine's chat is in trash"
                    }
                    .into(),
                );
                let record = record.clone();
                apply_status(state, &record);
                return Ok(BeginResult::Finished(record));
            }
            let routine = state
                .items
                .iter_mut()
                .find(|item| item.id == state.native_runs[index].routine_id);
            let Some(routine) = routine else {
                request_cancel(&mut state.native_runs[index], now);
                return Ok(BeginResult::Finished(state.native_runs[index].clone()));
            };
            let record = &mut state.native_runs[index];
            if record.cancel_requested {
                request_cancel(record, now);
                return Ok(BeginResult::Finished(record.clone()));
            }
            record.status = RunStatus::Running;
            record.started = Some(now);
            routine.active_run = Some(record.id.clone());
            if routine.last_run.as_deref() == Some(&record.id) {
                routine.last_status = Some(RunStatus::Running);
            }
            Ok(BeginResult::Started(StartedRun {
                request: RunRequest {
                    run_id: record.id.clone(),
                    routine_id: routine.id.clone(),
                    chat: routine.chat.clone(),
                    text: routine.text.clone(),
                    effort: routine.effort.clone(),
                    own: routine.own,
                    at: record.at,
                    manual: record.manual,
                },
                cancel: token,
                owner: self.owner.id.clone(),
            }))
        })?;
        if let BeginResult::Started(run) = &result {
            self.owner
                .cancellations
                .lock()
                .map_err(|_| anyhow!("Routine cancellation lock is poisoned"))?
                .insert(run.request.run_id.clone(), cancel);
        }
        Ok(result)
    }
    pub fn finish(&self, run: &StartedRun, result: Result<Value>) -> Result<RunRecord> {
        if run.owner != self.owner.id {
            bail!("Routine run belongs to another scheduler");
        }
        let now = self.clock.now_ms();
        let record = self.mutate(|state| {
            let record = state
                .native_runs
                .iter_mut()
                .find(|record| record.id == run.request.run_id)
                .context("Routine run does not exist")?;
            if record.owner != self.owner.id || record.status != RunStatus::Running {
                bail!("Routine run is no longer owned and running");
            }
            record.finished = Some(now);
            if record.cancel_requested || run.cancel.load(Ordering::Acquire) {
                record.status = RunStatus::Cancelled;
                record.error = Some("Stopped by the user".into());
            } else {
                match result {
                    Ok(result) => {
                        record.status = RunStatus::Success;
                        record.result = Some(result);
                        record.error = None;
                    }
                    Err(error) => {
                        record.status = RunStatus::Error;
                        record.error = Some(format!("{error:#}").chars().take(2000).collect());
                    }
                }
            }
            let record = record.clone();
            apply_status(state, &record);
            Ok(record)
        })?;
        self.owner
            .cancellations
            .lock()
            .map_err(|_| anyhow!("Routine cancellation lock is poisoned"))?
            .remove(&run.request.run_id);
        Ok(record)
    }
    /// Convenience for a worker: caller checks current chat state; callback runs only after a durable claim.
    pub fn execute(
        &self,
        ticket: &RunTicket,
        availability: ChatAvailability,
        callback: impl FnOnce(&RunRequest, &AtomicBool) -> Result<Value>,
    ) -> Result<DispatchResult> {
        match self.begin(ticket, availability)? {
            BeginResult::Deferred => Ok(DispatchResult::Deferred),
            BeginResult::Finished(record) => Ok(DispatchResult::Finished(Box::new(record))),
            BeginResult::Started(run) => {
                let result = callback(&run.request, &run.cancel);
                self.finish(&run, result)
                    .map(|record| DispatchResult::Finished(Box::new(record)))
            }
        }
    }
    pub fn cancel(&self, run_id: &str) -> Result<bool> {
        let now = self.clock.now_ms();
        let changed = self.mutate(|state| {
            let Some(record) = state.native_runs.iter_mut().find(|run| run.id == run_id) else {
                return Ok(false);
            };
            if record.status.terminal() {
                return Ok(false);
            }
            request_cancel(record, now);
            let record = record.clone();
            apply_status(state, &record);
            Ok(true)
        })?;
        self.refresh_cancellations()?;
        Ok(changed)
    }
    pub fn refresh_cancellations(&self) -> Result<()> {
        let records = self.records()?;
        let tokens = self
            .owner
            .cancellations
            .lock()
            .map_err(|_| anyhow!("Routine cancellation lock is poisoned"))?;
        for record in records {
            if record.cancel_requested
                && let Some(token) = tokens.get(&record.id)
            {
                token.store(true, Ordering::Release);
            }
        }
        Ok(())
    }
    /// Abandoned records are visible as interrupted, never automatically dispatched again.
    pub fn recover_interrupted(&self) -> Result<usize> {
        let now = self.clock.now_ms();
        self.mutate(|state|{let mut recovered=Vec::new();for record in &mut state.native_runs{
            if record.status.terminal() || record.owner==self.owner.id{continue;}
            if record.owner.len()!=32||!record.owner.bytes().all(|byte|byte.is_ascii_hexdigit()){bail!("Routine run contains an invalid owner lease identifier");}
            if owner_alive(self.store.root().join(format!(".routines-owner-{}.lock",record.owner)))?{continue;}
            record.status=if record.cancel_requested{RunStatus::Cancelled}else{RunStatus::Interrupted};record.finished=Some(now);record.error=Some("The previous scheduler stopped before this run completed; it was not retried to avoid duplicate work".into());recovered.push(record.clone());
        }let count=recovered.len();for record in recovered{apply_status(state,&record);}Ok(count)})
    }
}

fn open_lock(path: &PathBuf, exclusive_create: bool) -> Result<File> {
    if fs::symlink_metadata(path).is_ok_and(|metadata| metadata.file_type().is_symlink()) {
        bail!("Routine lock path is a symbolic link");
    }
    let mut options = OpenOptions::new();
    options.read(true).write(true);
    if exclusive_create {
        options.create_new(true);
    } else {
        options.create(true).truncate(false);
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
        options.custom_flags(nix::libc::O_NOFOLLOW);
    }
    options.open(path).context("Open routine scheduler lock")
}
fn owner_alive(path: PathBuf) -> Result<bool> {
    if fs::symlink_metadata(&path).is_ok_and(|metadata| metadata.file_type().is_symlink()) {
        bail!("Routine owner lease is a symbolic link");
    }
    let mut options = OpenOptions::new();
    options.read(true).write(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.custom_flags(nix::libc::O_NOFOLLOW);
    }
    let file = match options.open(path) {
        Ok(file) => file,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(false),
        Err(error) => return Err(error).context("Inspect routine owner lease"),
    };
    match file.try_lock() {
        Ok(()) => Ok(false),
        Err(TryLockError::WouldBlock) => Ok(true),
        Err(TryLockError::Error(error)) => Err(error).context("Inspect routine owner lease"),
    }
}
fn new_record(
    item: &Routine,
    owner: &str,
    now: i64,
    scheduled_for: Option<i64>,
    manual: bool,
) -> RunRecord {
    RunRecord {
        id: uuid::Uuid::new_v4().simple().to_string(),
        routine_id: item.id.clone(),
        chat: item.chat.clone(),
        owner: owner.into(),
        at: now,
        scheduled_for,
        manual,
        status: RunStatus::Queued,
        started: None,
        finished: None,
        cancel_requested: false,
        error: None,
        result: None,
    }
}
fn request_cancel(record: &mut RunRecord, now: i64) {
    if record.status.terminal() {
        return;
    }
    record.cancel_requested = true;
    if record.status == RunStatus::Queued {
        record.status = RunStatus::Cancelled;
        record.finished = Some(now);
        record.error = Some("Stopped before execution".into());
    }
}
fn apply_status(state: &mut State, record: &RunRecord) {
    if let Some(item) = state
        .items
        .iter_mut()
        .find(|item| item.id == record.routine_id)
    {
        if item.active_run.as_deref() == Some(&record.id) && record.status.terminal() {
            item.active_run = None;
        }
        if item.last_run.as_deref() == Some(&record.id) {
            item.last_status = Some(record.status);
            item.last_error = record.error.clone();
        }
    }
}
fn prune_history(state: &mut State) {
    let mut finished = state
        .native_runs
        .iter()
        .filter(|run| run.status.terminal())
        .count();
    state.native_runs.retain(|run| {
        if run.status.terminal() && finished > 500 {
            finished -= 1;
            false
        } else {
            true
        }
    });
}

fn truthy(value: &Value) -> bool {
    match value {
        Value::Null => false,
        Value::Bool(b) => *b,
        Value::Number(n) => n.as_f64().is_some_and(|n| n != 0.),
        Value::String(s) => !s.is_empty(),
        _ => true,
    }
}
fn number(value: Option<&Value>) -> Option<f64> {
    match value? {
        Value::Null => Some(0.),
        Value::Bool(b) => Some(if *b { 1. } else { 0. }),
        Value::Number(n) => n.as_f64(),
        Value::String(s) => {
            if s.trim().is_empty() {
                Some(0.)
            } else {
                s.trim().parse().ok()
            }
        }
        _ => None,
    }
}
fn clean_text(value: &Value) -> String {
    let raw = match value {
        Value::String(s) => s.clone(),
        Value::Null => String::new(),
        Value::Bool(b) => b.to_string(),
        Value::Number(n) => n.to_string(),
        Value::Array(items) => items.iter().map(clean_text).collect::<Vec<_>>().join(","),
        Value::Object(_) => "[object Object]".into(),
    };
    let raw = raw.replace("\r\n", "\n").replace('\r', "\n");
    let mut units = 0;
    raw.trim()
        .chars()
        .take_while(|ch| {
            units += ch.len_utf16();
            units <= 2000
        })
        .collect()
}
pub fn minutes_of(time: &str) -> Option<u32> {
    let time = time.trim();
    let (h, m) = time.split_once(':')?;
    if !(1..=2).contains(&h.len())
        || m.len() != 2
        || !h.bytes().chain(m.bytes()).all(|b| b.is_ascii_digit())
    {
        return None;
    }
    let h = h.parse::<u32>().ok()?;
    let m = m.parse::<u32>().ok()?;
    (h < 24 && m < 60).then_some(h * 60 + m)
}
pub fn time_of(minutes: u32) -> String {
    format!("{:02}:{:02}", minutes / 60, minutes % 60)
}
pub fn days_of(value: &Value) -> Vec<u32> {
    let Some(days) = value.as_array() else {
        return all_days();
    };
    let mut out = BTreeSet::new();
    for day in days {
        let n = if let Some(n) = day.as_u64() {
            u32::try_from(n).ok()
        } else {
            day.as_str()
                .and_then(|s| match s.trim().to_ascii_lowercase().as_str() {
                    "sun" | "sunday" => Some(0),
                    "mon" | "monday" => Some(1),
                    "tue" | "tuesday" => Some(2),
                    "wed" | "wednesday" => Some(3),
                    "thu" | "thursday" => Some(4),
                    "fri" | "friday" => Some(5),
                    "sat" | "saturday" => Some(6),
                    _ => None,
                })
        };
        if let Some(n) = n.filter(|n| *n <= 6) {
            out.insert(n);
        }
    }
    if out.is_empty() {
        all_days()
    } else {
        out.into_iter().collect()
    }
}

impl RoutineRule {
    pub fn clean(value: &Value, now: i64, zone: &Value) -> Result<Self> {
        match value["kind"]
            .as_str()
            .context("A routine needs a supported schedule kind")?
        {
            "once" => {
                let raw = value.get("at");
                let mut at = number(raw).filter(|n| n.is_finite());
                if at.is_none()
                    && let Some(text) = raw.and_then(Value::as_str)
                {
                    at = parse_once_date(text, zone).map(|n| n as f64);
                }
                if at.is_none()
                    && let Some(minutes) =
                        number(value.get("in_minutes")).filter(|n| n.is_finite() && *n > 0.)
                {
                    at = Some(now as f64 + minutes.round() * MINUTE as f64);
                }
                let at = at
                    .filter(|n| *n > 0. && *n <= i64::MAX as f64)
                    .context("A one-time routine needs a valid positive time")?;
                Ok(Self::Once {
                    at: (at / MINUTE as f64).floor() as i64 * MINUTE,
                })
            }
            "every" => {
                let minutes = number(value.get("minutes"))
                    .filter(|n| n.is_finite())
                    .context("An interval routine needs minutes")?
                    .round()
                    .clamp(5., 1440.) as u32;
                let from = value["from"].as_str().and_then(minutes_of);
                let to = value["to"].as_str().and_then(minutes_of);
                let window = from.zip(to).filter(|(from, to)| to > from);
                Ok(Self::Every {
                    minutes,
                    days: days_of(&value["days"]),
                    from: window.map(|(from, _)| time_of(from)),
                    to: window.map(|(_, to)| time_of(to)),
                })
            }
            kind @ ("daily" | "weekly" | "monthly") => {
                let time = time_of(
                    value["time"]
                        .as_str()
                        .and_then(minutes_of)
                        .context("A routine needs a time as HH:MM")?,
                );
                match kind {
                    "daily" => Ok(Self::Daily { time }),
                    "weekly" => Ok(Self::Weekly {
                        days: days_of(&value["days"]),
                        time,
                    }),
                    _ => {
                        let day = number(value.get("day"))
                            .filter(|n| n.is_finite())
                            .map(f64::round)
                            .filter(|n| *n >= 1. && *n <= 31.)
                            .context("Monthly routine day must be between 1 and 31")?
                            as u32;
                        Ok(Self::Monthly { day, time })
                    }
                }
            }
            _ => bail!("Unsupported routine schedule kind"),
        }
    }
    pub fn next_after(&self, after: i64, zone: &Value) -> Result<i64> {
        if let Self::Once { at } = self {
            return Ok(if *at > after { *at } else { 0 });
        }
        let wall = to_wall(after, zone)?;
        let date = NaiveDate::from_ymd_opt(wall.y, wall.m, wall.d)
            .context("Routine date is outside the supported range")?;
        if let Self::Every {
            minutes,
            days,
            from,
            to,
        } = self
        {
            if *minutes < 5 || *minutes > 1440 {
                bail!("Routine interval must be between 5 and 1440 minutes");
            }
            let from = from.as_deref().and_then(minutes_of).unwrap_or(0);
            let to = to.as_deref().and_then(minutes_of).unwrap_or(1439);
            let step = i64::from(*minutes) * MINUTE;
            for n in 0..=8 {
                let day = date
                    .checked_add_signed(Duration::days(n))
                    .context("Routine date overflow")?;
                if !days.contains(&day.weekday().num_days_from_sunday()) {
                    continue;
                }
                let start = moment_at(day, from, zone)?;
                let end = moment_at(day, to, zone)?;
                let count = if after < start {
                    0
                } else {
                    (after - start).div_euclid(step) + 1
                };
                let time = start
                    .checked_add(
                        count
                            .checked_mul(step)
                            .context("Routine interval overflow")?,
                    )
                    .context("Routine time overflow")?;
                if time <= end {
                    return Ok(time);
                }
            }
            return Ok(0);
        }
        let time = match self {
            Self::Daily { time } | Self::Weekly { time, .. } | Self::Monthly { time, .. } => {
                minutes_of(time).context("Invalid stored routine time")?
            }
            _ => return Ok(0),
        };
        for n in 0..=400 {
            let day = date
                .checked_add_signed(Duration::days(n))
                .context("Routine date overflow")?;
            match self {
                Self::Monthly { day: want, .. } => {
                    let last = (1..=31)
                        .filter(|d| NaiveDate::from_ymd_opt(day.year(), day.month(), *d).is_some())
                        .max()
                        .context("Invalid routine month")?;
                    if day.day() != (*want).min(last) {
                        continue;
                    }
                }
                Self::Weekly { days, .. }
                    if !days.contains(&day.weekday().num_days_from_sunday()) =>
                {
                    continue;
                }
                _ => {}
            }
            let time = moment_at(day, time, zone)?;
            if time > after {
                return Ok(time);
            }
        }
        Ok(0)
    }
}
fn moment_at(day: NaiveDate, minutes: u32, zone: &Value) -> Result<i64> {
    to_moment(
        &Wall {
            y: day.year(),
            m: day.month(),
            d: day.day(),
            h: minutes / 60,
            mi: minutes % 60,
        },
        zone,
    )
}
fn parse_once_date(text: &str, zone: &Value) -> Option<i64> {
    if let Ok(date) = DateTime::parse_from_rfc3339(text) {
        return Some(date.timestamp_millis());
    }
    if let Ok(date) = NaiveDate::parse_from_str(text, "%Y-%m-%d") {
        return Some(date.and_hms_opt(0, 0, 0)?.and_utc().timestamp_millis());
    }
    for format in [
        "%Y-%m-%dT%H:%M:%S",
        "%Y-%m-%dT%H:%M",
        "%Y-%m-%d %H:%M:%S",
        "%Y-%m-%d %H:%M",
    ] {
        if let Ok(date) = NaiveDateTime::parse_from_str(text, format) {
            return to_moment(
                &Wall {
                    y: date.year(),
                    m: date.month(),
                    d: date.day(),
                    h: chrono::Timelike::hour(&date),
                    mi: chrono::Timelike::minute(&date),
                },
                zone,
            )
            .ok();
        }
    }
    None
}
