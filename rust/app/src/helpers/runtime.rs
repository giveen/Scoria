//! Retained helper jobs. No provider/tool is selected by JSON in this layer.
//! The app supplies a runner whose future owns and drop-cancels/reaps effects.
use super::{
    SOURCE,
    state::{Action, Conversation, Finish, Helper},
};
use crate::commands;
use anyhow::{Context, Result, ensure};
use serde_json::Value;
use std::{
    collections::BTreeMap,
    future::Future,
    pin::Pin,
    sync::{
        Arc, Mutex, Weak,
        atomic::{AtomicBool, Ordering},
    },
    task::{Context as TaskContext, Poll},
    time::Duration,
};
use tokio::{
    sync::{Notify, broadcast},
    task::JoinHandle,
};
use uuid::Uuid;
pub type RunFuture = Pin<Box<dyn Future<Output = Result<Report>> + Send + 'static>>;
pub type Runner = Arc<dyn Fn(Session) -> RunFuture + Send + Sync>;
pub type Clock = Arc<dyn Fn() -> u64 + Send + Sync>;
#[derive(Clone, Debug, Default)]
pub struct Report {
    pub final_text: Option<String>,
}
#[derive(Clone, Debug)]
pub struct Change {
    pub chat: String,
    pub helper: Option<String>,
}
#[derive(Clone)]
pub struct Runtime {
    owner: Arc<Owner>,
}
struct Owner {
    state: Arc<State>,
}
struct State {
    inner: Mutex<Inner>,
    changed: Notify,
    events: broadcast::Sender<Change>,
    joining: tokio::sync::Mutex<()>,
    runner: Runner,
    clock: Clock,
}
struct Inner {
    closed: bool,
    conversations: BTreeMap<Uuid, Owned>,
    jobs: BTreeMap<Uuid, Job>,
}
struct Owned {
    chat: String,
    book: Conversation,
    turns: BTreeMap<String, Uuid>,
    pulse: u64,
    message: u64,
    runner: Option<Runner>,
}
struct Job {
    conversation: Uuid,
    helper: String,
    cancel: Arc<AtomicBool>,
    handle: JoinHandle<()>,
}

