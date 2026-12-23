use super::*;
use chrono::{Datelike, Duration as DateDuration, Local, NaiveDate, TimeZone};
use scoria::calendar::{Calendar, DueReminder, fetch_feed, month_cells, parse_day, reminder_words};
use std::time::Instant;

const FEED_REFRESH: std::time::Duration = std::time::Duration::from_secs(30 * 60);

#[derive(Clone)]
pub enum CalendarCommand {
    Cancel,
    Shift(i64),
    Today,
    Select(NaiveDate),
    Mode(String),
    Edit(Option<String>),
    Save,
    Delete(String),
    Restore(Value),
    Kind(String),
    EditRemind(Option<i64>),
    Done(String, String, bool),
    Ics,
    Import,
    ChooseFile,
    Export,
    FeedOpen,
    FeedMode(bool),
    FeedSubmit,
    FeedRefresh(String),
    FeedToggle(String),
    FeedRemove(String),
    Snooze(String, String, i64),
    ReminderDone(String, String),
    ReminderShow(String, String),
    ReminderClose(String, String),
}

pub(super) struct CalendarUi {
    data: Calendar,
    store: Option<Store>,
    day: NaiveDate,
    mode: String,
    editing: Option<String>,
    editor: bool,
    task: bool,
    edit_remind: Option<i64>,
    ics: bool,
    feed_open: bool,
    feed_copy: bool,
    feed_busy: bool,
    feed_error: String,
    feed_last_refresh: Instant,
    pub(super) reminders: Vec<DueReminder>,
    last_deleted: Option<Value>,
    pub(super) reminder_error: String,
}
impl Default for CalendarUi {
    fn default() -> Self {
        Self {
            data: Calendar::default(),
            store: None,
            day: Local::now().date_naive(),
            mode: "day".into(),
            editing: None,
            editor: false,
            task: false,
            edit_remind: None,
            ics: false,
            feed_open: false,
            feed_copy: false,
            feed_busy: false,
            feed_error: String::new(),
            feed_last_refresh: Instant::now()
                .checked_sub(FEED_REFRESH)
                .unwrap_or_else(Instant::now),
            reminders: Vec::new(),
            last_deleted: None,
            reminder_error: String::new(),
        }
    }
}
impl CalendarUi {
    pub(super) fn load(store: &Store) -> anyhow::Result<Self> {
        Ok(Self {
            data: Calendar::load(store)?,
            store: Some(store.clone()),
            ..Self::default()
        })
    }
}

