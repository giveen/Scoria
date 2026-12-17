use super::*;
use scoria::routines::{BeginResult, ChatAvailability, RoutineService, StartedRun};
use std::collections::BTreeSet;

#[derive(Clone)]
pub enum RoutineCommand {
    New,
    Create,
    Edit(String),
    Kind(String),
    Save,
    Pause(String, bool),
    Remove(String),
    Run(String),
    Stop(String),
    Back,
}

pub(super) struct RoutineUi {
    pub service: Option<Arc<RoutineService>>,
    pub busy: Arc<Mutex<BTreeSet<String>>>,
    worker: Option<(StartedRun, Entity<Scoria>)>,
    editing: bool,
    id: Option<String>,
    chat: Option<String>,
    kind: String,
    original_kind: String,
    original_fields: BTreeMap<String, String>,
    effort: String,
    error: String,
}

impl RoutineUi {
    pub fn new(store: Store) -> Self {
        let (service, error) = match RoutineService::new(store) {
            Ok(service) => (Some(Arc::new(service)), String::new()),
            Err(error) => (None, error.to_string()),
        };
        Self {
            service,
            busy: Arc::new(Mutex::new(BTreeSet::new())),
            worker: None,
            editing: false,
            id: None,
            chat: None,
            kind: "daily".into(),
            original_kind: String::new(),
            original_fields: BTreeMap::new(),
            effort: String::new(),
            error,
        }
    }
    pub fn chat_busy(&self, chat: &str) -> bool {
        self.busy
            .lock()
            .map(|busy| busy.contains(chat))
            .unwrap_or(true)
    }
}

impl Scoria {
    pub(super) fn start_routines(&mut self, window: &Window, cx: &mut Context<Self>) {
        cx.spawn_in(window, async move |this, cx| {
            loop {
                cx.background_executor().timer(Duration::from_secs(1)).await;
                if cx
                    .update(|window, cx| {
                        this.update(cx, |this, cx| {
                            this.sync_awake(cx);
                            if !this.protection_changing.load(Ordering::Acquire)
                                && !this.is_pane
                                && !this.routine_worker
                                && !this.read_only
                                && let Err(error) = this.routine_tick(window, cx)
                            {
                                this.routines.error = error.to_string();
                                cx.notify();
                            }
                        })
                    })
                    .is_err()
                {
                    break;
                }
                if this.upgrade().is_none() {
                    break;
                }
            }
        })
        .detach();
    }

