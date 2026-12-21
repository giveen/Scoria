//! Chat helper runtime binding, persistence and helper island UI.
use super::*;
use scoria::helpers::{
    runner::{self, Setup},
    runtime::{Handle, Runtime, Tools},
    store as helper_store,
};
use std::time::{Instant, SystemTime, UNIX_EPOCH};

#[derive(Clone)]
pub(super) struct Bound {
    handle: Handle,
    tools: Tools,
}

pub(super) struct HelperUi {
    pub(super) runtime: Option<Runtime>,
    chats: BTreeMap<String, Bound>,
    snapshots: BTreeMap<String, Vec<Value>>,
    open: bool,
    target: Option<String>,
    pub(super) tell: Entity<TextInput>,
    poll_started: bool,
    pub(super) background: BTreeMap<String, Entity<Scoria>>,
    wake_backoff: BTreeMap<String, Instant>,
    worker: bool,
}

fn now_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis() as u64
}

impl HelperUi {
    pub fn new(cx: &mut Context<Scoria>, placeholder: String) -> Self {
        Self {
            runtime: None,
            chats: BTreeMap::new(),
            snapshots: BTreeMap::new(),
            open: false,
            target: None,
            tell: cx.new(|cx| TextInput::new(placeholder, false, cx)),
            poll_started: false,
            background: BTreeMap::new(),
            wake_backoff: BTreeMap::new(),
            worker: false,
        }
    }
}

impl Scoria {
    fn helper_runtime(&mut self) -> Runtime {
        if let Some(runtime) = &self.helpers.runtime {
            return runtime.clone();
        }
        let runtime = Runtime::new(runner::unconfigured(), Arc::new(now_ms));
        self.helpers.runtime = Some(runtime.clone());
        runtime
    }

    pub(super) fn ensure_helper_chat(&mut self, chat: &str) -> Option<Bound> {
        if let Some(bound) = self.helpers.chats.get(chat) {
            return Some(bound.clone());
        }
        let runtime = self.helper_runtime();
        let key = self.unlocked.get(chat).map(|(key, _)| key.clone());
        let stored = match helper_store::load_with_key(&self.store, chat, key.as_ref()) {
            Ok(stored) => stored,
            Err(error) => {
                self.status = format!("Could not load helpers: {error}");
                Vec::new()
            }
        };
        let handle = match runtime.conversation(chat.to_owned(), &stored) {
            Ok(handle) => handle,
            Err(error) => {
                self.status = format!("Could not restore helpers: {error}");
                return None;
            }
        };
        let snapshot = runtime.stored(&handle).unwrap_or_default();
        let bound = Bound {
            handle: handle.clone(),
            tools: Tools::new(runtime, handle),
        };
        self.helpers.chats.insert(chat.to_owned(), bound.clone());
        self.helpers.snapshots.insert(chat.to_owned(), snapshot);
        Some(bound)
    }

    /// Bind the active chat's helper conversation to this turn's provider,
    /// workspace and permission state, and return the tools for AgentContext.
    pub(super) fn bind_helpers(
        &mut self,
        scope: &scoria::agent::AgentContext,
        config: &ProviderConfig,
        system: &str,
        completion: &providers::CompletionOptions,
        new_turn: bool,
    ) -> Option<Tools> {
        if self.read_only || self.routine_worker || self.quick.is_quick {
            return None;
        }
        let chat = self.active.clone()?;
        let bound = self.ensure_helper_chat(&chat)?;
        let runtime = self.helpers.runtime.clone()?;
        let setup = Setup {
            chat: chat.clone(),
            config: config.clone(),
            system: system.to_owned(),
            cwd: scope.cwd.clone(),
            private_root: scope.private_root.clone(),
            project: scope.project,
            permission_mode: scope.permission_mode.clone(),
            permission_grants: scope.permission_grants.clone(),
            mcp: scope.mcp.clone(),
            skills: scope.skills.clone(),
            completion: completion.clone(),
        };
        if let Err(error) = runtime.set_runner(&bound.handle, runner::runner(setup)) {
            self.status = format!("Could not start helpers: {error}");
            return None;
        }
        // Source starts a new user turn by dropping finished, reported helpers.
        // An internal wake turn keeps them so it can read their reports first.
        if new_turn {
            let _ = runtime.new_user(&bound.handle);
        }
        Some(bound.tools)
    }