/// Cancel and detach matching jobs so stop and revoke can reap them without
/// waiting for the next helper call.
fn detach_jobs(inner: &mut Inner, mut matches: impl FnMut(&Job) -> bool) -> BTreeMap<Uuid, Job> {
    let keys: Vec<Uuid> = inner
        .jobs
        .iter()
        .filter(|(_, job)| matches(job))
        .map(|(id, _)| *id)
        .collect();
    let mut jobs = BTreeMap::new();
    for id in keys {
        if let Some(job) = inner.jobs.remove(&id) {
            job.cancel.store(true, Ordering::Release);
            jobs.insert(id, job);
        }
    }
    jobs
}
/// Opaque application conversation principal. Not serializable or model-built.
#[derive(Clone)]
pub struct Handle {
    state: Weak<State>,
    id: Uuid,
    chat: String,
}
/// Per-run identity, cancellation and safe state access supplied to the runner.
/// Never carry the parent turn's cancellation as this job's cancellation.
#[derive(Clone)]
pub struct Session {
    state: Arc<State>,
    conversation: Uuid,
    helper: String,
    turn: Uuid,
    pub cancel: Arc<AtomicBool>,
}
fn lock(state: &State) -> std::sync::MutexGuard<'_, Inner> {
    state
        .inner
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
}
impl State {
    fn close(&self) {
        let mut inner = lock(self);
        inner.closed = true;
        for owned in inner.conversations.values_mut() {
            owned.book.stop_all("restart");
        }
        for job in inner.jobs.values_mut() {
            job.cancel.store(true, Ordering::Release);
        }
        drop(inner);
        self.changed.notify_waiters();
    }
    fn announce(&self, chat: String, helper: Option<String>) {
        let _ = self.events.send(Change { chat, helper });
        self.changed.notify_waiters();
    }
}
impl Drop for Owner {
    fn drop(&mut self) {
        self.state.close();
    }
}
struct Checked(RunFuture);
impl Future for Checked {
    type Output = Result<Report>;
    fn poll(mut self: Pin<&mut Self>, cx: &mut TaskContext<'_>) -> Poll<Self::Output> {
        std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| self.0.as_mut().poll(cx)))
            .unwrap_or_else(|_| Poll::Ready(Err(anyhow::anyhow!("Helper runner panicked"))))
    }
}
async fn cancelled(cancel: &AtomicBool) {
    while !cancel.load(Ordering::Acquire) {
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
}
impl Session {
    pub fn chat(&self) -> Result<String> {
        let inner = lock(&self.state);
        Ok(inner
            .conversations
            .get(&self.conversation)
            .context("Helper conversation is gone")?
            .chat
            .clone())
    }
    pub fn title(&self) -> Result<String> {
        self.access(|helper| helper.title().unwrap_or_default().to_string())
    }
    pub fn id(&self) -> &str {
        &self.helper
    }
    fn access<T>(&self, write: impl FnOnce(&mut Helper) -> T) -> Result<T> {
        ensure!(!self.cancel.load(Ordering::Acquire), "Helper cancelled");
        let mut inner = lock(&self.state);
        ensure!(!inner.closed, "Helper runtime is closed");
        let owned = inner
            .conversations
            .get_mut(&self.conversation)
            .context("Helper conversation is gone")?;
        ensure!(
            owned.turns.get(&self.helper) == Some(&self.turn),
            "Helper run is stale"
        );
        let helper = owned.book.get_mut(&self.helper).context("Helper is gone")?;
        ensure!(helper.working(), "Helper is not working");
        Ok(write(helper))
    }
    pub fn messages(&self) -> Result<Vec<Value>> {
        self.access(|helper| helper.messages().to_vec())
    }
    pub fn append(&self, message: Value) -> Result<()> {
        self.access(|helper| helper.append_message(message))
    }
    pub fn checkpoint(&self, messages: Vec<Value>) -> Result<()> {
        self.access(|helper| helper.replace_messages(messages))
    }
    pub fn inbox(&self) -> Result<Vec<Value>> {
        self.access(Helper::drain_inbox)
    }
    pub fn observe(&self, verb: &str, what: &str, files: &[String]) -> Result<()> {
        let now = (self.state.clock)();
        self.access(|helper| {
            helper.deed(verb, what, now);
            for file in files {
                helper.changed_file(file);
            }
        })?;
        let chat = {
            let inner = lock(&self.state);
            inner
                .conversations
                .get(&self.conversation)
                .map(|owned| owned.chat.clone())
        };
        if let Some(chat) = chat {
            self.state.announce(chat, Some(self.helper.clone()));
        }
        Ok(())
    }
}
impl Runtime {
    pub fn new(runner: Runner, clock: Clock) -> Self {
        let (events, _) = broadcast::channel(64);
        Self {
            owner: Arc::new(Owner {
                state: Arc::new(State {
                    inner: Mutex::new(Inner {
                        closed: false,
                        conversations: BTreeMap::new(),
                        jobs: BTreeMap::new(),
                    }),
                    changed: Notify::new(),
                    events,
                    joining: tokio::sync::Mutex::new(()),
                    runner,
                    clock,
                }),
            }),
        }
    }
    fn state(&self) -> &Arc<State> {
        &self.owner.state
    }
    fn verify(&self, handle: &Handle) -> Result<()> {
        ensure!(
            handle
                .state
                .upgrade()
                .is_some_and(|state| Arc::ptr_eq(&state, self.state())),
            "Helper conversation belongs to another runtime"
        );
        Ok(())
    }
    pub fn conversation(&self, chat: impl Into<String>, stored: &[Value]) -> Result<Handle> {
        let chat = chat.into();
        ensure!(
            !chat.is_empty() && chat.len() <= 1024,
            "Helper conversation identity is invalid"
        );
        let book = Conversation::restore(stored, (self.state().clock)())?;
        let id = Uuid::new_v4();
        let mut inner = lock(self.state());
        ensure!(!inner.closed, "Helper runtime is closed");
        ensure!(
            !inner.conversations.values().any(|owned| owned.chat == chat),
            "Helper conversation is already registered"
        );
        inner.conversations.insert(
            id,
            Owned {
                chat: chat.clone(),
                book,
                turns: BTreeMap::new(),
                pulse: 0,
                message: 0,
                runner: None,
            },
        );
        Ok(Handle {
            state: Arc::downgrade(self.state()),
            id,
            chat,
        })
    }
    pub fn subscribe(&self) -> broadcast::Receiver<Change> {
        self.state().events.subscribe()
    }
    /// App-only factory for subsequent launches. Running jobs retain theirs.
    pub fn set_runner(&self, handle: &Handle, runner: Runner) -> Result<()> {
        self.verify(handle)?;
        let mut inner = lock(self.state());
        ensure!(!inner.closed, "Helper runtime is closed");
        inner
            .conversations
            .get_mut(&handle.id)
            .context("Helper conversation is gone")?
            .runner = Some(runner);
        Ok(())
    }
    pub fn task_count(&self) -> usize {
        lock(self.state()).jobs.len()
    }
    pub fn stored(&self, handle: &Handle) -> Result<Vec<Value>> {
        self.verify(handle)?;
        let inner = lock(self.state());
        Ok(inner
            .conversations
            .get(&handle.id)
            .context("Helper conversation is gone")?
            .book
            .stored())
    }
    fn launch(&self, inner: &mut Inner, handle: &Handle, helper: String) -> Result<()> {
        ensure!(!inner.closed, "Helper runtime is closed");
        let turn = Uuid::new_v4();
        let cancel = Arc::new(AtomicBool::new(false));
        inner
            .conversations
            .get_mut(&handle.id)
            .context("Helper conversation is gone")?
            .turns
            .insert(helper.clone(), turn);
        let session = Session {
            state: self.state().clone(),
            conversation: handle.id,
            helper: helper.clone(),
            turn,
            cancel: cancel.clone(),
        };
        let state = self.state().clone();
        let runner = inner
            .conversations
            .get(&handle.id)
            .and_then(|owned| owned.runner.clone())
            .unwrap_or_else(|| state.runner.clone());
        let chat = handle.chat.clone();
        let job_helper = helper.clone();
        let job_cancel = cancel.clone();
        let conversation = handle.id;
        let work=commands::runtime().spawn(async move {
            let result=if job_cancel.load(Ordering::Acquire){Err(anyhow::anyhow!("Helper cancelled"))}else{
                let future=std::panic::catch_unwind(std::panic::AssertUnwindSafe(||runner(session)));
                match future {Ok(future)=>tokio::select!{biased;_=cancelled(&job_cancel)=>Err(anyhow::anyhow!("Helper cancelled")),result=Checked(future)=>result},Err(_)=>Err(anyhow::anyhow!("Helper runner panicked"))}
            };
            let now=(state.clock)();let mut inner=lock(&state);
            if let Some(owned)=inner.conversations.get_mut(&conversation)
                && owned.turns.get(&job_helper)==Some(&turn) {
                owned.turns.remove(&job_helper);
                if let Some(helper)=owned.book.get_mut(&job_helper){
                    if job_cancel.load(Ordering::Acquire){helper.finish(Finish::Stopped,None,None,now);}
                    else {match result{Ok(report)=>helper.finish(Finish::Done,report.final_text.as_deref(),None,now),Err(error)=>helper.finish(Finish::Failed,None,Some(&error.to_string()),now)}}
                }
                owned.pulse=owned.pulse.wrapping_add(1);
            }
            drop(inner);state.announce(chat,Some(job_helper));
        });
        inner.jobs.insert(
            turn,
            Job {
                conversation: handle.id,
                helper,
                cancel,
                handle: work,
            },
        );
        Ok(())
    }
    pub async fn execute(
        &self,
        handle: &Handle,
        name: &str,
        args: &Value,
        parent_cancel: &AtomicBool,
    ) -> Result<String> {
        self.verify(handle)?;
        self.reap().await?;
        if name == "wait_agent" {
            return self.wait(handle, args, parent_cancel).await;
        }
        if parent_cancel.load(Ordering::Acquire) {
            return Ok(SOURCE["tool_notes"]["cancelled"]
                .as_str()
                .context("Source cancellation note")?
                .into());
        }
        let now = (self.state().clock)();
        let mut inner = lock(self.state());
        ensure!(!inner.closed, "Helper runtime is closed");
        let owned = inner
            .conversations
            .get_mut(&handle.id)
            .context("Helper conversation is gone")?;
        let action = match name {
            "spawn_agent" => owned.book.spawn(args, now)?,
            "send_message" => owned.book.message(args, now),
            "interrupt_agent" => owned.book.interrupt(args),
            "list_agents" => Action {
                reply: owned.book.list(now),
                ..Default::default()
            },
            _ => anyhow::bail!("Unknown helper tool {name}"),
        };
        if let Some(helper) = &action.interrupt {
            for job in inner.jobs.values() {
                if job.conversation == handle.id && &job.helper == helper {
                    job.cancel.store(true, Ordering::Release);
                }
            }
        }
        if let Some(helper) = action.launch {
            self.launch(&mut inner, handle, helper)?;
        }
        drop(inner);
        self.state().announce(handle.chat.clone(), None);
        Ok(action.reply)
    }
    async fn wait(
        &self,
        handle: &Handle,
        args: &Value,
        parent_cancel: &AtomicBool,
    ) -> Result<String> {
        let seconds = super::state::wait_seconds(args.get("timeout_seconds"));
        let deadline = tokio::time::Instant::now() + Duration::from_secs_f64(seconds);
        let (pulse, message) = {
            let inner = lock(self.state());
            ensure!(!inner.closed, "Helper runtime is closed");
            let owned = inner
                .conversations
                .get(&handle.id)
                .context("Helper conversation is gone")?;
            if !owned.book.unread() && owned.book.working() == 0 {
                return Ok(if owned.book.helpers().is_empty() {
                    "You have no helpers."
                } else {
                    "All your helpers have finished and you have read their reports."
                }
                .into());
            }
            (owned.pulse, owned.message)
        };
        let mut timed = false;
        loop {
            let changed = self.state().changed.notified();
            tokio::pin!(changed);
            changed.as_mut().enable();
            {
                let mut inner = lock(self.state());
                ensure!(!inner.closed, "Helper runtime is closed");
                let owned = inner
                    .conversations
                    .get_mut(&handle.id)
                    .context("Helper conversation is gone")?;
                if parent_cancel.load(Ordering::Acquire) {
                    return Ok(SOURCE["tool_notes"]["cancelled"]
                        .as_str()
                        .context("Source cancellation note")?
                        .into());
                }
                if owned.book.unread() || owned.pulse != pulse || owned.message != message || timed
                {
                    let mut out = vec![];
                    for helper in owned
                        .book
                        .helpers
                        .iter_mut()
                        .filter(|helper| helper.unread())
                    {
                        out.push(helper.report()?);
                    }
                    let still = owned
                        .book
                        .helpers()
                        .iter()
                        .filter(|helper| helper.working())
                        .map(|helper| helper.line((self.state().clock)()))
                        .collect::<Vec<_>>();
                    if !still.is_empty() {
                        out.push(format!("Still at work:\n{}", still.join("\n")));
                    }
                    if owned.message != message {
                        out.push(
                            SOURCE["tool_notes"]["message"]
                                .as_str()
                                .context("Source message note")?
                                .into(),
                        );
                    } else if timed && out.is_empty() {
                        out.push(format!("No helper finished in {} s.", seconds.round()));
                    }
                    return Ok(out.join("\n\n"));
                }
            }
            tokio::select! {_=changed=>{},_=tokio::time::sleep_until(deadline)=>timed=true,_=cancelled(parent_cancel)=>{}}
        }
    }
    pub fn tell(&self, handle: &Handle, id: &str, text: &str) -> Result<bool> {
        self.verify(handle)?;
        let mut inner = lock(self.state());
        ensure!(!inner.closed, "Helper runtime is closed");
        let owned = inner
            .conversations
            .get_mut(&handle.id)
            .context("Helper conversation is gone")?;
        let told = owned.book.tell(id, text);
        drop(inner);
        if told {
            self.state().announce(handle.chat.clone(), Some(id.into()));
        }
        Ok(told)
    }
    fn stop_origin(by: &str) -> Result<()> {
        ensure!(
            ["user", "agent", "restart"].contains(&by),
            "Invalid helper stop origin"
        );
        Ok(())
    }
    /// Stop one helper with an explicit app-owned origin (`user` or `agent`).
    pub fn stop_helper(&self, handle: &Handle, id: &str, by: &str) -> Result<bool> {
        self.verify(handle)?;
        Self::stop_origin(by)?;
        let mut inner = lock(self.state());
        ensure!(!inner.closed, "Helper runtime is closed");
        let stopped = inner
            .conversations
            .get_mut(&handle.id)
            .context("Helper conversation is gone")?
            .book
            .get_mut(id)
            .map(|helper| helper.stop_by(by))
            .unwrap_or(false);
        let cancelled = if stopped {
            detach_jobs(&mut inner, |job| {
                job.conversation == handle.id && job.helper == id
            })
        } else {
            BTreeMap::new()
        };
        drop(inner);
        self.reap_detached(cancelled);
        if stopped {
            self.state().announce(handle.chat.clone(), Some(id.into()));
        }
        Ok(stopped)
    }
    pub fn stop_all(&self, handle: &Handle, by: &str) -> Result<()> {
        self.verify(handle)?;
        Self::stop_origin(by)?;
        let mut inner = lock(self.state());
        let owned = inner
            .conversations
            .get_mut(&handle.id)
            .context("Helper conversation is gone")?;
        owned.book.stop_all(by);
        let cancelled = detach_jobs(&mut inner, |job| job.conversation == handle.id);
        drop(inner);
        self.reap_detached(cancelled);
        self.state().announce(handle.chat.clone(), None);
        Ok(())
    }
    pub fn revoke(&self, handle: &Handle) -> Result<()> {
        self.verify(handle)?;
        let mut inner = lock(self.state());
        inner.conversations.remove(&handle.id);
        let cancelled = detach_jobs(&mut inner, |job| job.conversation == handle.id);
        drop(inner);
        self.reap_detached(cancelled);
        self.state().announce(handle.chat.clone(), None);
        Ok(())
    }
    fn reap_detached(&self, jobs: BTreeMap<Uuid, Job>) {
        if jobs.is_empty() {
            return;
        }
        let runtime = self.clone();
        commands::runtime().spawn(async move {
            let _ = runtime.join(jobs).await;
        });
    }
    pub fn release_wait(&self, handle: &Handle) -> Result<()> {
        self.verify(handle)?;
        let mut inner = lock(self.state());
        let owned = inner
            .conversations
            .get_mut(&handle.id)
            .context("Helper conversation is gone")?;
        owned.message = owned.message.wrapping_add(1);
        drop(inner);
        self.state().announce(handle.chat.clone(), None);
        Ok(())
    }
    pub fn news(&self, handle: &Handle) -> Result<String> {
        self.verify(handle)?;
        let mut inner = lock(self.state());
        inner
            .conversations
            .get_mut(&handle.id)
            .context("Helper conversation is gone")?
            .book
            .news((self.state().clock)())
    }
    pub fn wake_ready(&self, handle: &Handle, guard: super::state::WakeGuard) -> Result<bool> {
        self.verify(handle)?;
        let inner = lock(self.state());
        ensure!(!inner.closed, "Helper runtime is closed");
        Ok(inner
            .conversations
            .get(&handle.id)
            .context("Helper conversation is gone")?
            .book
            .wake_ready(guard))
    }
    pub fn new_user(&self, handle: &Handle) -> Result<()> {
        self.verify(handle)?;
        let mut inner = lock(self.state());
        inner
            .conversations
            .get_mut(&handle.id)
            .context("Helper conversation is gone")?
            .book
            .new_user();
        Ok(())
    }
    pub fn end_turn(&self, handle: &Handle) -> Result<()> {
        self.verify(handle)?;
        let mut inner = lock(self.state());
        inner
            .conversations
            .get_mut(&handle.id)
            .context("Helper conversation is gone")?
            .book
            .end_turn();
        Ok(())
    }
    pub fn close(&self) {
        self.state().close();
    }
    /// Must run off the UI thread. Joins outside shared state locks.
    pub async fn shutdown(&self) -> Result<()> {
        self.close();
        let _joining = self.state().joining.lock().await;
        let jobs = {
            let mut inner = lock(self.state());
            ensure!(
                !inner
                    .jobs
                    .values()
                    .any(|job| Some(job.handle.id()) == tokio::task::try_id()),
                "Cannot join helper runtime from its own job"
            );
            std::mem::take(&mut inner.jobs)
        };
        self.join(jobs).await
    }
    pub async fn reap(&self) -> Result<()> {
        let _joining = self.state().joining.lock().await;
        let jobs = {
            let mut inner = lock(self.state());
            let keys = inner
                .jobs
                .iter()
                .filter_map(|(id, job)| job.handle.is_finished().then_some(*id))
                .collect::<Vec<_>>();
            keys.into_iter()
                .filter_map(|id| inner.jobs.remove(&id).map(|job| (id, job)))
                .collect()
        };
        self.join(jobs).await
    }
    async fn join(&self, jobs: BTreeMap<Uuid, Job>) -> Result<()> {
        let mut errors = vec![];
        for (id, job) in jobs {
            if let Err(error) = job.handle.await {
                let mut inner = lock(self.state());
                if let Some(owned) = inner.conversations.get_mut(&job.conversation)
                    && owned.turns.get(&job.helper) == Some(&id)
                {
                    owned.turns.remove(&job.helper);
                    if let Some(helper) = owned.book.get_mut(&job.helper) {
                        helper.finish(
                            if job.cancel.load(Ordering::Acquire) {
                                Finish::Stopped
                            } else {
                                Finish::Failed
                            },
                            None,
                            Some("Helper worker panicked"),
                            (self.state().clock)(),
                        );
                    }
                    owned.pulse = owned.pulse.wrapping_add(1);
                }
                errors.push(error.to_string());
            }
        }
        self.state().changed.notify_waiters();
        ensure!(errors.is_empty(), "Join helper jobs: {}", errors.join("; "));
        Ok(())
    }
    /// Existing non-UI model/quit workers only; never call inside Tokio or GPUI.
    pub fn shutdown_blocking(&self) -> Result<()> {
        commands::runtime().block_on(self.shutdown())
    }
    pub fn execute_blocking(
        &self,
        handle: &Handle,
        name: &str,
        args: &Value,
        parent_cancel: &AtomicBool,
    ) -> Result<String> {
        commands::runtime().block_on(self.execute(handle, name, args, parent_cancel))
    }
}
/// Agent-loop binding: the app-owned runtime and the active chat's conversation handle.
#[derive(Clone)]
pub struct Tools {
    runtime: Runtime,
    handle: Handle,
}
impl Tools {
    pub fn new(runtime: Runtime, handle: Handle) -> Self {
        Self { runtime, handle }
    }
    pub fn execute_blocking(
        &self,
        name: &str,
        args: &Value,
        parent_cancel: &AtomicBool,
    ) -> Result<String> {
        self.runtime
            .execute_blocking(&self.handle, name, args, parent_cancel)
    }
    /// Take the note of all helper reports that finished since the last read.
    pub fn take_news(&self) -> Result<String> {
        self.runtime.news(&self.handle)
    }
    pub fn end_turn(&self) -> Result<()> {
        self.runtime.end_turn(&self.handle)
    }
    pub fn wake_ready(&self, guard: super::state::WakeGuard) -> Result<bool> {
        self.runtime.wake_ready(&self.handle, guard)
    }
}