    fn routine_tick(&mut self, window: &mut Window, cx: &mut Context<Self>) -> anyhow::Result<()> {
        let Some(service) = self.routines.service.clone() else {
            return Ok(());
        };
        service.refresh_cancellations()?;
        if let Some((run, worker)) = &self.routines.worker {
            if run.cancel.load(Ordering::SeqCst)
                || !self
                    .library
                    .chats
                    .iter()
                    .any(|chat| chat.id == run.request.chat && !chat.trashed)
            {
                worker.read(cx).cancel.store(true, Ordering::SeqCst);
            }
            if self.pending_approval.is_none() && !self.busy {
                let approval = worker.update(cx, |worker, _| worker.pending_approval.take());
                self.pending_approval = approval;
            }
            if worker.read(cx).busy {
                return Ok(());
            }
            let (run, worker) = self.routines.worker.take().unwrap();
            let result = if worker.read(cx).status.is_empty() {
                Ok(json!({"chat":run.request.chat}))
            } else {
                Err(anyhow::anyhow!(worker.read(cx).status.clone()))
            };
            let chat = &run.request.chat;
            // Always release the local busy guard, even if saving the outcome fails.
            self.routines
                .busy
                .lock()
                .map_err(|_| anyhow::anyhow!("Routine lock unavailable"))?
                .remove(chat);
            service.finish(&run, result)?;
            let conversation = self.library.conversation(&self.store, chat)?;
            if self.active.as_ref() == Some(chat) {
                self.conversation = conversation.clone();
                self.refresh_notes_count(cx);
            }
            if let Some(pane) = &self.split {
                pane.update(cx, |pane, cx| {
                    if pane.active.as_ref() == Some(chat) {
                        pane.conversation = conversation;
                        pane.refresh_notes_count(cx);
                    }
                });
            }
            cx.notify();
        }
        service.claim_due()?;
        if self.view == "routines" {
            cx.notify();
        }
        for ticket in service.pending()? {
            let chat = self
                .library
                .chats
                .iter()
                .find(|chat| chat.id == ticket.chat);
            let visible_busy = (self.active.as_ref() == Some(&ticket.chat) && self.busy)
                || self.split.as_ref().is_some_and(|pane| {
                    pane.read(cx).active.as_ref() == Some(&ticket.chat) && pane.read(cx).busy
                });
            let availability = match chat {
                None => ChatAvailability::Missing,
                Some(chat) if chat.trashed => ChatAvailability::Trashed,
                Some(chat) if chat.extra.contains_key("lock") => ChatAvailability::Locked,
                _ if visible_busy
                    || self.quick_busy_id(&ticket.chat, cx)
                    || self.routines.worker.is_some() =>
                {
                    ChatAvailability::Busy
                }
                _ => ChatAvailability::Ready,
            };
            let BeginResult::Started(run) = service.begin(&ticket, availability)? else {
                continue;
            };
            // Preserve visible drafts; the worker reuses the same native agent and persistence path.
            self.persist();
            if let Some(pane) = &self.split {
                pane.update(cx, |pane, _| pane.persist());
            }
            let profile = self.profile.clone();
            let worker = cx.new(|cx| Self::new(profile, None, None, false, window, cx));
            worker.update(cx, |worker, cx| {
                worker.routine_worker = true;
                worker.is_pane = true;
                worker.store = self.store.clone();
                worker.library = self.library.clone();
                worker.prefs = self.prefs.clone();
                worker.shared_providers = self.shared_providers.clone();
                worker.shared_models = self.shared_models.clone();
                worker.models = self.models.clone();
                worker.skills.service = self.skills.service.clone();
                worker.auth.service = self.auth.service.clone();
                worker.user_context.service = self.user_context.service.clone();
                worker.awake.service = self.awake.service.clone();
                worker.notifications.service = self.notifications.service.clone();
                worker.notifications.native = self.notifications.native.clone();
                worker.notifications.owner = self.notifications.owner.clone();
                worker.quick.registry = self.quick.registry.clone();
                worker.mcp = self.mcp.peer();
                worker.open_chat(run.request.chat.clone(), window, cx);
                if !run.request.effort.is_empty() {
                    worker.pane_effort = run.request.effort.clone();
                }
                worker.composer.update(cx, |input, cx| {
                    input.set_text(run.request.text.clone(), window, cx)
                });
                worker.send(window, cx);
            });
            self.routines
                .busy
                .lock()
                .map_err(|_| anyhow::anyhow!("Routine lock unavailable"))?
                .insert(run.request.chat.clone());
            self.routines.worker = Some((run, worker));
            cx.notify();
            break;
        }
        Ok(())
    }