    /// Cancel and forget a chat's helper conversation and its stored helper list.
    /// Used for permanent deletion: the record is removed even when it is sealed.
    pub(super) fn revoke_helpers(&mut self, chat: &str) {
        self.forget_helpers(chat);
        if !self.read_only
            && let Err(error) = helper_store::remove(&self.store, chat)
        {
            self.status = format!("Could not clear helpers: {error}");
        }
    }

    /// Drop the runtime binding and worker without deleting the stored record.
    /// Locking/relocking and switching away keep the sealed helper record for unlock.
    pub(super) fn forget_helpers(&mut self, chat: &str) {
        if let Some(runtime) = self.helpers.runtime.clone()
            && let Some(bound) = self.helpers.chats.remove(chat)
        {
            let _ = runtime.revoke(&bound.handle);
        }
        self.helpers.snapshots.remove(chat);
        self.helpers.background.remove(chat);
        self.helpers.wake_backoff.remove(chat);
    }

    /// Mark read stopped helpers as spent when a main turn ends.
    pub(super) fn finish_helper_turn(&mut self) {
        if let Some(chat) = self.active.clone() {
            self.finish_helper_turn_for(&chat);
        }
    }
    /// End-of-turn helper bookkeeping for a specific chat, including a parked turn.
    pub(super) fn finish_helper_turn_for(&mut self, chat: &str) {
        let (Some(runtime), Some(bound)) = (
            self.helpers.runtime.clone(),
            self.helpers.chats.get(chat).cloned(),
        ) else {
            return;
        };
        let _ = runtime.end_turn(&bound.handle);
    }
    /// Whether this entity is a hidden worker that wakes chats for helper reports.
    pub(super) fn in_helper_worker(&self) -> bool {
        self.helpers.worker
    }
    /// Whether this chat has a helper still at work.
    pub(super) fn helper_working(&self, chat: &str) -> bool {
        self.helpers.snapshots.get(chat).is_some_and(|helpers| {
            helpers
                .iter()
                .any(|helper| helper["state"].as_str() == Some("working"))
        })
    }
    /// Called after a parked turn finishes: close out its helper turn, refresh
    /// snapshots and let finished reports wake the chat when ready.
    pub(super) fn after_parked_turn_finished(
        &mut self,
        chat: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.finish_helper_turn_for(chat);
        self.sync_helpers(cx);
        self.maybe_wake_helpers(window, cx);
    }

    /// Start an internal main turn for this entity's active chat when finished
    /// helpers have unread reports. Returns true when the wake turn was started.
    fn wake_active_if_ready(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        if self.busy || self.read_only || self.routine_worker || self.quick.is_quick {
            return false;
        }
        let Some(chat) = self.active.clone() else {
            return false;
        };
        let Some(bound) = self.helpers.chats.get(&chat).cloned() else {
            return false;
        };
        let Some(runtime) = self.helpers.runtime.clone() else {
            return false;
        };
        let Some(chat_entry) = self.library.chats.iter().find(|entry| entry.id == chat) else {
            return false;
        };
        let ready = self.resolved_model().is_some_and(|model| {
            !matches!(model["provider"].as_str(), Some("antigravity" | "fixture"))
        });
        let agent = !self.plain_chat() && ready;
        let guard = scoria::helpers::state::WakeGuard {
            turn_active: self.busy,
            // Library chats exist even while trashed; the unlocked guard handles
            // protected chats separately, and temporary chats have no record.
            record_exists: !self.temporary && !chat_entry.temporary,
            chat_exists: true,
            unlocked: !chat_entry.extra.contains_key("lock") || self.unlocked.contains_key(&chat),
            agent,
            model_ready: ready,
        };
        if runtime.wake_ready(&bound.handle, guard).unwrap_or(false) {
            self.send_prepared_with(None, true, window, cx);
            return self.busy;
        }
        false
    }

