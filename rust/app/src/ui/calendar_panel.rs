use super::*;
use chrono::{Datelike, Duration as DateDuration, Local, NaiveDate, TimeZone};
use scoria::calendar::{Calendar, month_cells};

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
    Kind(String),
    Done(String, String, bool),
    Ics,
    Import,
    Export,
}

pub(super) struct CalendarUi {
    data: Calendar,
    day: NaiveDate,
    mode: String,
    editing: Option<String>,
    editor: bool,
    task: bool,
    ics: bool,
}
impl Default for CalendarUi {
    fn default() -> Self {
        Self {
            data: Calendar::default(),
            day: Local::now().date_naive(),
            mode: "day".into(),
            editing: None,
            editor: false,
            task: false,
            ics: false,
        }
    }
}
impl CalendarUi {
    pub(super) fn load(store: &Store) -> anyhow::Result<Self> {
        Ok(Self {
            data: Calendar::load(store)?,
            ..Self::default()
        })
    }
}

impl Scoria {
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
                    | CalendarCommand::Done(_, _, _)
                    | CalendarCommand::Import
            )
        {
            self.status =
                "This profile is read-only because a data file could not be loaded.".into();
            return;
        }
        match command {
            CalendarCommand::Cancel => {
                self.calendar.editor = false;
                self.calendar.ics = false;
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
            CalendarCommand::Edit(id) => {
                let item = id
                    .as_ref()
                    .and_then(|id| self.calendar.data.items.iter().find(|item| &item.id == id))
                    .cloned();
                self.calendar.editing = id;
                self.calendar.editor = true;
                self.calendar.ics = false;
                self.calendar.task = item.as_ref().is_some_and(|i| i.kind == "task");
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
                let data = json!({"title":self.input_text("event-title",cx),"kind":if self.calendar.task{"task"}else{"event"},"date":self.input_text("event-date",cx),"time":self.input_text("event-time",cx),"dur":duration,"place":self.input_text("event-place",cx),"zone":zone,"note":self.input_text("event-note",cx),"rule":rule});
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
                let mut next = self.calendar.data.clone();
                next.delete(&id);
                match next.save(&self.store) {
                    Ok(()) => {
                        self.calendar.data = next;
                        self.calendar.editor = false;
                    }
                    Err(e) => self.status = e.to_string(),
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
            }
            CalendarCommand::Export => match self.calendar.data.export_ics() {
                Ok(text) => {
                    cx.write_to_clipboard(ClipboardItem::new_string(text));
                    self.status = "Calendar copied as iCalendar.".into();
                }
                Err(e) => self.status = e.to_string(),
            },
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
                        .flex_col()
                        .child(
                            div()
                                .text_size(design(32.))
                                .font_weight(FontWeight::BOLD)
                                .child(title),
                        )
                        .child(self.hint(cal.day.format("%A, %-d %B %Y").to_string())),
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
                        .child(self.calendar_button(
                            "calendar-today",
                            "Today",
                            CalendarCommand::Today,
                            cx,
                        ))
                        .child(self.calendar_button(
                            "calendar-prev",
                            "‹",
                            CalendarCommand::Shift(-if cal.mode == "month" { 28 } else { 1 }),
                            cx,
                        ))
                        .child(self.calendar_button(
                            "calendar-next",
                            "›",
                            CalendarCommand::Shift(if cal.mode == "month" { 28 } else { 1 }),
                            cx,
                        ))
                        .child(self.calendar_button(
                            "calendar-import",
                            "⇩",
                            CalendarCommand::Ics,
                            cx,
                        ))
                        .child(self.calendar_button(
                            "calendar-add",
                            "+",
                            CalendarCommand::Edit(None),
                            cx,
                        )),
                )
                .into_any_element(),
        ];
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
                                div()
                                    .flex_1()
                                    .rounded(design(14.))
                                    .when(day == cal.day, |s| {
                                        s.bg(rgb(p.raised))
                                            .border(design(1.))
                                            .border_color(rgb(p.border))
                                    })
                                    .child(self.calendar_button(
                                        format!("strip-{day}"),
                                        format!("{}\n{}", day.day(), day.format("%a")),
                                        CalendarCommand::Select(day),
                                        cx,
                                    ))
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
        let events = cal
            .data
            .events(start, start + span * 86_400_000)
            .unwrap_or_default();
        if cal.mode == "tasks" {
            for task in cal.data.items.iter().filter(|i| i.kind == "task") {
                body.push(
                    div()
                        .flex()
                        .items_center()
                        .justify_between()
                        .border_b(design(1.))
                        .border_color(rgb(p.border))
                        .py(design(10.))
                        .child(self.calendar_button(
                            format!("task-done-{}", task.id),
                            if task.done { "☑" } else { "☐" },
                            CalendarCommand::Done(task.id.clone(), String::new(), !task.done),
                            cx,
                        ))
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
                    .child(self.hint("Nothing planned for this day"))
                    .into_any_element(),
            );
        } else {
            for event in events {
                body.push(
                    div()
                        .flex()
                        .justify_between()
                        .items_center()
                        .py(design(12.))
                        .border_b(design(1.))
                        .border_color(rgb(p.border))
                        .child(self.hint(if event.all_day {
                            "All day".into()
                        } else {
                            Local
                                .timestamp_millis_opt(event.start)
                                .single()
                                .map(|d| d.format("%H:%M").to_string())
                                .unwrap_or_default()
                        }))
                        .child(self.calendar_button(
                            format!("event-{}-{}", event.id, event.key),
                            event.title,
                            CalendarCommand::Edit(Some(event.id)),
                            cx,
                        ))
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
}