    pub(super) fn routine_command(
        &mut self,
        command: RoutineCommand,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(service) = self.routines.service.clone() else {
            return;
        };
        self.routines.error.clear();
        let result = (|| -> anyhow::Result<()> {
            match command {
                RoutineCommand::Create | RoutineCommand::New | RoutineCommand::Edit(_) => {
                    if matches!(command, RoutineCommand::Create)
                        && (self.read_only
                            || self.busy
                            || self.pending_approval.is_some()
                            || self.message_edit.is_some()
                            || self.protection_changing.load(Ordering::Acquire))
                    {
                        anyhow::bail!("End the current reply or edit before creating a routine.");
                    }
                    if matches!(command, RoutineCommand::New)
                        && !self.library.chats.iter().any(|chat| {
                            Some(&chat.id) == self.active.as_ref()
                                && !chat.temporary
                                && !chat.trashed
                                && !chat.extra.contains_key("lock")
                        })
                    {
                        anyhow::bail!("Open a saved, unlocked chat before adding a routine.");
                    }
                    let item = if let RoutineCommand::Edit(ref id) = command {
                        Some(
                            service
                                .list()?
                                .into_iter()
                                .find(|item| &item.id == id)
                                .ok_or_else(|| anyhow::anyhow!("Routine no longer exists"))?,
                        )
                    } else {
                        None
                    };
                    self.routines.chat =
                        item.as_ref().map(|item| item.chat.clone()).or_else(|| {
                            (!matches!(command, RoutineCommand::Create))
                                .then(|| self.active.clone())
                                .flatten()
                        });
                    if self.routines.chat.is_none() && !matches!(command, RoutineCommand::Create) {
                        anyhow::bail!("Open a saved chat before adding a routine.");
                    }
                    self.routines.id = item.as_ref().map(|item| item.id.clone());
                    let rule = item
                        .as_ref()
                        .map(|item| serde_json::to_value(&item.rule))
                        .transpose()?
                        .unwrap_or(json!({"kind":"daily","time":"09:00"}));
                    self.routines.kind = rule["kind"].as_str().unwrap_or("daily").into();
                    self.routines.original_kind = self.routines.kind.clone();
                    self.routines.effort = item
                        .as_ref()
                        .map(|item| item.effort.clone())
                        .unwrap_or_else(|| self.pane_effort.clone());
                    self.routines.original_fields.clear();
                    let once = rule["at"]
                        .as_i64()
                        .and_then(chrono::DateTime::from_timestamp_millis)
                        .map(|date| {
                            date.with_timezone(&chrono::Local)
                                .format("%Y-%m-%dT%H:%M")
                                .to_string()
                        })
                        .unwrap_or_default();
                    for (key, text) in [
                        (
                            "routine-text",
                            item.as_ref()
                                .map(|item| item.text.clone())
                                .unwrap_or_default(),
                        ),
                        (
                            "routine-time",
                            rule["time"].as_str().unwrap_or("09:00").into(),
                        ),
                        (
                            "routine-days",
                            rule["days"]
                                .as_array()
                                .map(|days| {
                                    days.iter()
                                        .map(Value::to_string)
                                        .collect::<Vec<_>>()
                                        .join(",")
                                })
                                .unwrap_or_else(|| "1,2,3,4,5".into()),
                        ),
                        (
                            "routine-interval",
                            rule["minutes"]
                                .as_u64()
                                .or(rule["day"].as_u64())
                                .unwrap_or(60)
                                .to_string(),
                        ),
                        ("routine-date", once),
                        (
                            "routine-from",
                            rule["from"].as_str().unwrap_or_default().into(),
                        ),
                        ("routine-to", rule["to"].as_str().unwrap_or_default().into()),
                    ] {
                        self.routines
                            .original_fields
                            .insert(key.into(), text.clone());
                        self.inputs[key].update(cx, |input, cx| input.set_text(text, window, cx));
                    }
                    self.routines.editing = true;
                    window.focus(&self.inputs["routine-text"].read(cx).focus_handle(cx), cx);
                }
                RoutineCommand::Kind(kind) => self.routines.kind = kind,
                RoutineCommand::Back => {
                    let creating = self.routines.id.is_none() && self.routines.chat.is_none();
                    self.routines.editing = false;
                    if creating {
                        self.view = self.workspace_mode.state.mode.view().into();
                        window.focus(&self.composer.read(cx).focus_handle(cx), cx);
                    }
                }
                RoutineCommand::Save => {
                    let time = self.input_text("routine-time", cx);
                    let number = self.input_text("routine-interval", cx).parse::<u32>()?;
                    let days: Vec<u32> = self
                        .input_text("routine-days", cx)
                        .split(',')
                        .map(|day| day.trim().parse())
                        .collect::<Result<_, _>>()?;
                    let mut rule = match self.routines.kind.as_str() {
                        "once" => json!({"kind":"once","at":self.input_text("routine-date",cx)}),
                        "every" => json!({"kind":"every","minutes":number,"days":days}),
                        "weekly" => json!({"kind":"weekly","days":days,"time":time}),
                        "monthly" => json!({"kind":"monthly","day":number,"time":time}),
                        _ => json!({"kind":"daily","time":time}),
                    };
                    if self.routines.kind == "every" {
                        for (key, input) in [("from", "routine-from"), ("to", "routine-to")] {
                            let value = self.input_text(input, cx);
                            if !value.trim().is_empty() {
                                rule[key] = json!(value);
                            }
                        }
                    }
                    let mut data = json!({"text":self.input_text("routine-text",cx),"chat":self.routines.chat,"effort":self.routines.effort});
                    // Editing only task text must preserve the next time and exact imported rule.
                    if self.routines.id.is_none()
                        || self.routines.kind != self.routines.original_kind
                        || self.routines.original_fields.iter().any(|(key, value)| {
                            key != "routine-text" && self.input_text(key, cx) != *value
                        })
                    {
                        data["rule"] = rule;
                    }
                    if self.routines.id.is_none() && self.routines.chat.is_none() {
                        anyhow::ensure!(
                            !self.read_only
                                && !self.busy
                                && self.pending_approval.is_none()
                                && self.message_edit.is_none()
                                && !self.protection_changing.load(Ordering::Acquire),
                            "End the current reply or edit before creating a routine."
                        );
                        self.save_workspace_draft(cx)?;
                        self.persist_checked()?;
                        data["kind"] = json!(
                            self.workspace_mode
                                .state
                                .mode
                                .new_kind()
                                .unwrap_or_default()
                        );
                        data["model"] = json!(self.pane_model);
                        data["nativeProvider"] = json!(self.pane_provider);
                        data["locale"] = json!(self.prefs.language);
                        let item = service.create_owned(data)?;
                        self.library = Library::load(&self.store)?;
                        self.routines.editing = false;
                        self.open_chat(item.chat, window, cx);
                    } else if let Some(id) = &self.routines.id {
                        service.update(id, &data)?;
                    } else {
                        service.add(data)?;
                    }
                    self.routines.editing = false;
                }
                RoutineCommand::Pause(id, paused) => {
                    service.update(&id, &json!({"paused":paused}))?;
                }
                RoutineCommand::Remove(id) => {
                    service.remove(&id)?;
                }
                RoutineCommand::Run(id) => {
                    service.run_now(&id)?;
                }
                RoutineCommand::Stop(id) => {
                    service.cancel(&id)?;
                }
            }
            Ok(())
        })();
        if let Err(error) = result {
            self.routines.error = error.to_string();
        }
        cx.notify();
    }