    /// Start an internal main turn when finished helpers have unread reports.
    /// The active chat wakes in place; saved background chats wake through a
    /// short-lived background worker that shares this entity's helper runtime.
    pub(super) fn maybe_wake_helpers(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.poll_background_helpers(cx);
        if self.wake_active_if_ready(window, cx) {
            return;
        }
        if self.busy
            || self.read_only
            || self.routine_worker
            || self.quick.is_quick
            || self.helpers.worker
        {
            return;
        }
        if self
            .helpers
            .background
            .values()
            .any(|worker| worker.read(cx).busy)
            || self.split.as_ref().is_some_and(|pane| pane.read(cx).busy)
        {
            return;
        }
        let active = self.active.clone();
        let chats: Vec<String> = self
            .helpers
            .chats
            .keys()
            .filter(|chat| Some(*chat) != active.as_ref())
            .cloned()
            .collect();
        for chat in chats {
            if self.helpers.background.contains_key(&chat)
                || self.parked.contains_key(&chat)
                || self
                    .helpers
                    .wake_backoff
                    .get(&chat)
                    .is_some_and(|at| at.elapsed() < Duration::from_secs(5))
                || self.quick_busy_id(&chat, cx)
                || self.routines.chat_busy(&chat)
            {
                continue;
            }
            let Some(entry) = self.library.chats.iter().find(|entry| entry.id == chat) else {
                continue;
            };
            if entry.temporary || entry.trashed {
                continue;
            }
            if entry.extra.contains_key("lock") && !self.unlocked.contains_key(&chat) {
                continue;
            }
            let unread = self.helpers.snapshots.get(&chat).is_some_and(|helpers| {
                helpers.iter().any(|helper| {
                    helper["state"] != "working"
                        && helper["reported"] != json!(true)
                        && !matches!(helper["stoppedBy"].as_str(), Some("user" | "restart"))
                })
            });
            if !unread {
                continue;
            }
            if self.spawn_background_wake(&chat, window, cx) {
                break;
            }
        }
    }

    fn spawn_background_wake(
        &mut self,
        chat: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some(bound) = self.helpers.chats.get(chat).cloned() else {
            return false;
        };
        let Some(runtime) = self.helpers.runtime.clone() else {
            return false;
        };
        let snapshot = self
            .helpers
            .snapshots
            .get(chat)
            .cloned()
            .unwrap_or_default();
        let unlocked = self.unlocked.get(chat).cloned();
        let profile = self.profile.clone();
        let store = self.store.clone();
        let library = self.library.clone();
        let prefs = self.prefs.clone();
        let preferences_baseline = self.preferences_baseline.clone();
        let providers = self.providers.clone();
        let shared_providers = self.shared_providers.clone();
        let shared_models = self.shared_models.clone();
        let models = self.models.clone();
        let skills = self.skills.service.clone();
        let auth = self.auth.service.clone();
        let user_context = self.user_context.service.clone();
        let awake = self.awake.service.clone();
        let notifications_service = self.notifications.service.clone();
        let notifications_native = self.notifications.native.clone();
        let notifications_owner = self.notifications.owner.clone();
        let quick_registry = self.quick.registry.clone();
        let routines_service = self.routines.service.clone();
        let mcp = self.mcp.peer();
        let focused = window.focused(cx);
        let worker = cx.new(|cx| Scoria::new(profile, None, None, false, window, cx));
        let mut started = false;
        worker.update(cx, |worker, cx| {
            worker.helpers.worker = true;
            worker.is_pane = true;
            worker.store = store;
            worker.library = library;
            worker.prefs = prefs;
            worker.preferences_baseline = preferences_baseline;
            worker.providers = providers;
            worker.shared_providers = shared_providers;
            worker.shared_models = shared_models;
            worker.models = models;
            worker.skills.service = skills;
            worker.auth.service = auth;
            worker.user_context.service = user_context;
            worker.awake.service = awake;
            worker.notifications.service = notifications_service;
            worker.notifications.native = notifications_native;
            worker.notifications.owner = notifications_owner;
            worker.quick.registry = quick_registry;
            worker.routines.service = routines_service;
            worker.mcp = mcp;
            worker.helpers.runtime = Some(runtime);
            worker.helpers.chats.insert(chat.to_owned(), bound.clone());
            worker
                .helpers
                .snapshots
                .insert(chat.to_owned(), snapshot.clone());
            if let Some((key, title)) = unlocked {
                worker.unlocked.insert(chat.to_owned(), (key, title));
            }
            worker.open_chat(chat.to_owned(), window, cx);
            if worker.active.as_deref() == Some(chat) {
                started = worker.wake_active_if_ready(window, cx);
            }
        });
        if let Some(handle) = focused {
            window.focus(&handle, cx);
        }
        if started && worker.read(cx).busy {
            self.helpers.wake_backoff.remove(chat);
            self.helpers.background.insert(chat.to_owned(), worker);
            true
        } else {
            self.helpers
                .wake_backoff
                .insert(chat.to_owned(), Instant::now());
            false
        }
    }

