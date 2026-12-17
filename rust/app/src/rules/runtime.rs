//! Application-owned Rules effects. The only host is private and selection-backed.
use crate::{
    commands::{self, Commands},
    js_value::{string, truthy},
    rules::{
        self, ActionContext, ActionHost, Fired, HookContext, RuleOrigin, RulesService,
        SelectedRule,
        handlers::{Handlers, Options},
    },
    rules_store::RulesStore,
    tools,
};
use anyhow::{Result, ensure};
use serde_json::Value;
use std::{
    collections::{BTreeMap, VecDeque},
    future::Future,
    path::PathBuf,
    pin::Pin,
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering},
    },
    time::{Duration, Instant},
};
use tokio::{sync::oneshot, task::JoinHandle};

pub type EffectFuture = Pin<Box<dyn Future<Output = Result<Value>> + Send + 'static>>;
/// Callback futures own their effects and must stop/reap work when dropped.
pub type Prompt = Arc<dyn Fn(PromptRequest) -> EffectFuture + Send + Sync>;
pub type Notifier = Arc<dyn Fn(Notice) -> Result<()> + Send + Sync>;
pub struct PromptRequest {
    pub messages: Vec<Value>,
    pub action: Value,
    pub cancel: Arc<AtomicBool>,
    pub deadline: Instant,
    pub chat: String,
}
pub struct Notice {
    pub key: String,
    pub title: Value,
    pub text: Value,
}
pub struct EventContext<'a> {
    pub hook: HookContext<'a>,
    pub lang: &'a str,
    pub cancel: Arc<AtomicBool>,
    pub eligible: bool,
    pub prompt: Option<Prompt>,
}
impl Default for EventContext<'_> {
    fn default() -> Self {
        Self {
            hook: HookContext::default(),
            lang: "en",
            cancel: Arc::new(AtomicBool::new(false)),
            eligible: false,
            prompt: None,
        }
    }
}
#[derive(Clone)]
pub struct RulesRuntime {
    inner: Arc<Inner>,
}
struct Inner {
    home: PathBuf,
    private: PathBuf,
    service: RulesService,
    handlers: Handlers,
    notify: Option<Notifier>,
    state: Mutex<State>,
    diagnostics: Mutex<VecDeque<String>>,
    joining: tokio::sync::Mutex<()>,
    event_joining: tokio::sync::Mutex<()>,
}
#[derive(Default)]
struct State {
    closed: bool,
    jobs: BTreeMap<uuid::Uuid, Job>,
    events: BTreeMap<uuid::Uuid, Job>,
}
struct Job {
    cancel: Arc<AtomicBool>,
    handle: JoinHandle<()>,
}
struct Joining<'a> {
    inner: &'a Inner,
    jobs: BTreeMap<uuid::Uuid, Job>,
    events: bool,
}
impl Joining<'_> {
    async fn finish(mut self) -> usize {
        let count = self.jobs.len();
        while let Some(id) = self.jobs.keys().next().copied() {
            if let Err(error) = (&mut self.jobs.get_mut(&id).unwrap().handle).await {
                self.inner.diagnostic(error);
            }
            self.jobs.remove(&id);
        }
        count
    }
}
impl Drop for Joining<'_> {
    fn drop(&mut self) {
        let mut state = self
            .inner
            .state
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if self.events {
            state.events.append(&mut self.jobs);
        } else {
            state.jobs.append(&mut self.jobs);
        }
    }
}
struct Waiter {
    cancel: Arc<AtomicBool>,
    receiver: oneshot::Receiver<Result<Value>>,
    cancel_on_drop: bool,
}
impl Drop for Waiter {
    fn drop(&mut self) {
        if self.cancel_on_drop {
            self.cancel.store(true, Ordering::Release);
        }
    }
}
impl Waiter {
    async fn wait(mut self) -> Result<Value> {
        (&mut self.receiver)
            .await
            .map_err(|_| anyhow::anyhow!("Rule effect task ended without a result"))?
    }
}
impl Inner {
    fn diagnostic(&self, error: impl ToString) {
        let mut list = self
            .diagnostics
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if list.len() == 64 {
            list.pop_front();
        }
        list.push_back(error.to_string().chars().take(4096).collect());
    }
    fn admit(
        self: &Arc<Self>,
        work: impl FnOnce(Arc<AtomicBool>) -> EffectFuture,
    ) -> Result<Waiter> {
        let mut state = self
            .state
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        ensure!(!state.closed, "Rules runtime is shutting down");
        ensure!(
            state.jobs.len() + state.events.len() < 1024,
            "Rules runtime has 1024 retained tasks; wait for completion before starting more"
        );
        let id = loop {
            let id = uuid::Uuid::new_v4();
            if !state.jobs.contains_key(&id) && !state.events.contains_key(&id) {
                break id;
            }
        };
        let cancel = Arc::new(AtomicBool::new(false));
        let future = work(cancel.clone());
        let (tx, receiver) = oneshot::channel();
        let handle = commands::runtime().spawn(async move {
            let result = future.await;
            let _ = tx.send(result);
        });
        state.jobs.insert(
            id,
            Job {
                cancel: cancel.clone(),
                handle,
            },
        );
        Ok(Waiter {
            cancel,
            receiver,
            cancel_on_drop: true,
        })
    }
    fn admission(&self) -> Result<()> {
        ensure!(
            !self
                .state
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .closed,
            "Rules runtime is shutting down"
        );
        Ok(())
    }
}
impl RulesRuntime {
    pub fn new(home: PathBuf, private: PathBuf, notify: Option<Notifier>) -> Result<Self> {
        let service = RulesService::new(RulesStore::new(home.clone(), private.clone())?);
        let handlers = Handlers::new(home.clone(), private.clone())?;
        Ok(Self::components(home, private, service, handlers, notify))
    }
    pub fn with_environment(
        home: PathBuf,
        private: PathBuf,
        env: BTreeMap<String, String>,
        commands: Commands,
        notify: Option<Notifier>,
    ) -> Result<Self> {
        let service = RulesService::new(RulesStore::new(home.clone(), private.clone())?);
        let handlers = Handlers::with_environment(home.clone(), private.clone(), env, commands)?;
        Ok(Self::components(home, private, service, handlers, notify))
    }
    fn components(
        home: PathBuf,
        private: PathBuf,
        service: RulesService,
        handlers: Handlers,
        notify: Option<Notifier>,
    ) -> Self {
        Self {
            inner: Arc::new(Inner {
                home,
                private,
                service,
                handlers,
                notify,
                state: Mutex::new(State::default()),
                diagnostics: Mutex::new(VecDeque::new()),
                joining: tokio::sync::Mutex::new(()),
                event_joining: tokio::sync::Mutex::new(()),
            }),
        }
    }
    pub fn service(&self) -> &RulesService {
        &self.inner.service
    }
    pub fn diagnostics(&self) -> Vec<String> {
        self.inner
            .diagnostics
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .iter()
            .cloned()
            .collect()
    }
    pub fn task_count(&self) -> usize {
        let state = self
            .inner
            .state
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        state.jobs.len() + state.events.len()
    }
    /// Synchronous admission barrier. Call before scheduling asynchronous shutdown.
    pub fn begin_shutdown(&self) {
        let mut state = self
            .inner
            .state
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        state.closed = true;
        for job in state.jobs.values().chain(state.events.values()) {
            job.cancel.store(true, Ordering::Release);
        }
    }
    pub async fn reap_finished(&self) -> Result<usize> {
        let _joining = self.inner.joining.lock().await;
        let jobs = {
            let mut state = self
                .inner
                .state
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            let ids = state
                .jobs
                .iter()
                .filter(|(_, job)| job.handle.is_finished())
                .map(|(id, _)| *id)
                .collect::<Vec<_>>();
            ids.into_iter()
                .map(|id| (id, state.jobs.remove(&id).unwrap()))
                .collect::<BTreeMap<_, _>>()
        };
        Ok(Joining {
            inner: &self.inner,
            jobs,
            events: false,
        }
        .finish()
        .await)
    }
    pub async fn reap_events_finished(&self) -> Result<usize> {
        let _joining = self.inner.event_joining.lock().await;
        let jobs = {
            let mut state = self
                .inner
                .state
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            let ids = state
                .events
                .iter()
                .filter(|(_, job)| job.handle.is_finished())
                .map(|(id, _)| *id)
                .collect::<Vec<_>>();
            ids.into_iter()
                .map(|id| (id, state.events.remove(&id).unwrap()))
                .collect()
        };
        Ok(Joining {
            inner: &self.inner,
            jobs,
            events: true,
        }
        .finish()
        .await)
    }
    /// Closes admission at call time, even before the returned future is polled.
    pub fn shutdown(&self) -> impl Future<Output = ()> + '_ {
        self.begin_shutdown();
        async move {
            // Events may await effect cleanup. Never hold the effect join lock
            // while waiting for those events to finish.
            let _events = self.inner.event_joining.lock().await;
            let events = std::mem::take(
                &mut self
                    .inner
                    .state
                    .lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner)
                    .events,
            );
            Joining {
                inner: &self.inner,
                jobs: events,
                events: true,
            }
            .finish()
            .await;
            let _joining = self.inner.joining.lock().await;
            let jobs = std::mem::take(
                &mut self
                    .inner
                    .state
                    .lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner)
                    .jobs,
            );
            Joining {
                inner: &self.inner,
                jobs,
                events: false,
            }
            .finish()
            .await;
            self.inner.handlers.shutdown().await;
        }
    }
    /// Off-UI workers only. Calling from a Tokio runtime is rejected, not nested.
    pub fn fire_blocking(
        &self,
        event: &str,
        facts: &Value,
        context: EventContext<'_>,
    ) -> Result<Option<Fired>> {
        ensure!(
            tokio::runtime::Handle::try_current().is_err(),
            "Blocking Rules calls require an off-UI worker outside Tokio"
        );
        commands::runtime().block_on(self.fire(event, facts, context))
    }
    /// Off-UI workers only; admission closes synchronously before waiting/reaping.
    pub fn shutdown_blocking(&self) -> Result<()> {
        self.begin_shutdown();
        ensure!(
            tokio::runtime::Handle::try_current().is_err(),
            "Blocking Rules shutdown requires an off-UI worker outside Tokio"
        );
        commands::runtime().block_on(self.shutdown());
        Ok(())
    }
    /// Application-owned authoring work, not authorization derived from JSON.
    /// The callback future must own/reap its work on Drop and enforce its own
    /// deadline. Do not call fire/work/reap/shutdown recursively from the job.
    pub async fn work(
        &self,
        external: Arc<AtomicBool>,
        work: impl FnOnce(Arc<AtomicBool>) -> EffectFuture + Send + 'static,
    ) -> Result<Value> {
        self.inner.admission()?;
        ensure!(!external.load(Ordering::Acquire), "Rule work cancelled");
        self.reap_finished().await?;
        let watched = external.clone();
        let waiter=self.inner.admit(move |cancel| {
            Box::pin(async move {
                ensure!(!cancel.load(Ordering::Acquire) && !watched.load(Ordering::Acquire),"Rule work cancelled");
                let future=work(cancel.clone());
                let mut pending=PendingPrompt {future,cancel:cancel.clone()};
                let mut tick=tokio::time::interval(Duration::from_millis(20));
                loop {
                    tokio::select! {
                        result=&mut pending=>{
                            ensure!(!cancel.load(Ordering::Acquire) && !watched.load(Ordering::Acquire),"Rule work cancelled");
                            return result;
                        },
                        _=tick.tick()=>{
                            if watched.load(Ordering::Acquire){cancel.store(true,Ordering::Release);}
                            ensure!(!cancel.load(Ordering::Acquire),"Rule work cancelled");
                        }
                    }
                }
            })
        })?;
        let result = waiter.wait().await;
        self.reap_finished().await?;
        self.inner.admission()?;
        ensure!(!external.load(Ordering::Acquire), "Rule work cancelled");
        result
    }
    /// Off-UI workers only, outside Tokio. See `work`'s ownership contract.
    pub fn work_blocking(
        &self,
        cancel: Arc<AtomicBool>,
        work: impl FnOnce(Arc<AtomicBool>) -> EffectFuture + Send + 'static,
    ) -> Result<Value> {
        ensure!(
            tokio::runtime::Handle::try_current().is_err(),
            "Blocking Rules work requires an off-UI worker outside Tokio"
        );
        commands::runtime().block_on(self.work(cancel, work))
    }
    pub async fn fire(
        &self,
        event: &str,
        facts: &Value,
        context: EventContext<'_>,
    ) -> Result<Option<Fired>> {
        self.fire_inner(event, facts, context, true).await
    }
    async fn fire_inner(
        &self,
        event: &str,
        facts: &Value,
        context: EventContext<'_>,
        reap_events: bool,
    ) -> Result<Option<Fired>> {
        self.inner.admission()?;
        if !context.eligible {
            return Ok(None);
        }
        if reap_events {
            self.reap_events_finished().await?;
        }
        ensure!(
            !context.cancel.load(Ordering::Acquire),
            "Rule execution cancelled"
        );
        let cwd = if context.hook.cwd.is_empty() {
            None
        } else {
            let path = PathBuf::from(context.hook.cwd);
            ensure!(path.is_absolute(), "Rule cwd must be absolute");
            Some(path)
        };
        let actual = cwd.as_deref().unwrap_or(&self.inner.home);
        ensure!(
            !tools::physical(&tools::lexical(actual))?
                .starts_with(tools::physical(&self.inner.private)?),
            "Application data is private and cannot run rules"
        );
        self.reap_finished().await?;
        let selected = self.service().all(cwd.as_deref())?;
        // Only this service can provide the grant. Scope/from/approved JSON is irrelevant.
        for rule in &selected {
            match rule.origin() {
                RuleOrigin::User { file } => ensure!(
                    file == &self.service().store().file(),
                    "Rule user origin belongs to another service"
                ),
                RuleOrigin::Project {
                    folder,
                    file,
                    digest,
                } => {
                    ensure!(
                        cwd.as_ref() == Some(folder),
                        "Rule project origin belongs to another event"
                    );
                    ensure!(
                        tools::lexical(file)
                            == tools::lexical(folder).join(".openghost/rules.json")
                            && digest.len() == 64,
                        "Invalid project selection proof"
                    );
                }
            }
        }
        let grant = Arc::new(selected);
        let host = Host {
            inner: self.inner.clone(),
            grant: grant.clone(),
            cwd,
            chat: context.hook.chat.into(),
            turn: context.cancel.clone(),
            prompt: context.prompt,
        };
        let result = rules::fire(
            &host,
            &grant,
            event,
            facts,
            ActionContext {
                hook: context.hook,
                lang: context.lang,
                cancel: &context.cancel,
            },
        )
        .await;
        self.reap_finished().await?;
        if reap_events {
            self.reap_events_finished().await?;
        }
        self.inner.admission()?;
        result
    }
    /// Source's non-awaited events (PostCompact) remain app-owned. This copies
    /// borrowed context before returning; it never borrows a turn/UI stack.
    pub fn start_event(&self, event: &str, facts: &Value, context: EventContext<'_>) -> Result<()> {
        self.start_event_with(event, facts, context, |_| {})
    }
    /// Observe an app-owned event. The observer must be nonblocking (channel
    /// send/try_send only), start no untracked work and never join this runtime.
    pub fn start_event_with(
        &self,
        event: &str,
        facts: &Value,
        context: EventContext<'_>,
        observed: impl FnOnce(Result<Option<Fired>>) + Send + 'static,
    ) -> Result<()> {
        self.inner.admission()?;
        if !context.eligible {
            return Ok(());
        }
        let owned = OwnedContext {
            chat: context.hook.chat.into(),
            cwd: context.hook.cwd.into(),
            mode: context.hook.mode,
            effort: context.hook.effort.cloned(),
            agent: context.hook.agent.cloned(),
            lang: context.lang.into(),
            cancel: context.cancel,
            eligible: context.eligible,
            prompt: context.prompt,
        };
        let mut state = self
            .inner
            .state
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        ensure!(!state.closed, "Rules runtime is shutting down");
        ensure!(
            state.jobs.len() + state.events.len() < 1024,
            "Rules runtime has 1024 retained tasks; wait for completion before starting more"
        );
        let id = loop {
            let id = uuid::Uuid::new_v4();
            if !state.jobs.contains_key(&id) && !state.events.contains_key(&id) {
                break id;
            }
        };
        let runtime = self.clone();
        let event = event.to_owned();
        let facts = facts.clone();
        let cancel = owned.cancel.clone();
        let handle = commands::runtime().spawn(async move {
            let context = owned.borrowed();
            let result = runtime.fire_inner(&event, &facts, context, false).await;
            if let Err(error) = &result {
                runtime.inner.diagnostic(error);
            }
            observed(result);
        });
        state.events.insert(id, Job { cancel, handle });
        Ok(())
    }
}
struct OwnedContext {
    chat: String,
    cwd: String,
    mode: crate::permissions::Mode,
    effort: Option<Value>,
    agent: Option<Value>,
    lang: String,
    cancel: Arc<AtomicBool>,
    eligible: bool,
    prompt: Option<Prompt>,
}
impl OwnedContext {
    fn borrowed(&self) -> EventContext<'_> {
        EventContext {
            hook: HookContext {
                chat: &self.chat,
                cwd: &self.cwd,
                mode: self.mode,
                effort: self.effort.as_ref(),
                agent: self.agent.as_ref(),
            },
            lang: &self.lang,
            cancel: self.cancel.clone(),
            eligible: self.eligible,
            prompt: self.prompt.clone(),
        }
    }
}