impl Scoria {
    /// Source calendar reminder tick: read the shared store, fire due reminders
    /// once, persist sent/snoozed state, and deliver system notifications.
    pub(super) fn calendar_reminder_tick(
        &mut self,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> anyhow::Result<()> {
        let Some(store) = self.calendar.store.clone() else {
            return Ok(());
        };
        let now = chrono::Utc::now().timestamp_millis();
        let mut data = Calendar::load(&store)?;
        let due = data.fire_reminders(now);
        if !due.is_empty() {
            data.save(&store)?;
            self.calendar.data = data;
            let dictionary = self.dictionaries.clone();
            // Source desktop/calendar.js: with the window on screen and in
            // front, the app shows its own card and does not repeat it as a
            // system notification. Away from the front, the system says it.
            let in_front = window.is_visible() && window.is_window_active();
            let mut shown = false;
            for card in &due {
                if !self
                    .calendar
                    .reminders
                    .iter()
                    .any(|one| one.key == card.key)
                {
                    self.calendar.reminders.push(card.clone());
                }
                if in_front {
                    shown = true;
                    continue;
                }
                let note = scoria::calendar::reminder_notification(&dictionary, card, now);
                if let Err(error) = self.notifications.native.show(note) {
                    self.calendar.reminder_error = error.to_string();
                } else {
                    shown = true;
                }
            }
            if shown {
                self.calendar.reminder_error.clear();
            }
            cx.notify();
        }
        if self.calendar.feed_last_refresh.elapsed() >= FEED_REFRESH {
            self.refresh_all_feeds(cx);
        }
        Ok(())
    }

    fn refresh_all_feeds(&mut self, cx: &mut Context<Self>) {
        if self.calendar.feed_busy {
            return;
        }
        let Some(store) = self.calendar.store.clone() else {
            return;
        };
        let feeds = match Calendar::load(&store) {
            Ok(calendar) => calendar.enabled_feeds(),
            Err(error) => {
                self.status = error.to_string();
                return;
            }
        };
        self.calendar.feed_last_refresh = Instant::now();
        if feeds.is_empty() {
            return;
        }
        self.calendar.feed_busy = true;
        let task = cx.background_executor().spawn(async move {
            feeds
                .into_iter()
                .map(|(id, url)| (id, fetch_feed(&url)))
                .collect::<Vec<_>>()
        });
        cx.spawn(async move |this, cx| {
            let results = task.await;
            let _ = this.update(cx, |this, cx| {
                this.calendar.feed_busy = false;
                if this.read_only {
                    cx.notify();
                    return;
                }
                match Calendar::load(&store) {
                    Ok(mut next) => {
                        for (id, result) in results {
                            next.refresh_feed_with(&id, result);
                        }
                        match next.save(&store) {
                            Ok(()) => {
                                this.calendar.data = next;
                            }
                            Err(error) => {
                                this.status = format!("Could not save calendar feeds: {error}");
                            }
                        }
                    }
                    Err(error) => this.status = error.to_string(),
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn feed_error_text(&self, code: &str) -> String {
        let key = format!("cal.feeds.err.{code}");
        let text = self.t(&key);
        if text == key {
            self.t("cal.feeds.err.fetch")
        } else {
            text
        }
    }

    pub(super) fn open_calendar_pill(
        &mut self,
        id: &str,
        key: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Ok(fresh) = Calendar::load(&self.store) {
            self.calendar.data = fresh;
        }
        let item = self
            .calendar
            .data
            .items
            .iter()
            .find(|item| item.id == id)
            .cloned();
        self.settings = None;
        self.overlay = None;
        self.view = "calendar".into();
        if let Some(item) = item {
            let day = if key.chars().count() >= 10 {
                parse_day(&key.chars().take(10).collect::<String>())
            } else {
                None
            }
            .or_else(|| item.date.as_deref().and_then(parse_day));
            if let Some(day) = day {
                self.calendar.day = day;
            }
            self.calendar_command(CalendarCommand::Edit(Some(id.to_owned())), window, cx);
        }
    }

    /// Notification-click and reminder-card entry point for `calendar:` keys.
    pub(super) fn open_calendar_reminder(
        &mut self,
        key: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some((id, occurrence)) = scoria::notifications::calendar_target(key) else {
            return false;
        };
        let exists = self.calendar.data.items.iter().any(|item| item.id == id)
            || Calendar::load(&self.store)
                .map(|calendar| calendar.items.iter().any(|item| item.id == id))
                .unwrap_or(false);
        if !exists {
            return false;
        }
        if let Ok(fresh) = Calendar::load(&self.store) {
            self.calendar.data = fresh;
        }
        self.settings = None;
        self.overlay = None;
        self.view = "calendar".into();
        self.calendar
            .reminders
            .retain(|reminder| !(reminder.id == id && reminder.occurrence == occurrence));
        if let Some(day) = occurrence.split('T').next().and_then(parse_day) {
            self.calendar.day = day;
        }
        self.calendar_command(CalendarCommand::Edit(Some(id)), window, cx);
        true
    }

    fn apply_calendar(&mut self, next: Calendar, store: &Store) -> bool {
        if self.read_only {
            return false;
        }
        match next.save(store) {
            Ok(()) => {
                self.calendar.data = next;
                true
            }
            Err(error) => {
                self.status = error.to_string();
                false
            }
        }
    }

    fn refresh_feed(&mut self, id: &str, cx: &mut Context<Self>) {
        if self.calendar.feed_busy {
            return;
        }
        let Some(store) = self.calendar.store.clone() else {
            return;
        };
        let Some(url) = self
            .calendar
            .data
            .feeds
            .iter()
            .find(|feed| feed.get("id").and_then(Value::as_str) == Some(id))
            .and_then(|feed| feed.get("url"))
            .and_then(Value::as_str)
            .map(str::to_owned)
        else {
            return;
        };
        self.calendar.feed_busy = true;
        let id = id.to_owned();
        let task = cx
            .background_executor()
            .spawn(async move { fetch_feed(&url) });
        cx.spawn(async move |this, cx| {
            let fetched = task.await;
            let _ = this.update(cx, |this, cx| {
                this.calendar.feed_busy = false;
                if this.read_only {
                    cx.notify();
                    return;
                }
                match Calendar::load(&store) {
                    Ok(mut next) => {
                        next.refresh_feed_with(&id, fetched);
                        if this.apply_calendar(next, &store) {
                            cx.notify();
                        }
                    }
                    Err(error) => this.status = error.to_string(),
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn choose_calendar_file(&mut self, cx: &mut Context<Self>) {
        if self.read_only || self.calendar.feed_busy {
            return;
        }
        let Some(store) = self.calendar.store.clone() else {
            return;
        };
        let paths = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: false,
            prompt: Some(self.t("cal.feeds.file").into()),
        });
        cx.spawn(async move |this, cx| {
            let path = match paths.await {
                Ok(Ok(Some(mut paths))) => paths.pop(),
                Ok(Ok(None)) => None,
                error => {
                    let _ = this.update(cx, |this, cx| {
                        this.status = format!("Could not open file picker: {error:?}");
                        cx.notify();
                    });
                    return;
                }
            };
            let Some(path) = path else { return };
            let _ = this.update(cx, |this, cx| {
                this.calendar.feed_busy = true;
                cx.notify();
            });
            let task = cx.background_executor().spawn(async move {
                let mut calendar = match Calendar::load(&store) {
                    Ok(calendar) => calendar,
                    Err(error) => {
                        return (None, json!({"error": "read", "detail": error.to_string()}));
                    }
                };
                let answer = calendar.import_ics_file(&path);
                if answer.get("error").is_none()
                    && let Err(error) = calendar.save(&store)
                {
                    return (None, json!({"error": "read", "detail": error.to_string()}));
                }
                ((answer.get("error").is_none()).then_some(calendar), answer)
            });
            let (calendar, answer) = task.await;
            let _ = this.update(cx, |this, cx| {
                this.calendar.feed_busy = false;
                if let Some(next) = calendar {
                    this.calendar.data = next;
                    let added = answer["added"].as_u64().unwrap_or(0);
                    let template = this.t("cal.feeds.copied");
                    this.status = template.replace("{n}", &added.to_string());
                } else if let Some(code) = answer.get("error").and_then(Value::as_str) {
                    this.calendar.feed_error = this.feed_error_text(code);
                }
                cx.notify();
            });
        })
        .detach();
    }

    pub(super) fn calendar_command(
        &mut self,
        command: CalendarCommand,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.read_only
            && matches!(
                &command,
                CalendarCommand::Save
                    | CalendarCommand::Delete(_)
                    | CalendarCommand::Restore(_)
                    | CalendarCommand::Done(_, _, _)
                    | CalendarCommand::ReminderDone(_, _)
                    | CalendarCommand::Import
                    | CalendarCommand::ChooseFile
                    | CalendarCommand::FeedSubmit
                    | CalendarCommand::FeedRefresh(_)
                    | CalendarCommand::FeedToggle(_)
                    | CalendarCommand::FeedRemove(_)
                    | CalendarCommand::Snooze(_, _, _)
            )
        {
            self.status =
                "This profile is read-only because a data file could not be loaded.".into();
            return;
        }
        // Another window or the agent tool may have changed the shared store.
        if let Ok(fresh) = Calendar::load(&self.store) {
            self.calendar.data = fresh;
        }
        match command {
            CalendarCommand::Cancel => {
                self.calendar.editor = false;
                self.calendar.ics = false;
                self.calendar.feed_open = false;
                self.calendar.feed_error.clear();
            }
            CalendarCommand::Shift(delta) => {
                if let Some(day) = self
                    .calendar
                    .day
                    .checked_add_signed(DateDuration::days(delta))
                {
                    self.calendar.day = day;
                }
            }
            CalendarCommand::Today => self.calendar.day = Local::now().date_naive(),
            CalendarCommand::Select(day) => self.calendar.day = day,
            CalendarCommand::Mode(mode) => self.calendar.mode = mode,
            CalendarCommand::Kind(kind) => self.calendar.task = kind == "task",
            CalendarCommand::EditRemind(minutes) => self.calendar.edit_remind = minutes,
            CalendarCommand::Edit(id) => {
                let item = id
                    .as_ref()
                    .and_then(|id| self.calendar.data.items.iter().find(|item| &item.id == id))
                    .cloned();
                self.calendar.editing = id;
                self.calendar.editor = true;
                self.calendar.ics = false;
                self.calendar.feed_open = false;
                self.calendar.feed_error.clear();
                self.calendar.task = item.as_ref().is_some_and(|i| i.kind == "task");
                self.calendar.edit_remind = item.as_ref().and_then(|i| i.remind);
                let values = if let Some(item) = item {
                    vec![
                        ("event-title", item.title),
                        ("event-date", item.date.unwrap_or_default()),
                        ("event-time", item.time.unwrap_or_default()),
                        ("event-duration", item.dur.unwrap_or(60).to_string()),
                        ("event-place", item.place.unwrap_or_default()),
                        (
                            "event-zone",
                            item.zone.as_str().unwrap_or("local").to_owned(),
                        ),
                        (
                            "event-repeat",
                            item.rule.map(|r| r.freq).unwrap_or_default(),
                        ),
                        ("event-note", item.note.unwrap_or_default()),
                    ]
                } else {
                    vec![
                        ("event-title", String::new()),
                        ("event-date", self.calendar.day.to_string()),
                        ("event-time", String::new()),
                        ("event-duration", "60".into()),
                        ("event-place", String::new()),
                        ("event-zone", "local".into()),
                        ("event-repeat", String::new()),
                        ("event-note", String::new()),
                    ]
                };
                for (key, value) in values {
                    self.inputs[key].update(cx, |i, cx| i.set_text(value, window, cx));
                }
            }
            CalendarCommand::Save => {
                let repeat = self.input_text("event-repeat", cx).trim().to_lowercase();
                if !repeat.is_empty()
                    && !matches!(repeat.as_str(), "daily" | "weekly" | "monthly" | "yearly")
                {
                    self.status = "Repeat must be daily, weekly, monthly, yearly, or empty.".into();
                    return;
                }
                let duration = match self.input_text("event-duration", cx).parse::<i64>() {
                    Ok(n) if n > 0 => n,
                    _ => {
                        self.status = "Duration must be a positive number of minutes.".into();
                        return;
                    }
                };
                let existing = self
                    .calendar
                    .editing
                    .as_ref()
                    .and_then(|id| self.calendar.data.items.iter().find(|item| &item.id == id));
                let rule = if repeat.is_empty() {
                    Value::Null
                } else if let Some(rule) = existing
                    .and_then(|item| item.rule.as_ref())
                    .filter(|rule| rule.freq == repeat)
                {
                    serde_json::to_value(rule).unwrap_or(Value::Null)
                } else {
                    json!({"freq":repeat})
                };
                let zone_text = self.input_text("event-zone", cx);
                let zone = existing
                    .filter(|item| item.zone.as_str().unwrap_or("local") == zone_text)
                    .map(|item| item.zone.clone())
                    .unwrap_or_else(|| json!(zone_text));
                let remind = self.calendar.edit_remind;
                let data = json!({"title":self.input_text("event-title",cx),"kind":if self.calendar.task{"task"}else{"event"},"date":self.input_text("event-date",cx),"time":self.input_text("event-time",cx),"dur":duration,"place":self.input_text("event-place",cx),"zone":zone,"note":self.input_text("event-note",cx),"rule":rule,"remind":remind});
                let mut next = self.calendar.data.clone();
                let result = if let Some(id) = &self.calendar.editing {
                    next.update(id, &data)
                } else {
                    next.add(data).map(|_| ())
                }
                .and_then(|()| next.save(&self.store));
                match result {
                    Ok(()) => {
                        self.calendar.data = next;
                        self.calendar.editor = false;
                        self.status.clear();
                    }
                    Err(e) => self.status = e.to_string(),
                }
            }
            CalendarCommand::Delete(id) => {
                let deleted = self
                    .calendar
                    .data
                    .items
                    .iter()
                    .find(|item| item.id == id)
                    .and_then(|item| serde_json::to_value(item).ok());
                let mut next = self.calendar.data.clone();
                next.delete(&id);
                match next.save(&self.store) {
                    Ok(()) => {
                        self.calendar.data = next;
                        self.calendar.editor = false;
                        self.calendar.last_deleted = deleted;
                        self.status = self.t("cal.removed");
                    }
                    Err(e) => self.status = e.to_string(),
                }
            }
            CalendarCommand::Restore(data) => {
                let store = self.store.clone();
                let mut next = self.calendar.data.clone();
                match next.restore(&data) {
                    Ok(_) => {
                        if self.apply_calendar(next, &store) {
                            self.calendar.last_deleted = None;
                            self.calendar.editor = false;
                            self.status.clear();
                        }
                    }
                    Err(error) => self.status = error.to_string(),
                }
            }
            CalendarCommand::Done(id, key, done) => {
                let mut next = self.calendar.data.clone();
                match next
                    .set_done(&id, &key, done)
                    .and_then(|()| next.save(&self.store))
                {
                    Ok(()) => self.calendar.data = next,
                    Err(e) => self.status = e.to_string(),
                }
            }
            CalendarCommand::Ics => {
                self.calendar.ics = true;
                self.calendar.editor = false;
                self.calendar.feed_open = false;
                self.calendar.feed_error.clear();
            }
            CalendarCommand::Export => match self.calendar.data.export_ics() {
                Ok(text) => {
                    cx.write_to_clipboard(ClipboardItem::new_string(text));
                    self.status = "Calendar copied as iCalendar.".into();
                }
                Err(e) => self.status = e.to_string(),
            },
            CalendarCommand::ChooseFile => self.choose_calendar_file(cx),
            CalendarCommand::Import => {
                let text = self.input_text("calendar-ics", cx);
                let mut next = self.calendar.data.clone();
                match next.import_ics(&text).and_then(|report| {
                    next.save(&self.store)?;
                    Ok(report)
                }) {
                    Ok(report) => {
                        self.calendar.data = next;
                        self.calendar.ics = false;
                        self.status = format!(
                            "Imported {} entries; {} duplicates; {} skipped. {}",
                            report.added,
                            report.duplicates,
                            report.skipped,
                            report.warnings.join(" ")
                        );
                    }
                    Err(e) => self.status = e.to_string(),
                }
            }
            CalendarCommand::FeedOpen => {
                self.calendar.feed_open = true;
                self.calendar.editor = false;
                self.calendar.ics = false;
                self.calendar.feed_error.clear();
                self.inputs["calendar-ics"]
                    .update(cx, |input, cx| input.set_external_text(String::new(), cx));
            }
            CalendarCommand::FeedMode(copy) => self.calendar.feed_copy = copy,
            CalendarCommand::FeedSubmit => {
                let url = self.input_text("calendar-ics", cx);
                if url.trim().is_empty() {
                    self.calendar.feed_error = self.feed_error_text("address");
                    cx.notify();
                    return;
                }
                if self.calendar.feed_busy {
                    return;
                }
                let copy = self.calendar.feed_copy;
                let data = json!({"url": url.clone(), "copy": copy});
                let store = self.store.clone();
                self.calendar.feed_busy = true;
                self.calendar.feed_error.clear();
                let task = cx
                    .background_executor()
                    .spawn(async move { fetch_feed(&url) });
                cx.spawn(async move |this, cx| {
                    let fetched = task.await;
                    let _ = this.update(cx, |this, cx| {
                        this.calendar.feed_busy = false;
                        match Calendar::load(&store) {
                            Ok(mut next) => {
                                let answer = next.add_feed_with(&data, fetched);
                                if let Some(code) = answer.get("error").and_then(Value::as_str) {
                                    this.calendar.feed_error = this.feed_error_text(code);
                                    this.calendar.data = next;
                                } else if this.apply_calendar(next, &store) {
                                    this.calendar.feed_error.clear();
                                    this.inputs["calendar-ics"].update(cx, |input, cx| {
                                        input.set_external_text(String::new(), cx)
                                    });
                                    if copy {
                                        let added = answer["added"].as_u64().unwrap_or(0);
                                        let template = this.t("cal.feeds.copied");
                                        this.status = template.replace("{n}", &added.to_string());
                                    }
                                }
                            }
                            Err(error) => this.status = error.to_string(),
                        }
                        cx.notify();
                    });
                })
                .detach();
            }
            CalendarCommand::FeedRefresh(id) => self.refresh_feed(&id, cx),
            CalendarCommand::FeedToggle(id) => {
                let store = self.store.clone();
                let mut next = self.calendar.data.clone();
                let on = next
                    .feeds
                    .iter()
                    .find(|feed| feed.get("id").and_then(Value::as_str) == Some(id.as_str()))
                    .and_then(|feed| feed.get("on"))
                    .is_some_and(scoria::localization::js_truthy);
                let answer = next.update_feed(&id, &json!({"on": !on}));
                if answer.get("error").is_none() {
                    let _ = self.apply_calendar(next, &store);
                }
            }
            CalendarCommand::FeedRemove(id) => {
                let store = self.store.clone();
                let mut next = self.calendar.data.clone();
                let _ = next.remove_feed(&id);
                let _ = self.apply_calendar(next, &store);
            }
            CalendarCommand::Snooze(id, occurrence, minutes) => {
                let store = self.store.clone();
                let mut next =
                    Calendar::load(&store).unwrap_or_else(|_| self.calendar.data.clone());
                let now = chrono::Utc::now().timestamp_millis();
                match next.snooze(&id, &occurrence, minutes as f64, now) {
                    Ok(true) => {
                        if self.apply_calendar(next, &store) {
                            self.calendar
                                .reminders
                                .retain(|card| !(card.id == id && card.occurrence == occurrence));
                        }
                    }
                    Ok(false) => self.calendar.reminder_error = self.t("cal.feeds.err.none"),
                    Err(error) => self.calendar.reminder_error = error.to_string(),
                }
            }
            CalendarCommand::ReminderDone(id, occurrence) => {
                let store = self.store.clone();
                let mut next =
                    Calendar::load(&store).unwrap_or_else(|_| self.calendar.data.clone());
                if let Err(error) = next.set_done(&id, &occurrence, true) {
                    self.calendar.reminder_error = error.to_string();
                } else if self.apply_calendar(next, &store) {
                    self.calendar
                        .reminders
                        .retain(|card| !(card.id == id && card.occurrence == occurrence));
                }
            }
            CalendarCommand::ReminderShow(id, occurrence) => {
                self.calendar
                    .reminders
                    .retain(|card| !(card.id == id && card.occurrence == occurrence));
                if let Some(day) = occurrence.split('T').next().and_then(parse_day) {
                    self.calendar.day = day;
                }
                self.settings = None;
                self.overlay = None;
                self.view = "calendar".into();
                self.calendar_command(CalendarCommand::Edit(Some(id)), window, cx);
                return;
            }
            CalendarCommand::ReminderClose(id, occurrence) => {
                self.calendar
                    .reminders
                    .retain(|card| !(card.id == id && card.occurrence == occurrence));
            }
        }
        cx.notify();
    }
    fn calendar_button(
        &self,
        id: impl Into<SharedString>,
        label: impl Into<SharedString>,
        command: CalendarCommand,
        cx: &Context<Self>,
    ) -> AnyElement {
        self.button(id, label, Command::Calendar(command), cx)
    }
    pub(super) fn calendar_view(&self, cx: &Context<Self>) -> AnyElement {
        let p = self.palette();
        let cal = &self.calendar;
        let loaded = cal
            .store
            .as_ref()
            .and_then(|store| Calendar::load(store).ok());
        let data = loaded.as_ref().unwrap_or(&cal.data);
        if cal.feed_open {
            return self.calendar_feeds(cx);
        }
        if cal.editor {
            return self.calendar_editor(cx);
        }
        if cal.ics {
            return div()
                .p(design(32.))
                .flex()
                .flex_col()
                .gap(design(16.))
                .child(self.label("Import iCalendar"))
                .child(self.hint(
                    "Paste an .ics calendar. Existing entries with the same source UID are kept.",
                ))
                .child(self.field("calendar-ics", 360.))
                .child(
                    div()
                        .flex()
                        .child(self.calendar_button(
                            "import-ics",
                            "Import",
                            CalendarCommand::Import,
                            cx,
                        ))
                        .child(self.calendar_button(
                            "export-ics",
                            "Copy calendar as .ics",
                            CalendarCommand::Export,
                            cx,
                        ))
                        .child(self.calendar_button(
                            "choose-ics-file",
                            self.t("cal.feeds.file"),
                            CalendarCommand::ChooseFile,
                            cx,
                        ))
                        .child(self.calendar_button(
                            "ics-back",
                            "Back",
                            CalendarCommand::Cancel,
                            cx,
                        )),
                )
                .into_any_element();
        }
        let title = if cal.day == Local::now().date_naive() {
            "Today".to_owned()
        } else {
            cal.day.format("%B %-d").to_string()
        };
        let mut body = vec![
            div()
                .flex()
                .items_center()
                .justify_between()
                .gap(design(12.))
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap(design(12.))
                        .child(
                            svg()
                                .path("calendar.svg")
                                .size(design(28.))
                                .text_color(rgb(0xff4d57)),
                        )
                        .child(
                            div()
                                .flex()
                                .flex_col()
                                .child(
                                    div()
                                        .text_size(design(32.))
                                        .font_weight(FontWeight::BOLD)
                                        .child(title),
                                )
                                .child(self.hint(cal.day.format("%A, %-d %B %Y").to_string())),
                        ),
                )
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap(design(8.))
                        .child(
                            div()
                                .flex()
                                .bg(rgb(p.raised))
                                .rounded(design(14.))
                                .children(
                                    [
                                        ("day", "Day"),
                                        ("three", "3 days"),
                                        ("week", "Week"),
                                        ("month", "Month"),
                                        ("tasks", "Tasks"),
                                    ]
                                    .into_iter()
                                    .map(|(mode, name)| {
                                        self.calendar_button(
                                            format!("calendar-{mode}"),
                                            name,
                                            CalendarCommand::Mode(mode.into()),
                                            cx,
                                        )
                                    }),
                                ),
                        )
                        .child(
                            div()
                                .id("calendar-today")
                                .role(Role::Button)
                                .px(design(12.))
                                .h(design(30.))
                                .rounded_full()
                                .bg(rgb(p.raised))
                                .flex()
                                .items_center()
                                .text_size(design(13.))
                                .font_weight(FontWeight::MEDIUM)
                                .cursor_pointer()
                                .child("Today")
                                .on_click(cx.listener(|this, _, window, cx| {
                                    this.command(
                                        Command::Calendar(CalendarCommand::Today),
                                        window,
                                        cx,
                                    )
                                })),
                        )
                        .child(
                            div()
                                .id("calendar-prev")
                                .role(Role::Button)
                                .size(design(30.))
                                .rounded_full()
                                .bg(rgb(p.raised))
                                .flex()
                                .items_center()
                                .justify_center()
                                .cursor_pointer()
                                .child(
                                    svg()
                                        .path("ask-back.svg")
                                        .size(design(13.))
                                        .text_color(rgb(p.text)),
                                )
                                .on_click(cx.listener(move |this, _, window, cx| {
                                    let step = if this.calendar.mode == "month" { 28 } else { 1 };
                                    this.command(
                                        Command::Calendar(CalendarCommand::Shift(-step)),
                                        window,
                                        cx,
                                    )
                                })),
                        )
                        .child(
                            div()
                                .id("calendar-next")
                                .role(Role::Button)
                                .size(design(30.))
                                .rounded_full()
                                .bg(rgb(p.raised))
                                .flex()
                                .items_center()
                                .justify_center()
                                .cursor_pointer()
                                .child(
                                    svg()
                                        .path("ask-next.svg")
                                        .size(design(13.))
                                        .text_color(rgb(p.text)),
                                )
                                .on_click(cx.listener(move |this, _, window, cx| {
                                    let step = if this.calendar.mode == "month" { 28 } else { 1 };
                                    this.command(
                                        Command::Calendar(CalendarCommand::Shift(step)),
                                        window,
                                        cx,
                                    )
                                })),
                        )
                        .child(
                            div()
                                .id("calendar-feeds")
                                .role(Role::Button)
                                .size(design(30.))
                                .rounded_full()
                                .bg(rgb(p.raised))
                                .flex()
                                .items_center()
                                .justify_center()
                                .cursor_pointer()
                                .aria_label(self.t("cal.feeds.title"))
                                .child(
                                    svg()
                                        .path("approval-globe.svg")
                                        .size(design(14.))
                                        .text_color(rgb(p.muted)),
                                )
                                .on_click(cx.listener(|this, _, window, cx| {
                                    this.command(
                                        Command::Calendar(CalendarCommand::FeedOpen),
                                        window,
                                        cx,
                                    )
                                })),
                        )
                        .child(
                            div()
                                .id("calendar-import")
                                .role(Role::Button)
                                .size(design(30.))
                                .rounded_full()
                                .bg(rgb(p.raised))
                                .flex()
                                .items_center()
                                .justify_center()
                                .cursor_pointer()
                                .child(
                                    svg()
                                        .path("message-download.svg")
                                        .size(design(14.))
                                        .text_color(rgb(p.muted)),
                                )
                                .on_click(cx.listener(|this, _, window, cx| {
                                    this.command(
                                        Command::Calendar(CalendarCommand::Ics),
                                        window,
                                        cx,
                                    )
                                })),
                        )
                        .child(
                            div()
                                .id("calendar-add")
                                .role(Role::Button)
                                .size(design(30.))
                                .rounded_full()
                                .bg(rgb(p.text))
                                .text_color(rgb(p.surface))
                                .flex()
                                .items_center()
                                .justify_center()
                                .cursor_pointer()
                                .child(
                                    svg()
                                        .path("composer-plus.svg")
                                        .size(design(14.))
                                        .text_color(rgb(p.surface)),
                                )
                                .on_click(cx.listener(|this, _, window, cx| {
                                    this.command(
                                        Command::Calendar(CalendarCommand::Edit(None)),
                                        window,
                                        cx,
                                    )
                                })),
                        ),
                )
                .into_any_element(),
        ];
        if let Some(reminders) = self.calendar_reminders_view(cx) {
            body.push(reminders);
        }
        if let Some(deleted) = &cal.last_deleted {
            body.push(
                div()
                    .flex()
                    .items_center()
                    .gap(design(10.))
                    .p(design(10.))
                    .rounded(design(10.))
                    .bg(rgb(p.raised))
                    .child(self.hint(self.t("cal.removed")))
                    .child(self.calendar_button(
                        "undo-calendar-delete",
                        self.t("cal.undo"),
                        CalendarCommand::Restore(deleted.clone()),
                        cx,
                    ))
                    .into_any_element(),
            );
        }
        if cal.mode == "month" {
            if let Ok(cells) = month_cells(cal.day.year(), cal.day.month(), 1) {
                body.push(
                    div()
                        .grid()
                        .grid_cols(7)
                        .gap(design(4.))
                        .children(
                            ["Mon", "Tue", "Wed", "Thu", "Fri", "Sat", "Sun"]
                                .into_iter()
                                .map(|s| {
                                    div().p(design(8.)).child(self.hint(s)).into_any_element()
                                }),
                        )
                        .children(cells.into_iter().map(|cell| {
                            let date = cell.date;
                            div()
                                .id(SharedString::from(format!("day-{date}")))
                                .h(design(76.))
                                .p(design(8.))
                                .border(design(1.))
                                .border_color(rgb(p.border))
                                .rounded(design(10.))
                                .cursor_pointer()
                                .opacity(if cell.current_month { 1. } else { 0.4 })
                                .when(date == cal.day, |s| s.bg(rgb(p.raised)))
                                .on_click(cx.listener(move |this, _, w, cx| {
                                    this.command(
                                        Command::Calendar(CalendarCommand::Select(date)),
                                        w,
                                        cx,
                                    )
                                }))
                                .child(date.day().to_string())
                                .into_any_element()
                        }))
                        .into_any_element(),
                );
            }
        } else {
            body.push(
                div()
                    .flex()
                    .gap(design(8.))
                    .children(
                        (0..14)
                            .filter_map(|offset| {
                                cal.day.checked_add_signed(DateDuration::days(offset))
                            })
                            .map(|day| {
                                let selected = day == cal.day;
                                div()
                                    .flex_1()
                                    .rounded(design(14.))
                                    .py(design(6.))
                                    .min_h(design(52.))
                                    .when(selected, |s| {
                                        s.bg(rgb(p.raised))
                                            .border(design(1.))
                                            .border_color(rgb(p.border))
                                    })
                                    .child(
                                        div()
                                            .id(SharedString::from(format!("strip-{day}")))
                                            .role(Role::Button)
                                            .cursor_pointer()
                                            .flex()
                                            .flex_col()
                                            .items_center()
                                            .gap(design(2.))
                                            .on_click(cx.listener(move |this, _, window, cx| {
                                                this.command(
                                                    Command::Calendar(CalendarCommand::Select(day)),
                                                    window,
                                                    cx,
                                                )
                                            }))
                                            .child(
                                                div()
                                                    .text_size(design(15.))
                                                    .font_weight(FontWeight::SEMIBOLD)
                                                    .text_color(rgb(if selected {
                                                        0xff4d57
                                                    } else {
                                                        p.text
                                                    }))
                                                    .child(day.day().to_string()),
                                            )
                                            .child(self.hint(day.format("%a").to_string())),
                                    )
                                    .into_any_element()
                            }),
                    )
                    .into_any_element(),
            );
        }
        let span = match cal.mode.as_str() {
            "three" => 3,
            "week" => 7,
            "month" => 42,
            _ => 1,
        };
        let start = Local
            .from_local_datetime(&cal.day.and_hms_opt(0, 0, 0).unwrap_or_default())
            .earliest()
            .map(|d| d.timestamp_millis())
            .unwrap_or_default();
        let events = data
            .events(start, start + span * 86_400_000)
            .unwrap_or_default();
        if cal.mode == "tasks" {
            for task in data.items.iter().filter(|i| i.kind == "task") {
                body.push(
                    div()
                        .flex()
                        .items_center()
                        .justify_between()
                        .border_b(design(1.))
                        .border_color(rgb(p.border))
                        .py(design(10.))
                        .child(
                            div()
                                .id(SharedString::from(format!("task-done-{}", task.id)))
                                .role(Role::Button)
                                .size(design(18.))
                                .rounded(design(5.))
                                .border(design(1.))
                                .border_color(rgb(if task.done { p.accent } else { p.border }))
                                .bg(rgb(if task.done { p.accent } else { p.raised }))
                                .flex()
                                .items_center()
                                .justify_center()
                                .cursor_pointer()
                                .when(task.done, |s| {
                                    s.child(
                                        svg()
                                            .path("check.svg")
                                            .size(design(12.))
                                            .text_color(rgb(p.on_accent)),
                                    )
                                })
                                .on_click({
                                    let id = task.id.clone();
                                    let done = !task.done;
                                    cx.listener(move |this, _, window, cx| {
                                        this.command(
                                            Command::Calendar(CalendarCommand::Done(
                                                id.clone(),
                                                String::new(),
                                                done,
                                            )),
                                            window,
                                            cx,
                                        )
                                    })
                                }),
                        )
                        .child(self.calendar_button(
                            format!("task-{}", task.id),
                            task.title.clone(),
                            CalendarCommand::Edit(Some(task.id.clone())),
                            cx,
                        ))
                        .child(self.hint(task.date.clone().unwrap_or_default()))
                        .into_any_element(),
                );
            }
        } else if events.is_empty() {
            body.push(
                div()
                    .mt(design(10.))
                    .flex()
                    .flex_col()
                    .items_start()
                    .gap(design(12.))
                    .child(
                        div()
                            .px(design(14.))
                            .py(design(7.))
                            .rounded_full()
                            .bg(rgb(p.raised))
                            .border(design(1.))
                            .border_color(rgb(p.border))
                            .text_size(design(13.))
                            .text_color(rgb(p.muted))
                            .child("Good afternoon, nothing planned for today"),
                    )
                    .child(self.hint("Nothing planned for this day"))
                    .into_any_element(),
            );
        } else {
            for event in events {
                let when = if event.all_day {
                    self.t("cal.allDay")
                } else {
                    Local
                        .timestamp_millis_opt(event.start)
                        .single()
                        .map(|d| d.format("%H:%M").to_string())
                        .unwrap_or_default()
                };
                let title = if let Some(feed_id) = &event.feed {
                    let feed_name = data
                        .feeds
                        .iter()
                        .find(|feed| {
                            feed.get("id").and_then(Value::as_str) == Some(feed_id.as_str())
                        })
                        .and_then(|feed| feed.get("name"))
                        .and_then(Value::as_str)
                        .unwrap_or("");
                    let from = self.t("cal.card.from").replace("{name}", feed_name);
                    div()
                        .flex()
                        .flex_col()
                        .items_end()
                        .child(self.label(event.title.clone()))
                        .child(self.hint(from))
                        .into_any_element()
                } else {
                    self.calendar_button(
                        format!("event-{}-{}", event.id, event.key),
                        event.title.clone(),
                        CalendarCommand::Edit(Some(event.id.clone())),
                        cx,
                    )
                };
                body.push(
                    div()
                        .flex()
                        .justify_between()
                        .items_center()
                        .py(design(12.))
                        .border_b(design(1.))
                        .border_color(rgb(p.border))
                        .child(self.hint(when))
                        .child(title)
                        .into_any_element(),
                );
            }
        }
        div()
            .id("calendar-page")
            .flex_1()
            .overflow_y_scroll()
            .p(design(28.))
            .pt(design(52.))
            .flex()
            .flex_col()
            .gap(design(24.))
            .children(body)
            .into_any_element()
    }
    fn calendar_editor(&self, cx: &Context<Self>) -> AnyElement {
        let mut rows = vec![
            self.label(if self.calendar.editing.is_some() {
                "Edit entry"
            } else {
                "New entry"
            }),
            div()
                .flex()
                .child(self.calendar_button(
                    "kind-event",
                    "Event",
                    CalendarCommand::Kind("event".into()),
                    cx,
                ))
                .child(self.calendar_button(
                    "kind-task",
                    "Task",
                    CalendarCommand::Kind("task".into()),
                    cx,
                ))
                .into_any_element(),
        ];
        for (key, label) in [
            ("event-title", "Title"),
            ("event-date", "Date · YYYY-MM-DD"),
            ("event-time", "Time · HH:MM, empty for all day"),
            ("event-duration", "Duration · minutes"),
            ("event-zone", "Time zone · local or IANA name"),
            (
                "event-repeat",
                "Repeat · daily, weekly, monthly, yearly, or empty",
            ),
            ("event-place", "Place"),
            ("event-note", "Notes"),
        ] {
            rows.push(self.label(label));
            rows.push(self.field(key, if key == "event-note" { 100. } else { 48. }));
        }
        rows.push(self.label(self.t("cal.card.remind")));
        let current_remind = self.calendar.edit_remind;
        let options = [
            (None, self.t("cal.remind.none")),
            (Some(0), self.t("cal.remind.at")),
            (Some(10), self.t("cal.remind.minutes").replace("{n}", "10")),
            (Some(60), self.t("cal.remind.hours").replace("{n}", "1")),
        ];
        rows.push(
            div()
                .flex()
                .flex_wrap()
                .children(options.into_iter().map(|(minutes, label)| {
                    self.button_colored(
                        format!(
                            "remind-{}",
                            minutes.map_or_else(|| "none".to_owned(), |n| n.to_string())
                        ),
                        label,
                        Command::Calendar(CalendarCommand::EditRemind(minutes)),
                        if current_remind == minutes {
                            self.palette().text
                        } else {
                            self.palette().muted
                        },
                        cx,
                    )
                }))
                .into_any_element(),
        );
        rows.push(
            div()
                .flex()
                .child(self.calendar_button("save-event", "Save", CalendarCommand::Save, cx))
                .child(self.button(
                    "cancel-event",
                    "Cancel",
                    Command::Calendar(CalendarCommand::Cancel),
                    cx,
                ))
                .when_some(self.calendar.editing.clone(), |s, id| {
                    s.child(self.calendar_button(
                        "delete-event",
                        "Delete",
                        CalendarCommand::Delete(id),
                        cx,
                    ))
                })
                .into_any_element(),
        );
        div()
            .id("calendar-editor")
            .flex_1()
            .overflow_y_scroll()
            .p(design(32.))
            .flex()
            .flex_col()
            .gap(design(10.))
            .children(rows)
            .into_any_element()
    }
    pub(super) fn calendar_reminders_view(&self, cx: &Context<Self>) -> Option<AnyElement> {
        if self.calendar.reminders.is_empty() {
            return None;
        }
        let now = chrono::Utc::now().timestamp_millis();
        let mut cards = Vec::new();
        for card in &self.calendar.reminders {
            let (title, body) = reminder_words(&self.dictionaries, card, now);
            let mut foot = Vec::new();
            for (minutes, label) in [
                (5, self.t("cal.snoozeMin").replace("{n}", "5")),
                (10, self.t("cal.snoozeMin").replace("{n}", "10")),
                (30, self.t("cal.snoozeMin").replace("{n}", "30")),
                (60, self.t("cal.snoozeHour")),
            ] {
                foot.push(self.calendar_button(
                    format!("reminder-snooze-{minutes}-{}-{}", card.id, card.occurrence),
                    label,
                    CalendarCommand::Snooze(card.id.clone(), card.occurrence.clone(), minutes),
                    cx,
                ));
            }
            if card.kind == "task" {
                foot.push(self.calendar_button(
                    format!("reminder-done-{}-{}", card.id, card.occurrence),
                    self.t("cal.done"),
                    CalendarCommand::ReminderDone(card.id.clone(), card.occurrence.clone()),
                    cx,
                ));
            }
            foot.push(self.calendar_button(
                format!("reminder-show-{}-{}", card.id, card.occurrence),
                self.t("cal.show"),
                CalendarCommand::ReminderShow(card.id.clone(), card.occurrence.clone()),
                cx,
            ));
            foot.push(self.calendar_button(
                format!("reminder-close-{}-{}", card.id, card.occurrence),
                self.t("cal.close"),
                CalendarCommand::ReminderClose(card.id.clone(), card.occurrence.clone()),
                cx,
            ));
            cards.push(
                div()
                    .flex()
                    .flex_col()
                    .gap(design(8.))
                    .p(design(14.))
                    .rounded(design(14.))
                    .bg(rgb(self.palette().raised))
                    .child(self.label(title))
                    .when(!body.is_empty(), |el| el.child(self.hint(body)))
                    .child(div().flex().flex_wrap().children(foot))
                    .into_any_element(),
            );
        }
        Some(
            div()
                .flex()
                .flex_col()
                .gap(design(8.))
                .children(cards)
                .into_any_element(),
        )
    }
    fn calendar_feeds(&self, cx: &Context<Self>) -> AnyElement {
        let loaded = self
            .calendar
            .store
            .as_ref()
            .and_then(|store| Calendar::load(store).ok());
        let data = loaded.as_ref().unwrap_or(&self.calendar.data);
        let p = self.palette();
        let mut rows = vec![
            div()
                .flex()
                .justify_between()
                .items_center()
                .child(self.label(self.t("cal.feeds.title")))
                .child(self.calendar_button(
                    "feeds-back",
                    self.t("cal.prev"),
                    CalendarCommand::Cancel,
                    cx,
                ))
                .into_any_element(),
        ];
        if !self.calendar.feed_error.is_empty() {
            rows.push(self.hint(self.calendar.feed_error.clone()));
        }
        for feed in &data.feeds {
            let id = feed
                .get("id")
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_owned();
            let name = feed
                .get("name")
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_owned();
            let on = feed.get("on").is_some_and(scoria::localization::js_truthy);
            let error = feed.get("error").and_then(Value::as_str).unwrap_or("");
            let count = data.feed_entries(&id).len();
            let status = if error.is_empty() {
                self.t("cal.feeds.read").replace("{n}", &count.to_string())
            } else {
                format!("{} · {error}", self.t("cal.feeds.error"))
            };
            rows.push(
                div()
                    .flex()
                    .items_center()
                    .gap(design(8.))
                    .p(design(10.))
                    .rounded(design(12.))
                    .bg(rgb(p.raised))
                    .child(
                        div()
                            .id(SharedString::from(format!("feed-toggle-{id}")))
                            .role(Role::Button)
                            .size(design(22.))
                            .rounded_full()
                            .flex()
                            .items_center()
                            .justify_center()
                            .cursor_pointer()
                            .child(
                                div()
                                    .size(design(10.))
                                    .rounded_full()
                                    .when(on, |s| s.bg(rgb(p.accent)))
                                    .when(!on, |s| {
                                        s.border(design(1.5)).border_color(rgb(p.muted))
                                    }),
                            )
                            .on_click({
                                let id = id.clone();
                                cx.listener(move |this, _, window, cx| {
                                    this.command(
                                        Command::Calendar(CalendarCommand::FeedToggle(id.clone())),
                                        window,
                                        cx,
                                    )
                                })
                            }),
                    )
                    .child(
                        div()
                            .flex_1()
                            .flex()
                            .flex_col()
                            .child(self.label(name))
                            .child(self.hint(status)),
                    )
                    .child(self.calendar_button(
                        format!("feed-refresh-{id}"),
                        self.t("cal.feeds.refresh"),
                        CalendarCommand::FeedRefresh(id.clone()),
                        cx,
                    ))
                    .child(self.calendar_button(
                        format!("feed-remove-{id}"),
                        self.t("cal.feeds.remove"),
                        CalendarCommand::FeedRemove(id),
                        cx,
                    ))
                    .into_any_element(),
            );
        }
        rows.extend([
            self.hint(self.t("cal.feeds.placeholder")),
            self.field("calendar-ics", 48.),
            div()
                .flex()
                .gap(design(8.))
                .child(self.button_colored(
                    "feed-mode-sync",
                    self.t("cal.feeds.modeShow"),
                    Command::Calendar(CalendarCommand::FeedMode(false)),
                    if self.calendar.feed_copy {
                        p.muted
                    } else {
                        p.text
                    },
                    cx,
                ))
                .child(self.button_colored(
                    "feed-mode-copy",
                    self.t("cal.feeds.modeCopy"),
                    Command::Calendar(CalendarCommand::FeedMode(true)),
                    if self.calendar.feed_copy {
                        p.text
                    } else {
                        p.muted
                    },
                    cx,
                ))
                .into_any_element(),
            div()
                .flex()
                .items_center()
                .gap(design(8.))
                .child(self.calendar_button(
                    "feed-add",
                    self.t("cal.feeds.add"),
                    CalendarCommand::FeedSubmit,
                    cx,
                ))
                .child(self.calendar_button(
                    "feed-choose-file",
                    self.t("cal.feeds.file"),
                    CalendarCommand::ChooseFile,
                    cx,
                ))
                .when(self.calendar.feed_busy, |el| {
                    el.child(self.hint(self.t("cal.feeds.reading")))
                })
                .into_any_element(),
            self.hint(format!(
                "{} {} {}",
                self.t("cal.feeds.how.google.name"),
                self.t("cal.feeds.how.google"),
                self.t("cal.feeds.how.icloud.name")
            )),
            self.hint(self.t("cal.feeds.how.icloud")),
            self.hint(format!(
                "{} {}",
                self.t("cal.feeds.how.outlook.name"),
                self.t("cal.feeds.how.outlook")
            )),
        ]);
        div()
            .id("calendar-feeds-page")
            .flex_1()
            .overflow_y_scroll()
            .p(design(32.))
            .flex()
            .flex_col()
            .gap(design(12.))
            .text_color(rgb(p.text))
            .children(rows)
            .into_any_element()
    }
}