    fn poll_background_helpers(&mut self, cx: &mut Context<Self>) {
        let done: Vec<String> = self
            .helpers
            .background
            .iter()
            .filter(|(_, worker)| !worker.read(cx).busy)
            .map(|(chat, _)| chat.clone())
            .collect();
        if done.is_empty() {
            return;
        }
        for chat in &done {
            self.helpers.background.remove(chat);
        }
        self.sync_helpers(cx);
        if !self.busy
            && !self.split.as_ref().is_some_and(|pane| pane.read(cx).busy)
            && !self.protection_changing.load(Ordering::Acquire)
            && let Ok(library) = Library::load(&self.store)
        {
            self.library = library;
        }
        cx.notify();
    }

    pub(super) fn start_helper_poll(&mut self, cx: &mut Context<Self>) {
        if self.helpers.poll_started {
            return;
        }
        self.helpers.poll_started = true;
        cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor()
                    .timer(Duration::from_millis(250))
                    .await;
                if this
                    .update_in(cx, |this, window, cx| {
                        this.sync_helpers(cx);
                        this.maybe_wake_helpers(window, cx);
                    })
                    .is_err()
                {
                    break;
                }
            }
        })
        .detach();
    }

    /// Copy runtime snapshots into UI state and persist changed helpers.
    pub(super) fn sync_helpers(&mut self, cx: &mut Context<Self>) {
        let Some(runtime) = self.helpers.runtime.clone() else {
            return;
        };
        let chats: Vec<(String, Handle)> = self
            .helpers
            .chats
            .iter()
            .map(|(chat, bound)| (chat.clone(), bound.handle.clone()))
            .collect();
        let mut changed = false;
        for (chat, handle) in chats {
            let Ok(stored) = runtime.stored(&handle) else {
                continue;
            };
            if self.helpers.snapshots.get(&chat) == Some(&stored) {
                continue;
            }
            let temporary = self
                .library
                .chats
                .iter()
                .find(|entry| entry.id == chat)
                .is_none_or(|entry| entry.temporary)
                || (self.temporary && self.active.as_deref() == Some(chat.as_str()));
            let key = self.unlocked.get(&chat).map(|(key, _)| key.clone());
            if !self.read_only
                && !temporary
                && let Err(error) =
                    helper_store::save_with_key(&self.store, &chat, &stored, key.as_ref())
            {
                self.status = format!("Could not save helpers: {error}");
            }
            self.helpers.snapshots.insert(chat, stored);
            changed = true;
        }
        if changed {
            cx.notify();
        }
    }

    pub(super) fn helper_toggle(&mut self, cx: &mut Context<Self>) {
        self.helpers.open = !self.helpers.open;
        cx.notify();
    }

    fn helper_target(&self, chat: &str, id: Option<&str>) -> Option<String> {
        let helpers = self.helpers.snapshots.get(chat)?;
        if let Some(id) = id
            && helpers
                .iter()
                .any(|helper| helper["id"].as_str() == Some(id) && helper["state"] == "working")
        {
            return Some(id.to_owned());
        }
        if let Some(target) = self.helpers.target.as_deref()
            && helpers
                .iter()
                .any(|helper| helper["id"].as_str() == Some(target) && helper["state"] == "working")
        {
            return Some(target.to_owned());
        }
        helpers
            .iter()
            .find(|helper| helper["state"] == "working")
            .and_then(|helper| helper["id"].as_str().map(str::to_owned))
    }

    pub(super) fn helper_submit(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let text = self.helpers.tell.read(cx).text().trim().to_owned();
        if text.is_empty() {
            return;
        }
        let Some(chat) = self.active.clone() else {
            return;
        };
        let Some(id) = self.helper_target(&chat, None) else {
            self.status = self.t("helpers.allDone");
            cx.notify();
            return;
        };
        let (Some(runtime), Some(bound)) = (
            self.helpers.runtime.clone(),
            self.helpers.chats.get(&chat).cloned(),
        ) else {
            return;
        };
        match runtime.tell(&bound.handle, &id, &text) {
            Ok(true) => {
                self.helpers.target = Some(id);
                self.helpers
                    .tell
                    .update(cx, |input, cx| input.clear(window, cx));
                self.sync_helpers(cx);
            }
            Ok(false) => {
                self.status = self.t("helpers.stopped");
                cx.notify();
            }
            Err(error) => {
                self.status = error.to_string();
                cx.notify();
            }
        }
    }

    fn helper_stop(&mut self, chat: &str, id: &str, cx: &mut Context<Self>) {
        let (Some(runtime), Some(bound)) = (
            self.helpers.runtime.clone(),
            self.helpers.chats.get(chat).cloned(),
        ) else {
            return;
        };
        // The UI stop is a user stop, not an agent interrupt_agent call. The
        // origin matters: source never wakes the main agent for user-stopped helpers.
        match runtime.stop_helper(&bound.handle, id, "user") {
            Ok(_) => self.sync_helpers(cx),
            Err(error) => {
                self.status = error.to_string();
                cx.notify();
            }
        }
    }

    fn helper_stop_all(&mut self, chat: &str, cx: &mut Context<Self>) {
        let (Some(runtime), Some(bound)) = (
            self.helpers.runtime.clone(),
            self.helpers.chats.get(chat).cloned(),
        ) else {
            return;
        };
        match runtime.stop_all(&bound.handle, "user") {
            Ok(()) => self.sync_helpers(cx),
            Err(error) => {
                self.status = error.to_string();
                cx.notify();
            }
        }
    }

    fn helper_words(&self, helper: &Value) -> (String, String) {
        let state = helper["state"].as_str().unwrap_or("");
        if state == "working" {
            let deed = helper["log"]
                .as_array()
                .and_then(|log| log.last())
                .filter(|entry| entry["verb"].as_str().is_some_and(|v| !v.is_empty()));
            if let Some(deed) = deed {
                return (
                    deed["verb"].as_str().unwrap_or("").to_owned(),
                    deed["what"].as_str().unwrap_or("").to_owned(),
                );
            }
            let compacted = helper["compacted"].as_f64().unwrap_or(0.);
            let started = helper["started"].as_f64().unwrap_or(0.);
            let ended = helper["ended"].as_f64().unwrap_or(0.);
            if compacted > 0. || ended > started {
                return (self.t("helpers.compacting"), String::new());
            }
            return (self.t("helpers.starting"), String::new());
        }
        let label = match state {
            "done" => self.t("helpers.done"),
            "stopped" => self.t("helpers.stopped"),
            "failed" => self.t("helpers.failed"),
            _ => state.to_owned(),
        };
        let said = if state == "done" {
            helper["final"]
                .as_str()
                .and_then(|text| {
                    text.lines()
                        .map(|line| line.trim_matches(|c: char| "#*_`> ".contains(c)).trim())
                        .find(|line| !line.is_empty())
                })
                .map(|line| {
                    let line = line.to_owned();
                    if line.chars().count() > 160 {
                        format!("{}…", line.chars().take(159).collect::<String>())
                    } else {
                        line
                    }
                })
                .unwrap_or_default()
        } else if state == "failed" {
            helper["error"].as_str().unwrap_or("").to_owned()
        } else {
            String::new()
        };
        (label, said)
    }

    pub(super) fn helper_island(&self, cx: &Context<Self>) -> AnyElement {
        if self.quick.is_quick || self.read_only {
            return div().into_any_element();
        }
        let Some(chat) = self.active.as_deref() else {
            return div().into_any_element();
        };
        let Some(helpers) = self
            .helpers
            .snapshots
            .get(chat)
            .filter(|helpers| !helpers.is_empty())
        else {
            return div().into_any_element();
        };
        let working = helpers
            .iter()
            .filter(|helper| helper["state"] == "working")
            .count();
        let all_done = helpers.iter().all(|helper| helper["state"] == "done");
        let label = if working > 0 {
            self.t("helpers.atWork")
                .replace("{count}", &working.to_string())
        } else if all_done {
            self.t("helpers.allDone")
        } else {
            self.t("helpers.allStopped")
        };
        let cap = div()
            .id("helpers-cap")
            .role(Role::Button)
            .cursor_pointer()
            .h(design(30.))
            .px(design(13.))
            .flex()
            .items_center()
            .gap(design(9.))
            .text_size(design(13.5))
            .font_weight(FontWeight::MEDIUM)
            .child(
                div()
                    .size(design(8.))
                    .rounded_full()
                    .bg(rgb(if working > 0 { 0xffffff } else { 0x30d158 })),
            )
            .child(label)
            .on_click(cx.listener(|this, _, _, cx| this.helper_toggle(cx)));
        let mut island = div()
            .id("helpers-island")
            .occlude()
            .overflow_hidden()
            .rounded(design(15.))
            .bg(rgb(0))
            .text_color(rgb(0xffffff));
        if !self.helpers.open {
            island = island.child(cap);
        } else {
            let close = div()
                .id("helpers-close")
                .role(Role::Button)
                .cursor_pointer()
                .px(design(8.))
                .py(design(4.))
                .rounded(design(8.))
                .text_size(design(12.))
                .text_color(rgba(0xffffffa6))
                .hover(|d| d.bg(rgba(0xffffff1a)))
                .child(self.t("helpers.close"))
                .on_click(cx.listener(|this, _, _, cx| {
                    this.helpers.open = false;
                    cx.notify();
                }));
            let mut head = div()
                .flex()
                .items_center()
                .gap(design(8.))
                .h(design(36.))
                .child(
                    div()
                        .flex_1()
                        .text_size(design(13.5))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(rgba(0xffffffd1))
                        .child(self.t("helpers.title")),
                )
                .child(close);
            if working > 0 {
                let stop_all = self.t("helpers.stop");
                head = head.child(
                    div()
                        .id("helpers-stop-all")
                        .role(Role::Button)
                        .cursor_pointer()
                        .px(design(8.))
                        .py(design(4.))
                        .rounded(design(8.))
                        .text_size(design(12.))
                        .bg(rgba(0xffffff1a))
                        .hover(|d| d.bg(rgba(0xffffff2e)))
                        .child(stop_all)
                        .on_click(cx.listener(|this, _, _, cx| {
                            if let Some(chat) = this.active.clone() {
                                this.helper_stop_all(&chat, cx);
                            }
                        })),
                );
            }
            let mut sheet = div()
                .w(design(460.))
                .max_w_full()
                .px(design(14.))
                .pt(design(4.))
                .pb(design(12.))
                .child(head);
            let now = now_ms();
            for (index, helper) in helpers.iter().enumerate() {
                let id = helper["id"].as_str().unwrap_or("").to_owned();
                let title = helper["title"].as_str().unwrap_or("").to_owned();
                let state = helper["state"].as_str().unwrap_or("");
                let working = state == "working";
                let selected = self.helpers.target.as_deref() == Some(id.as_str())
                    || (self.helpers.target.is_none() && working);
                let (verb, said) = self.helper_words(helper);
                let started = helper["started"].as_f64().unwrap_or(0.) as u64;
                let ended = if working {
                    now
                } else {
                    helper["ended"].as_f64().unwrap_or(started as f64) as u64
                };
                let seconds = ended.saturating_sub(started) / 1000;
                let dot = match state {
                    "done" => 0x30d158,
                    "failed" => 0xff453a,
                    "working" => 0xffffff,
                    _ => 0xffffff66,
                };
                let mut row = div()
                    .id(("helper-row", index))
                    .role(Role::Button)
                    .cursor_pointer()
                    .rounded(design(10.))
                    .px(design(8.))
                    .py(design(6.))
                    .mb(design(2.))
                    .flex()
                    .items_center()
                    .gap(design(9.))
                    .when(selected && working, |d| d.bg(rgba(0xffffff14)))
                    .on_click(cx.listener({
                        let id = id.clone();
                        move |this, _, _, cx| {
                            this.helpers.target = Some(id.clone());
                            cx.notify();
                        }
                    }))
                    .child(div().size(design(7.)).rounded_full().bg(rgb(dot)))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .flex()
                            .flex_col()
                            .child(
                                div()
                                    .truncate()
                                    .text_size(design(13.))
                                    .font_weight(FontWeight::MEDIUM)
                                    .child(title.clone()),
                            )
                            .when(!verb.is_empty(), |d| {
                                d.child(
                                    div()
                                        .truncate()
                                        .text_size(design(11.5))
                                        .text_color(rgba(0xffffff8c))
                                        .child(if said.is_empty() {
                                            verb.clone()
                                        } else {
                                            format!("{verb} · {said}")
                                        }),
                                )
                            }),
                    )
                    .child(
                        div()
                            .text_size(design(11.))
                            .text_color(rgba(0xffffff66))
                            .child(format!("{seconds}s")),
                    );
                if working {
                    let stop = self.t("helpers.stop");
                    row = row.child(
                        div()
                            .id(("helper-stop", index))
                            .role(Role::Button)
                            .cursor_pointer()
                            .px(design(7.))
                            .py(design(3.))
                            .rounded(design(7.))
                            .text_size(design(11.5))
                            .bg(rgba(0xffffff1f))
                            .hover(|d| d.bg(rgba(0xffffff38)))
                            .child(stop)
                            .on_click(cx.listener({
                                let id = id.clone();
                                move |this, _, _, cx| {
                                    if let Some(chat) = this.active.clone() {
                                        this.helper_stop(&chat, &id, cx);
                                    }
                                }
                            })),
                    );
                }
                sheet = sheet.child(row);
            }
            let can_tell = self.helper_target(chat, None).is_some();
            if can_tell {
                let send = self.t("helpers.send");
                sheet = sheet.child(
                    div()
                        .mt(design(8.))
                        .flex()
                        .items_center()
                        .gap(design(8.))
                        .rounded(design(10.))
                        .bg(rgba(0xffffff14))
                        .px(design(8.))
                        .py(design(2.))
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .text_size(design(12.5))
                                .child(self.helpers.tell.clone()),
                        )
                        .child(
                            div()
                                .id("helpers-send")
                                .role(Role::Button)
                                .cursor_pointer()
                                .px(design(9.))
                                .py(design(4.))
                                .rounded(design(8.))
                                .text_size(design(12.))
                                .bg(rgba(0xffffff1f))
                                .hover(|d| d.bg(rgba(0xffffff38)))
                                .child(send)
                                .on_click(cx.listener(|this, _, window, cx| {
                                    this.helper_submit(window, cx);
                                })),
                        ),
                );
            }
            island = island.child(sheet);
        }
        div()
            .absolute()
            .top(design(38.))
            .left_0()
            .right_0()
            .flex()
            .justify_center()
            .px(design(16.))
            .child(island)
            .into_any_element()
    }
}