    pub(super) fn routines_view(&self, cx: &Context<Self>) -> AnyElement {
        let mut body = vec![
            div()
                .flex()
                .justify_between()
                .child(self.label("Routines"))
                .child(self.button(
                    "new-routine",
                    "Add routine",
                    Command::Routine(RoutineCommand::New),
                    cx,
                ))
                .into_any_element(),
        ];
        if !self.routines.error.is_empty() {
            body.push(self.hint(self.routines.error.clone()));
        }
        if self.routines.editing {
            body.push(self.label("Task"));
            body.push(self.field("routine-text", 88.));
            body.push(
                div()
                    .flex()
                    .children(["once", "every", "daily", "weekly", "monthly"].map(|kind| {
                        self.button_colored(
                            format!("routine-{kind}"),
                            kind,
                            Command::Routine(RoutineCommand::Kind(kind.into())),
                            if self.routines.kind == kind {
                                self.palette().text
                            } else {
                                self.palette().muted
                            },
                            cx,
                        )
                    }))
                    .into_any_element(),
            );
            match self.routines.kind.as_str() {
                "once" => {
                    body.push(self.label("Local date and time · YYYY-MM-DDTHH:MM"));
                    body.push(self.field("routine-date", 40.));
                }
                "every" | "monthly" => {
                    body.push(self.label(if self.routines.kind == "every" {
                        "Interval in minutes"
                    } else {
                        "Day of month"
                    }));
                    body.push(self.field("routine-interval", 40.));
                }
                _ => {}
            }
            if self.routines.kind != "once" && self.routines.kind != "every" {
                body.push(self.label("Local time · HH:MM"));
                body.push(self.field("routine-time", 40.));
            }
            if matches!(self.routines.kind.as_str(), "weekly" | "every") {
                body.push(self.label("Days · Sunday 0 through Saturday 6, separated by commas"));
                body.push(self.field("routine-days", 40.));
            }
            if self.routines.kind == "every" {
                body.push(self.label("Time window · optional local start and end, HH:MM"));
                body.push(self.field("routine-from", 40.));
                body.push(self.field("routine-to", 40.));
            }
            body.push(
                div()
                    .flex()
                    .child(self.button(
                        "save-routine",
                        "Save",
                        Command::Routine(RoutineCommand::Save),
                        cx,
                    ))
                    .child(self.button(
                        "back-routine",
                        "Cancel",
                        Command::Routine(RoutineCommand::Back),
                        cx,
                    ))
                    .into_any_element(),
            );
        } else if let Some(service) = &self.routines.service {
            match service.list() {
                Err(error) => body.push(self.hint(error.to_string())),
                Ok(items) => {
                    if items.is_empty() {
                        body.push(self.hint("No routines yet. Schedule a task in a saved chat."));
                    }
                    for item in items {
                        let next = chrono::DateTime::from_timestamp_millis(item.next)
                            .map(|time| {
                                time.with_timezone(&chrono::Local)
                                    .format("%a %d %b %H:%M")
                                    .to_string()
                            })
                            .unwrap_or_default();
                        let state = if item.paused {
                            "Paused".into()
                        } else if item.next == 0 {
                            "Done".into()
                        } else {
                            format!("Next: {next}")
                        };
                        body.push(
                            div()
                                .flex()
                                .flex_col()
                                .gap(design(6.))
                                .p(design(14.))
                                .rounded(design(16.))
                                .bg(rgb(self.palette().raised))
                                .child(self.label(item.text.clone()))
                                .child(self.hint(state))
                                .when_some(item.last_status, |el, status| {
                                    el.child(self.hint(format!("Last run: {status:?}")))
                                })
                                .when_some(item.last_error, |el, error| el.child(self.hint(error)))
                                .child(
                                    div()
                                        .flex()
                                        .flex_wrap()
                                        .child(self.button(
                                            format!("edit-{}", item.id),
                                            "Edit",
                                            Command::Routine(RoutineCommand::Edit(item.id.clone())),
                                            cx,
                                        ))
                                        .child(self.button(
                                            format!("pause-{}", item.id),
                                            if item.paused { "Resume" } else { "Pause" },
                                            Command::Routine(RoutineCommand::Pause(
                                                item.id.clone(),
                                                !item.paused,
                                            )),
                                            cx,
                                        ))
                                        .child(self.button(
                                            format!("run-{}", item.id),
                                            "Run now",
                                            Command::Routine(RoutineCommand::Run(item.id.clone())),
                                            cx,
                                        ))
                                        .when_some(item.active_run, |el, run| {
                                            el.child(self.button(
                                                format!("stop-{run}"),
                                                "Stop",
                                                Command::Routine(RoutineCommand::Stop(run)),
                                                cx,
                                            ))
                                        })
                                        .child(self.button(
                                            format!("remove-{}", item.id),
                                            "Remove",
                                            Command::Routine(RoutineCommand::Remove(item.id)),
                                            cx,
                                        )),
                                )
                                .into_any_element(),
                        );
                    }
                }
            }
        }
        div()
            .id("routines-page")
            .flex_1()
            .overflow_y_scroll()
            .p(design(32.))
            .flex()
            .flex_col()
            .gap(design(16.))
            .text_color(rgb(self.palette().text))
            .children(body)
            .into_any_element()
    }
}