struct Host {
    inner: Arc<Inner>,
    grant: Arc<Vec<SelectedRule>>,
    cwd: Option<PathBuf>,
    chat: String,
    turn: Arc<AtomicBool>,
    prompt: Option<Prompt>,
}
impl Host {
    fn proof(&self) -> Result<()> {
        self.inner.admission()?;
        ensure!(!self.grant.is_empty(), "No selected rule grant");
        Ok(())
    }
    fn handler(
        &self,
        handler: Value,
        input: Value,
        effort: Option<Value>,
        watch_turn: bool,
    ) -> Result<Waiter> {
        self.proof()?;
        let inner = self.inner.clone();
        let cwd = self.cwd.clone();
        let external = watch_turn.then(|| self.turn.clone());
        let grant = self.grant.clone();
        self.inner.admit(move |cancel| {
            Box::pin(async move {
                let _grant = grant;
                let mut env = BTreeMap::new();
                if let Some(effort) = effort.filter(truthy) {
                    env.insert("CLAUDE_EFFORT".into(), string(&effort));
                }
                let id = format!("rule-{}", uuid::Uuid::new_v4());
                let run = inner.handlers.run(
                    &id,
                    &handler,
                    &input,
                    Options {
                        cwd,
                        env,
                        approved: true,
                    },
                    &cancel,
                );
                track(run, &cancel, external.as_deref()).await
            })
        })
    }
}
impl ActionHost for Host {
    async fn run(&self, handler: Value, input: Value, effort: Option<Value>) -> Result<Value> {
        self.handler(handler, input, effort, true)?.wait().await
    }
    fn start_owned(&self, handler: Value, input: Value) -> Result<()> {
        let mut waiter = self.handler(handler, input, None, false)?;
        // The retained application task owns async lifetime; no turn waiter does.
        waiter.cancel_on_drop = false;
        Ok(())
    }
    async fn ask(&self, messages: Vec<Value>, action: &Value) -> Result<Value> {
        self.proof()?;
        let prompt = self
            .prompt
            .clone()
            .ok_or_else(|| anyhow::anyhow!("no model to ask"))?;
        let action = action.clone();
        let chat = self.chat.clone();
        let turn = self.turn.clone();
        let grant = self.grant.clone();
        let waiter = self.inner.admit(move |cancel| {
            Box::pin(async move {
                let _grant = grant;
                ensure!(!cancel.load(Ordering::Acquire) && !turn.load(Ordering::Acquire), "Rule prompt cancelled");
                let mut timed = action.clone();
                if !timed.get("timeout").is_some_and(truthy) {
                    timed["timeout"] = serde_json::json!(30);
                }
                let deadline = Instant::now() + Duration::from_secs_f64(rules::handlers::timeout(&timed));
                let future = prompt(PromptRequest {messages, action, cancel: cancel.clone(), deadline, chat});
                let pending = PendingPrompt {future, cancel: cancel.clone()};
                tokio::pin!(pending);
                let until = tokio::time::sleep_until(tokio::time::Instant::from_std(deadline));
                tokio::pin!(until);
                let mut tick = tokio::time::interval(Duration::from_millis(20));
                loop {
                    tokio::select! {
                        result = &mut pending => {
                            ensure!(!cancel.load(Ordering::Acquire) && !turn.load(Ordering::Acquire), "Rule prompt cancelled");
                            ensure!(Instant::now() < deadline, "Rule prompt timed out");
                            return result;
                        },
                        _ = &mut until => anyhow::bail!("Rule prompt timed out"),
                        _ = tick.tick() => {
                            if turn.load(Ordering::Acquire) {cancel.store(true, Ordering::Release);}
                            ensure!(!cancel.load(Ordering::Acquire), "Rule prompt cancelled");
                        }
                    }
                }
            })
        })?;
        waiter.wait().await
    }
    fn can_ask(&self) -> bool {
        self.prompt.is_some()
    }
    fn notify(&self, rule: &Value, text: Value) -> Result<()> {
        self.proof()?;
        if let Some(notify) = &self.inner.notify {
            let id = rule.get("id").map(string).unwrap_or("undefined".into());
            notify(Notice {
                key: format!("rule:{}:{id}", self.chat),
                title: rule.get("name").cloned().unwrap_or(Value::Null),
                text,
            })?;
        }
        Ok(())
    }
    fn log(&self, line: Value) -> Result<()> {
        self.proof()?;
        if let Err(error) = self.inner.service.store().append_log(&line) {
            self.inner.diagnostic(error);
        }
        Ok(())
    }
}
async fn track<F: Future<Output = Result<Value>>>(
    future: F,
    cancel: &AtomicBool,
    external: Option<&AtomicBool>,
) -> Result<Value> {
    if external.is_some_and(|flag| flag.load(Ordering::Acquire)) {
        cancel.store(true, Ordering::Release);
    }
    tokio::pin!(future);
    let mut tick = tokio::time::interval(Duration::from_millis(20));
    loop {
        tokio::select! {result=&mut future=>return result,_=tick.tick()=>{if external.is_some_and(|flag|flag.load(Ordering::Acquire)){cancel.store(true,Ordering::Release);}}}
    }
}
struct PendingPrompt {
    future: EffectFuture,
    cancel: Arc<AtomicBool>,
}
impl Future for PendingPrompt {
    type Output = Result<Value>;
    fn poll(
        mut self: Pin<&mut Self>,
        cx: &mut std::task::Context<'_>,
    ) -> std::task::Poll<Self::Output> {
        self.future.as_mut().poll(cx)
    }
}
impl Drop for PendingPrompt {
    fn drop(&mut self) {
        self.cancel.store(true, Ordering::Release);
    }
}
