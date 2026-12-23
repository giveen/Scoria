use super::*;
use scoria::routines::{BeginResult, ChatAvailability, RoutineService, StartedRun};
use std::cell::Cell;
use std::collections::BTreeSet;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RoutinePanelMode {
    Chat,
    New,
}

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
    pub(super) editing: bool,
    pub(super) id: Option<String>,
    pub(super) chat: Option<String>,
    pub(super) panel_mode: Option<RoutinePanelMode>,
    pub(super) panel_bounds: Cell<Option<Bounds<Pixels>>>,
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
            panel_mode: None,
            panel_bounds: Cell::new(None),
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
    pub fn dismiss_panel(&mut self) {
        self.panel_mode = None;
        self.editing = false;
        self.panel_bounds.set(None);
    }
    pub fn open_list(&mut self, chat: Option<String>) {
        self.chat = chat;
        self.id = None;
        self.editing = false;
        self.panel_mode = Some(RoutinePanelMode::Chat);
        self.panel_bounds.set(None);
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
                            {
                                if let Err(error) = this.calendar_reminder_tick(window, cx) {
                                    this.calendar.reminder_error = error.to_string();
                                    cx.notify();
                                }
                                if let Err(error) = this.routine_tick(window, cx) {
                                    this.routines.error = error.to_string();
                                    cx.notify();
                                }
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
        if self.overlay.as_deref() == Some("routines") {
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
                worker.pending_routine_entry = Some(json!({
                    "routine": {"id": run.request.routine_id, "at": run.request.at},
                    "at": chrono::Utc::now().timestamp_millis()
                }));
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

    pub(super) fn mark_routine_pill(
        &mut self,
        chat: &str,
        kind: &'static str,
        item: &scoria::routines::Routine,
        cx: &mut Context<Self>,
    ) {
        let now = chrono::Utc::now().timestamp_millis();
        let entry = json!({
            "role": "routine",
            "kind": kind,
            "routine": item.id,
            "text": item.text,
            "say": scoria::routine_words::pill_say(&item.rule, &self.prefs.language, now)
        });
        if self.active.as_deref() == Some(chat) {
            self.conversation.messages.push(entry);
            self.persist();
            cx.notify();
            return;
        }
        let in_pane = self
            .split
            .as_ref()
            .is_some_and(|pane| pane.read(cx).active.as_deref() == Some(chat));
        if in_pane && let Some(pane) = &self.split {
            pane.update(cx, |pane, cx| {
                pane.conversation.messages.push(entry);
                pane.persist();
                cx.notify();
            });
            return;
        }
        if let Ok(mut conversation) = self.library.conversation(&self.store, chat) {
            conversation.messages.push(entry);
            if let Err(error) = self
                .library
                .save_conversation(&self.store, chat, &conversation)
            {
                self.routines.error = error.to_string();
            }
            cx.notify();
        }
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
                            || self.active_message_edit_exists()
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
                    if creating || self.routines.panel_mode == Some(RoutinePanelMode::New) {
                        self.overlay = None;
                        self.routines.dismiss_panel();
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
                                && !self.active_message_edit_exists()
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
                        self.routines.dismiss_panel();
                        self.overlay = None;
                        self.open_chat(item.chat, window, cx);
                    } else if let Some(id) = &self.routines.id {
                        let updated = service.update(id, &data)?;
                        self.mark_routine_pill(&updated.chat, "changed", &updated, cx);
                    } else {
                        let item = service.add(data)?;
                        self.mark_routine_pill(&item.chat, "set", &item, cx);
                    }
                    self.routines.editing = false;
                }
                RoutineCommand::Pause(id, paused) => {
                    service.update(&id, &json!({"paused":paused}))?;
                }
                RoutineCommand::Remove(id) => {
                    let item = service.list()?.into_iter().find(|item| item.id == id);
                    service.remove(&id)?;
                    let owner = item
                        .as_ref()
                        .map(|item| item.chat.clone())
                        .or_else(|| self.routines.chat.clone())
                        .or_else(|| self.active.clone());
                    if let Some(item) = item {
                        self.mark_routine_pill(&item.chat, "removed", &item, cx);
                    }
                    let remaining = service
                        .list()?
                        .into_iter()
                        .any(|routine| Some(&routine.chat) == owner.as_ref());
                    if !remaining && self.routines.panel_mode == Some(RoutinePanelMode::Chat) {
                        self.overlay = None;
                        self.routines.dismiss_panel();
                        window.focus(&self.composer.read(cx).focus_handle(cx), cx);
                    }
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

    pub(super) fn close_routine_panel(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.overlay = None;
        self.routines.dismiss_panel();
        window.focus(&self.composer.read(cx).focus_handle(cx), cx);
        cx.notify();
    }

    fn routine_panel_page(&self, cx: &Context<Self>) -> AnyElement {
        let p = self.palette();
        let light = p.surface == 0xffffff;
        let plate = if light {
            rgba(0x3c465a12)
        } else {
            rgba((0xffffff << 8) | 18)
        };
        let plate_over = if light {
            rgba(0x3c465a1c)
        } else {
            rgba((0xffffff << 8) | 28)
        };
        let mode = self.routines.panel_mode.unwrap_or(RoutinePanelMode::Chat);
        let show_editor = mode == RoutinePanelMode::New || self.routines.editing;
        if !show_editor {
            let mut body = Vec::new();
            if !self.routines.error.is_empty() {
                body.push(self.hint(self.routines.error.clone()).into_any_element());
            }
            let filter = self.routines.chat.clone().or_else(|| self.active.clone());
            match &self.routines.service {
                None => body.push(self.hint("Routines are unavailable.")),
                Some(service) => match service.list() {
                    Err(error) => body.push(self.hint(error.to_string())),
                    Ok(mut items) => {
                        if let Some(chat) = &filter {
                            items.retain(|item| &item.chat == chat);
                        } else {
                            items.clear();
                        }
                        if items.is_empty() {
                            body.push(self.hint(self.t("routine.empty")).into_any_element());
                        }
                        for item in items {
                            let next = chrono::DateTime::from_timestamp_millis(item.next)
                                .map(|time| {
                                    time.with_timezone(&chrono::Local)
                                        .format("%a %d %b %H:%M")
                                        .to_string()
                                })
                                .unwrap_or_default();
                            let done = !item.paused && item.next == 0;
                            let state = if item.paused {
                                "Paused".to_string()
                            } else if done {
                                "Done".to_string()
                            } else {
                                format!("Next: {next}")
                            };
                            let dim = item.paused || done;
                            let mut row = vec![
                                div()
                                    .flex()
                                    .items_center()
                                    .gap(design(8.))
                                    .child(
                                        svg()
                                            .path("routine.svg")
                                            .size(design(19.))
                                            .flex_shrink_0()
                                            .text_color(rgba((p.text << 8) | 179)),
                                    )
                                    .child(
                                        div()
                                            .flex_1()
                                            .min_w_0()
                                            .flex()
                                            .flex_col()
                                            .gap(design(2.))
                                            .child(
                                                div()
                                                    .text_size(design(14.))
                                                    .font_weight(FontWeight::SEMIBOLD)
                                                    .line_height(design(19.))
                                                    .line_clamp(2)
                                                    .text_color(if dim {
                                                        rgba((p.text << 8) | 128)
                                                    } else {
                                                        rgb(p.text)
                                                    })
                                                    .child(item.text.clone()),
                                            )
                                            .child(
                                                div()
                                                    .truncate()
                                                    .text_size(design(12.))
                                                    .text_color(rgba((p.text << 8) | 128))
                                                    .child(state),
                                            ),
                                    )
                                    .into_any_element(),
                            ];
                            if let Some(status) = item.last_status {
                                row.push(
                                    div()
                                        .text_size(design(12.))
                                        .text_color(rgba((p.text << 8) | 128))
                                        .child(format!("Last run: {status:?}"))
                                        .into_any_element(),
                                );
                            }
                            if let Some(error) = item.last_error {
                                row.push(
                                    div()
                                        .text_size(design(12.))
                                        .text_color(rgba((p.text << 8) | 128))
                                        .child(error)
                                        .into_any_element(),
                                );
                            }
                            let mut buttons =
                                div().flex().flex_wrap().gap(design(2.)).child(self.button(
                                    format!("edit-{}", item.id),
                                    "Edit",
                                    Command::Routine(RoutineCommand::Edit(item.id.clone())),
                                    cx,
                                ));
                            buttons = buttons.child(self.button(
                                format!("pause-{}", item.id),
                                self.t(if item.paused {
                                    "routine.resume"
                                } else {
                                    "routine.pause"
                                }),
                                Command::Routine(RoutineCommand::Pause(
                                    item.id.clone(),
                                    !item.paused,
                                )),
                                cx,
                            ));
                            buttons = buttons
                                .child(self.button(
                                    format!("run-{}", item.id),
                                    self.t("routine.runNow"),
                                    Command::Routine(RoutineCommand::Run(item.id.clone())),
                                    cx,
                                ))
                                .when_some(item.active_run, |row, run| {
                                    row.child(self.button(
                                        format!("stop-{run}"),
                                        "Stop",
                                        Command::Routine(RoutineCommand::Stop(run)),
                                        cx,
                                    ))
                                })
                                .child(self.button(
                                    format!("remove-{}", item.id),
                                    self.t("routine.remove"),
                                    Command::Routine(RoutineCommand::Remove(item.id)),
                                    cx,
                                ));
                            row.push(buttons.into_any_element());
                            body.push(
                                div()
                                    .flex()
                                    .flex_col()
                                    .gap(design(4.))
                                    .p(design(10.))
                                    .rounded(design(16.))
                                    .bg(rgb(p.raised))
                                    .hover(move |s| s.bg(plate_over))
                                    .children(row)
                                    .into_any_element(),
                            );
                        }
                    }
                },
            }
            let mut page = div()
                .flex()
                .flex_col()
                .gap(design(6.))
                .children(body)
                .into_any_element();
            if mode == RoutinePanelMode::Chat {
                page = div()
                    .flex()
                    .flex_col()
                    .gap(design(6.))
                    .child(page)
                    .child(
                        div()
                            .id("new-routine")
                            .focusable()
                            .tab_stop(true)
                            .role(Role::Button)
                            .aria_label(self.t("routine.new"))
                            .flex()
                            .items_center()
                            .gap(design(10.))
                            .h(design(44.))
                            .w_full()
                            .mt(design(4.))
                            .px(design(14.))
                            .rounded(design(16.))
                            .border(design(1.))
                            .border_color(rgba((p.text << 8) | 20))
                            .cursor_pointer()
                            .text_size(design(14.))
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(rgba((p.text << 8) | 179))
                            .hover(move |s| s.bg(plate).text_color(rgb(p.text)))
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.command(Command::Routine(RoutineCommand::New), window, cx)
                            }))
                            .child("+")
                            .child(self.t("routine.new")),
                    )
                    .into_any_element();
            }
            return page;
        }
        let mut body: Vec<AnyElement> = Vec::new();
        if !self.routines.error.is_empty() {
            body.push(self.hint(self.routines.error.clone()).into_any_element());
        }
        body.push(
            div()
                .h(design(88.))
                .w_full()
                .px(design(13.))
                .py(design(8.))
                .rounded(design(16.))
                .bg(plate)
                .border(design(0.6))
                .border_color(rgba((p.text << 8) | 14))
                .child(self.inputs["routine-text"].clone())
                .into_any_element(),
        );
        body.push(self.hint("When"));
        body.push(
            div()
                .flex()
                .flex_wrap()
                .gap(design(5.))
                .children(["once", "every", "daily", "weekly", "monthly"].map(|kind| {
                    let selected = self.routines.kind == kind;
                    let label = self.t(&format!("routine.kind.{kind}"));
                    div()
                        .id(SharedString::from(format!("routine-{kind}")))
                        .focusable()
                        .tab_stop(true)
                        .role(Role::Button)
                        .aria_label(label.clone())
                        .h(design(28.))
                        .px(design(11.))
                        .rounded(design(14.))
                        .flex()
                        .items_center()
                        .cursor_pointer()
                        .text_size(design(13.))
                        .font_weight(FontWeight::MEDIUM)
                        .when(selected, |s| {
                            s.bg(rgb(p.text)).text_color(rgb(if light {
                                0xffffff
                            } else {
                                0x141416
                            }))
                        })
                        .when(!selected, |s| {
                            s.bg(plate).text_color(rgba((p.text << 8) | 204))
                        })
                        .hover(move |s| s.bg(plate_over).text_color(rgb(p.text)))
                        .on_click(cx.listener(move |this, _, window, cx| {
                            this.command(
                                Command::Routine(RoutineCommand::Kind(kind.into())),
                                window,
                                cx,
                            )
                        }))
                        .child(label)
                        .into_any_element()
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
            body.push(
                div()
                    .flex()
                    .items_center()
                    .gap(design(14.))
                    .child(div().w(design(44.)).child(self.hint("At")))
                    .child(div().w(design(90.)).child(self.field("routine-time", 34.)))
                    .into_any_element(),
            );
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
        let model_label = self
            .models
            .iter()
            .find(|m| m["id"].as_str() == Some(self.pane_model.as_str()))
            .and_then(|m| m["label"].as_str().or_else(|| m["name"].as_str()))
            .map(str::to_owned)
            .filter(|s| !s.is_empty())
            .unwrap_or_else(|| self.t("model"));
        body.push(
            div()
                .flex()
                .items_center()
                .gap(design(14.))
                .child(div().w(design(44.)).child(self.hint("Model")))
                .child(
                    div()
                        .px(design(12.))
                        .h(design(28.))
                        .rounded_full()
                        .bg(plate)
                        .flex()
                        .items_center()
                        .text_size(design(12.5))
                        .text_color(rgb(p.text))
                        .child(model_label),
                )
                .into_any_element(),
        );
        body.push(
            div()
                .flex()
                .items_center()
                .gap(design(14.))
                .child(div().w(design(44.)).child(self.hint("Effort")))
                .child(self.hint(format!("— — —   {}", self.pane_effort)))
                .into_any_element(),
        );
        body.push(
            div()
                .flex()
                .items_center()
                .justify_between()
                .mt(design(4.))
                .child(self.hint("First run tomorrow 9:00 AM"))
                .child(
                    div()
                        .id("save-routine")
                        .role(Role::Button)
                        .h(design(30.))
                        .px(design(16.))
                        .rounded_full()
                        .bg(rgb(p.accent))
                        .text_color(rgb(p.on_accent))
                        .text_size(design(13.))
                        .font_weight(FontWeight::MEDIUM)
                        .flex()
                        .items_center()
                        .cursor_pointer()
                        .child("Create")
                        .on_click(cx.listener(|this, _, window, cx| {
                            this.command(Command::Routine(RoutineCommand::Save), window, cx)
                        })),
                )
                .into_any_element(),
        );
        div()
            .flex()
            .flex_col()
            .gap(design(12.))
            .children(body)
            .into_any_element()
    }

    pub(super) fn routines_panel(&self, window: &Window, cx: &Context<Self>) -> AnyElement {
        let p = self.palette();
        let light = p.surface == 0xffffff;
        let zoom = self.size_state.zoom;
        let mode = self.routines.panel_mode.unwrap_or(RoutinePanelMode::Chat);
        let viewport_w = (f32::from(window.viewport_size().width) / zoom).max(0.);
        let viewport_h = (f32::from(window.viewport_size().height) / zoom).max(0.);
        let width = 372_f32.min((viewport_w - 16.).max(120.));
        let (mut left, mut top) = if mode == RoutinePanelMode::New {
            let anchor = self.sidebar_state.routines_anchor.get();
            let anchor_top = anchor
                .map(|bounds| f32::from(bounds.top()) / zoom - 4.)
                .unwrap_or(48.);
            let sidebar_right = if self.sidebar_shown() || self.chrome.peek {
                self.sidebar_width()
            } else {
                0.
            };
            (sidebar_right + 16., anchor_top)
        } else {
            let anchor = self.chrome.routines_anchor.get();
            let anchor_right = anchor
                .map(|bounds| f32::from(bounds.right()) / zoom)
                .unwrap_or_else(|| {
                    viewport_w - 14. - if self.plain_chat() { 0. } else { 44. } - 8.
                });
            let anchor_top = anchor
                .map(|bounds| f32::from(bounds.top()) / zoom)
                .unwrap_or(11.);
            (anchor_right - width, anchor_top)
        };
        left = left.clamp(8., (viewport_w - width - 8.).max(8.));
        top = top.clamp(8., (viewport_h - 140.).max(8.));
        let room = (viewport_h - top - 8.).max(120.);
        let body_room = (room - 54.).max(50.);
        let title = if mode == RoutinePanelMode::Chat && !self.routines.editing {
            self.t("routine.title")
        } else if self.routines.id.is_none() {
            self.t("routine.newTitle")
        } else {
            self.t("routine.edit")
        };
        let rim = if light {
            rgba(0x141e3c1f)
        } else {
            rgba(0xffffff1a)
        };
        let plate_over = if light {
            rgba(0x3c465a1c)
        } else {
            rgba((0xffffff << 8) | 28)
        };
        let show_back = mode == RoutinePanelMode::Chat && self.routines.editing;
        let mut head = div()
            .h(design(54.))
            .flex_shrink_0()
            .flex()
            .items_center()
            .gap(design(4.))
            .pl(design(if show_back { 10. } else { 20. }))
            .pr(design(13.));
        if show_back {
            head = head.child(
                div()
                    .id("routine-back")
                    .size(design(28.))
                    .flex_shrink_0()
                    .flex()
                    .items_center()
                    .justify_center()
                    .rounded_full()
                    .cursor_pointer()
                    .focusable()
                    .tab_stop(true)
                    .role(Role::Button)
                    .aria_label(self.t("routine.back"))
                    .text_color(rgba((p.text << 8) | 191))
                    .hover(move |s| s.bg(plate_over).text_color(rgb(p.text)))
                    .on_click(cx.listener(|this, _, window, cx| {
                        this.command(Command::Routine(RoutineCommand::Back), window, cx)
                    }))
                    .on_key_down(cx.listener(|this, event: &KeyDownEvent, window, cx| {
                        if matches!(event.keystroke.key.as_str(), "enter" | "space") {
                            this.command(Command::Routine(RoutineCommand::Back), window, cx);
                            window.prevent_default();
                            cx.stop_propagation();
                        }
                    }))
                    .child(
                        svg()
                            .path("ask-back.svg")
                            .size(design(16.))
                            .text_color(rgba((p.text << 8) | 191)),
                    ),
            );
        }
        head = head
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .truncate()
                    .text_size(design(18.))
                    .font_weight(FontWeight::SEMIBOLD)
                    .line_height(design(22.))
                    .child(title.clone()),
            )
            .child(
                div()
                    .id("routine-close")
                    .size(design(28.))
                    .flex_shrink_0()
                    .flex()
                    .items_center()
                    .justify_center()
                    .rounded_full()
                    .cursor_pointer()
                    .focusable()
                    .tab_stop(true)
                    .role(Role::Button)
                    .aria_label(self.t("routine.close"))
                    .text_color(rgba((p.text << 8) | 191))
                    .hover(move |s| s.bg(plate_over).text_color(rgb(p.text)))
                    .on_click(
                        cx.listener(|this, _, window, cx| this.close_routine_panel(window, cx)),
                    )
                    .on_key_down(cx.listener(|this, event: &KeyDownEvent, window, cx| {
                        if matches!(event.keystroke.key.as_str(), "enter" | "space") {
                            this.close_routine_panel(window, cx);
                            window.prevent_default();
                            cx.stop_propagation();
                        }
                    }))
                    .child(
                        svg()
                            .path("notes-close.svg")
                            .size(design(16.))
                            .text_color(rgba((p.text << 8) | 191)),
                    ),
            );
        let panel_weak = cx.entity().downgrade();
        let bounds_canvas = canvas(
            move |bounds, _, cx| {
                let _ = panel_weak.update(cx, |this, _| {
                    this.routines.panel_bounds.set(Some(bounds));
                });
            },
            |_, _, _, _| {},
        )
        .absolute()
        .inset_0();
        div()
            .id("routines-panel")
            .role(Role::Dialog)
            .aria_label(title)
            .occlude()
            .absolute()
            .left(design(left))
            .top(design(top))
            .w(design(width))
            .max_h(design(room))
            .flex()
            .flex_col()
            .rounded(design(24.))
            .bg(rgb(p.surface))
            .border(design(0.6))
            .border_color(rim)
            .shadow(vec![
                BoxShadow {
                    color: rgba(0x0000006b).into(),
                    offset: point(px(0.), px(30. * zoom)),
                    blur_radius: px(80. * zoom),
                    spread_radius: px(0.),
                    inset: false,
                },
                BoxShadow {
                    color: rgba(0x00000033).into(),
                    offset: point(px(0.), px(6. * zoom)),
                    blur_radius: px(18. * zoom),
                    spread_radius: px(0.),
                    inset: false,
                },
            ])
            .text_color(rgb(p.text))
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .child(bounds_canvas)
            .child(head)
            .child(
                div()
                    .id("routines-body")
                    .max_h(design(body_room))
                    .w_full()
                    .overflow_y_scroll()
                    .child(
                        div()
                            .w_full()
                            .p(design(10.))
                            .pt(design(0.))
                            .child(self.routine_panel_page(cx)),
                    ),
            )
            .into_any_element()
    }
}
