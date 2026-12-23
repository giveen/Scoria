use super::*;
use scoria::pill_motion::{PillFrame, PillKind, PillTimeline};
use sha2::{Digest, Sha256};
use std::collections::BTreeSet;
use std::time::Instant;

#[derive(Default)]
pub(super) struct PillMotionState {
    seen: BTreeSet<(usize, PillKind)>,
    active: BTreeMap<(usize, PillKind), Instant>,
}

impl PillMotionState {
    pub fn reset(&mut self, messages: &[Value]) {
        self.seen.clear();
        self.active.clear();
        for (at, message) in messages.iter().enumerate() {
            let role = if message["role"] == "user" && message["routine"].is_object() {
                "routine"
            } else {
                message["role"].as_str().unwrap_or("")
            };
            if let Some(kind) = PillKind::from_role(role) {
                self.seen.insert((at, kind));
            }
        }
    }

    pub fn timeline(&mut self, at: usize, role: &str) -> Option<PillTimeline> {
        let kind = PillKind::from_role(role)?;
        let now = Instant::now();
        let expired: Vec<_> = self
            .active
            .iter()
            .filter(|(key, started)| {
                now.duration_since(**started).as_secs_f64() * 1000.
                    > PillTimeline::new(key.1).total_ms()
            })
            .map(|(key, _)| *key)
            .collect();
        for key in expired {
            self.active.remove(&key);
        }
        let key = (at, kind);
        if !self.seen.contains(&key) {
            self.seen.insert(key);
            self.active.insert(key, now);
            return Some(PillTimeline::new(kind));
        }
        self.active
            .contains_key(&key)
            .then(|| PillTimeline::new(kind))
    }
}

#[derive(Clone)]
pub enum NoteCommand {
    Layout(bool),
    EditText,
    EditRich,
    Format(scoria::note_edit::InlineFormat),
    Paragraph(scoria::note_edit::ParagraphStyle),
    CheckCurrent,
    ToggleCheck(String, usize),
    Add,
    Edit(String),
    Back,
    Done(String),
    Pin(String),
    Delete(String),
}
pub(super) struct NotesUi {
    data: Value,
    current: Option<String>,
    confirm: Option<String>,
    confirm_until: Option<std::time::Instant>,
    preview: bool,
    count: scoria::header_chrome::notes::BadgeCache,
}
impl Default for NotesUi {
    fn default() -> Self {
        Self {
            data: json!({"items":[],"next":1}),
            current: None,
            confirm: None,
            confirm_until: None,
            preview: false,
            count: scoria::header_chrome::notes::BadgeCache::default(),
        }
    }
}
impl Scoria {
    /// Snapshot the lease on the UI thread; all file/decrypt work belongs to the worker.
    pub(super) fn refresh_notes_count(&mut self, cx: &mut Context<Self>) {
        self.notes.count.clear();
        let Some(id) = self.active.clone() else {
            return;
        };
        if !self.notes_visible() || self.protection_changing.load(Ordering::Acquire) {
            return;
        }
        let lock = self.notes_lock().cloned();
        let key = self
            .unlocked
            .get(&id)
            .filter(|_| lock.is_some())
            .map(|(key, _)| key.clone());
        let key_guard: Option<[u8; 32]> = key
            .as_ref()
            .map(|key| Sha256::digest(key.to_base64().as_bytes()).into());
        let ticket = self.notes.count.begin(id, lock);
        let worker = ticket.clone();
        let store = self.store.clone();
        let task = cx.background_executor().spawn(async move {
            worker
                .read(&store, key.as_ref())
                .map_err(|error| error.to_string())
        });
        cx.spawn(async move |this, cx| {
            let result = task.await;
            let result = match result {
                Ok(Some(count)) => Ok(count),
                Ok(None) => return,
                Err(error) => Err(error),
            };
            let _ = this.update(cx, |this, cx| {
                let owner = this.active.clone();
                let lock = this.notes_lock().cloned();
                let same_key = match (&key_guard, &owner) {
                    (Some(expected), Some(id)) => this.unlocked.get(id).is_some_and(|(key, _)| {
                        let current: [u8; 32] = Sha256::digest(key.to_base64().as_bytes()).into();
                        &current == expected
                    }),
                    (None, _) => lock.is_none(),
                    _ => false,
                };
                let readable = same_key
                    && this.notes_visible()
                    && !this.protection_changing.load(Ordering::Acquire);
                match this.notes.count.complete(
                    &ticket,
                    owner.as_deref(),
                    lock.as_ref(),
                    readable,
                    result,
                ) {
                    scoria::header_chrome::notes::Completion::Stale => {}
                    scoria::header_chrome::notes::Completion::Applied => cx.notify(),
                    scoria::header_chrome::notes::Completion::Failed(error) => {
                        this.status = format!("Could not load notes count: {error}");
                        cx.notify();
                    }
                }
            });
        })
        .detach();
    }
    fn notes_lock(&self) -> Option<&Value> {
        self.active
            .as_ref()
            .and_then(|id| self.library.chats.iter().find(|chat| &chat.id == id))
            .and_then(|chat| chat.extra.get("lock"))
    }
    pub(super) fn sync_note_done(&mut self) {
        self.note_done = self.notes.data["items"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|note| {
                Some((
                    note["id"].as_str()?.to_owned(),
                    note["done"].as_bool().unwrap_or(false),
                ))
            })
            .collect();
    }
    pub(super) fn load_note_done(&mut self) {
        self.note_done.clear();
        let Some(id) = self.active.clone() else {
            return;
        };
        if let Ok(body) = self.notes_body(&id) {
            for note in body["items"].as_array().into_iter().flatten() {
                if let Some(note_id) = note["id"].as_str() {
                    self.note_done
                        .insert(note_id.to_owned(), note["done"].as_bool().unwrap_or(false));
                }
            }
        }
    }
    fn note_is_done(&self, id: &str) -> bool {
        self.note_done.get(id).copied().unwrap_or(false)
    }
    pub(super) fn notes_visible(&self) -> bool {
        self.active.as_ref().is_some_and(|id| {
            self.library.chats.iter().any(|chat| {
                &chat.id == id
                    && (!chat.extra.contains_key("lock") || self.unlocked.contains_key(id))
            })
        })
    }
    pub(super) fn notes_count(&self) -> usize {
        self.notes.count.count(
            self.active.as_deref(),
            self.notes_lock(),
            self.notes_visible() && !self.protection_changing.load(Ordering::Acquire),
        )
    }
    fn thread_pill_chrome(&self) -> (u32, Vec<BoxShadow>) {
        let p = self.palette();
        let light = p.surface == 0xffffff;
        let basalt = self.prefs.theme == "basalt";
        let zoom = self.size_state.zoom;
        let bg = if light {
            0x0c0c0d
        } else if basalt {
            0x0b0e11
        } else {
            0x060607
        };
        let shadows = if light {
            vec![BoxShadow {
                color: rgba(0x141e3c73).into(),
                offset: point(px(0.), px(6. * zoom)),
                blur_radius: px(16. * zoom),
                spread_radius: px(-8. * zoom),
                inset: false,
            }]
        } else {
            vec![
                BoxShadow {
                    color: rgba((0xffffff << 8) | 23).into(),
                    offset: point(px(0.), px(0.)),
                    blur_radius: px(0.),
                    spread_radius: px(zoom),
                    inset: true,
                },
                BoxShadow {
                    color: rgba(if basalt { 0x000000bf } else { 0x000000b3 }).into(),
                    offset: point(px(0.), px(4. * zoom)),
                    blur_radius: px(14. * zoom),
                    spread_radius: px(-6. * zoom),
                    inset: false,
                },
            ]
        };
        (bg, shadows)
    }
    fn thread_pill_tail(&self, label: impl Into<SharedString>) -> gpui::Div {
        div()
            .flex_none()
            .h(design(26.))
            .ml(design(4.))
            .px(design(12.))
            .rounded(design(13.))
            .bg(rgb(0xffffff))
            .text_color(rgb(0x0c0c0d))
            .text_size(design(13.5))
            .font_weight(FontWeight(600.))
            .flex()
            .items_center()
            .justify_center()
            .child(label.into())
    }
    pub(super) fn reset_pill_motion(&self) {
        self.pill_motion
            .borrow_mut()
            .reset(&self.conversation.messages);
    }
    fn pill_timeline(&self, at: usize, role: &str) -> Option<PillTimeline> {
        self.pill_motion.borrow_mut().timeline(at, role)
    }
    fn pill_scope(&self) -> String {
        self.active.clone().unwrap_or_else(|| "draft".to_owned())
    }
    fn pill_part<E>(
        &self,
        element: E,
        id: String,
        timeline: Option<PillTimeline>,
        style: impl Fn(E, PillFrame) -> E + 'static,
    ) -> AnyElement
    where
        E: gpui::Styled + IntoElement + 'static,
    {
        if let Some(timeline) = timeline {
            let total = timeline.total_ms();
            element
                .with_animation(
                    SharedString::from(id),
                    Animation::new(Duration::from_millis(total.round() as u64)),
                    move |element, t| style(element, timeline.frame(f64::from(t) * total)),
                )
                .into_any_element()
        } else {
            element.into_any_element()
        }
    }
    pub(super) fn note_pill(&self, at: usize, entry: &Value, cx: &Context<Self>) -> AnyElement {
        let (bg, shadows) = self.thread_pill_chrome();
        let p = self.palette();
        let light = p.surface == 0xffffff;
        let basalt = self.prefs.theme == "basalt";
        let success = if light {
            0x168a46
        } else if basalt {
            0xa3b84b
        } else {
            0x6ecd8c
        };
        let role = entry["role"].as_str().unwrap_or("reminder");
        let note = entry["note"].as_str().unwrap_or("").to_owned();
        let reminder = role == "reminder";
        let done = reminder && self.note_is_done(&note);
        let label = if done {
            self.t("notes.reminder.done")
        } else if reminder {
            self.t("notes.reminder")
        } else if entry["edited"] == true {
            self.t("notes.edited")
        } else {
            self.t("notes.noted")
        };
        let text = entry["text"].as_str().unwrap_or("").to_owned();
        let aria = format!("{label}: {text}");
        let tooltip = (!text.is_empty()).then(|| text.clone());
        let sign_color = if done { success } else { 0xffffff };
        let sign = div()
            .size(design(17.))
            .flex_shrink_0()
            .flex()
            .items_center()
            .justify_center()
            .child(
                svg()
                    .path(if done {
                        "ask-tick.svg"
                    } else {
                        "notes-compose.svg"
                    })
                    .size(design(17.))
                    .text_color(rgb(sign_color)),
            );
        let foreground = if done { 115 } else { 255 };
        let timeline = self.pill_timeline(at, role);
        let scope = self.pill_scope();
        let label_part = self.pill_part(
            div()
                .flex_none()
                .text_color(rgba((0xffffff << 8) | foreground))
                .child(label),
            format!("pill-{scope}-note-{at}-label"),
            timeline,
            |el, frame| {
                el.opacity(frame.label_opacity)
                    .ml(design(frame.label_shift_x))
            },
        );
        let text_part = self.pill_part(
            div()
                .min_w_0()
                .truncate()
                .font_weight(FontWeight(500.))
                .text_color(rgba((0xffffff << 8) | if done { 115 } else { 140 }))
                .child(text),
            format!("pill-{scope}-note-{at}-text"),
            timeline,
            |el, frame| {
                el.opacity(frame.text_opacity)
                    .ml(design(frame.text_shift_x))
            },
        );
        let tail_part = self.pill_part(
            self.thread_pill_tail(self.t("notes.pill.open")),
            format!("pill-{scope}-note-{at}-go"),
            timeline,
            |el, frame| el.opacity(frame.go_opacity).h(design(26. * frame.go_scale)),
        );
        let pill = div()
            .id(SharedString::from(format!("note-pill-{at}")))
            .focusable()
            .tab_stop(true)
            .role(Role::Button)
            .aria_label(aria)
            .flex()
            .items_center()
            .gap(design(8.))
            .h(design(38.))
            .max_w_full()
            .min_w_0()
            .pl(design(13.))
            .pr(design(6.))
            .rounded(design(19.))
            .bg(rgb(bg))
            .shadow(shadows)
            .text_size(design(14.5))
            .line_height(design(20.))
            .font_weight(FontWeight(600.))
            .text_color(rgb(0xffffff))
            .cursor_pointer()
            .when_some(tooltip, |s, tooltip| {
                s.tooltip(move |_, cx| {
                    cx.new(|_| super::ask_panel::AskTooltip(tooltip.clone()))
                        .into()
                })
            })
            .on_click(cx.listener(move |this, _, window, cx| {
                this.command(Command::OpenNoteFromPill(note.clone()), window, cx)
            }))
            .child(sign)
            .child(label_part)
            .child(text_part)
            .child(tail_part);
        let pill = self.pill_part(
            pill,
            format!("pill-{scope}-note-{at}-settle"),
            timeline,
            |el, frame| {
                el.opacity(frame.pill_opacity)
                    .h(design(38. * frame.pill_scale))
            },
        );
        self.pill_part(
            div().w_full().flex().py(design(14.)).child(pill),
            format!("pill-{scope}-note-{at}-room"),
            timeline,
            |el, frame| el.h(design(66. * frame.room)).overflow_hidden(),
        )
    }
    pub(super) fn memory_pill(&self, at: usize, entry: &Value, cx: &Context<Self>) -> AnyElement {
        let (bg, shadows) = self.thread_pill_chrome();
        let label = self.t("memory.pill");
        let changes = entry["text"].as_str().unwrap_or("");
        let aria = if changes.is_empty() {
            label.clone()
        } else {
            format!("{label}: {}", changes.replace('\n', " · "))
        };
        let tooltip = (!changes.is_empty()).then(|| changes.to_owned());
        let timeline = self.pill_timeline(at, "memory");
        let scope = self.pill_scope();
        let label_part = self.pill_part(
            div().flex_none().text_color(rgb(0xffffff)).child(label),
            format!("pill-{scope}-memory-{at}-text"),
            timeline,
            |el, frame| {
                el.opacity(frame.label_opacity)
                    .ml(design(frame.label_shift_x))
            },
        );
        let tail_part = self.pill_part(
            self.thread_pill_tail(self.t("memory.pill.open")),
            format!("pill-{scope}-memory-{at}-go"),
            timeline,
            |el, frame| el.opacity(frame.go_opacity).h(design(26. * frame.go_scale)),
        );
        let pill = div()
            .id(SharedString::from(format!("memory-pill-{at}")))
            .focusable()
            .tab_stop(true)
            .role(Role::Button)
            .aria_label(aria)
            .flex()
            .items_center()
            .gap(design(8.))
            .h(design(38.))
            .max_w_full()
            .min_w_0()
            .pl(design(13.))
            .pr(design(6.))
            .rounded(design(19.))
            .bg(rgb(bg))
            .shadow(shadows)
            .text_size(design(14.5))
            .line_height(design(20.))
            .font_weight(FontWeight(600.))
            .text_color(rgb(0xffffff))
            .cursor_pointer()
            .when_some(tooltip, |s, tooltip| {
                s.tooltip(move |_, cx| {
                    cx.new(|_| super::ask_panel::AskTooltip(tooltip.clone()))
                        .into()
                })
            })
            .on_click(cx.listener(|this, _, window, cx| {
                this.command(Command::OpenMemoryFromPill, window, cx)
            }))
            .child(
                div()
                    .size(design(17.))
                    .flex_shrink_0()
                    .flex()
                    .items_center()
                    .justify_center()
                    .child(
                        svg()
                            .path("memory.svg")
                            .size(design(17.))
                            .text_color(rgb(0xffffff)),
                    ),
            )
            .child(label_part)
            .child(tail_part);
        let pill = self.pill_part(
            pill,
            format!("pill-{scope}-memory-{at}-settle"),
            timeline,
            |el, frame| {
                el.opacity(frame.pill_opacity)
                    .h(design(38. * frame.pill_scale))
            },
        );
        self.pill_part(
            div().w_full().flex().py(design(14.)).child(pill),
            format!("pill-{scope}-memory-{at}-room"),
            timeline,
            |el, frame| el.h(design(66. * frame.room)).overflow_hidden(),
        )
    }
    #[allow(clippy::too_many_arguments)]
    fn action_pill(
        &self,
        at: usize,
        id_prefix: &str,
        icon: &'static str,
        icon_color: u32,
        label: String,
        chip: String,
        text: String,
        dim_chip: bool,
        dim_text: bool,
        strike_text: bool,
        aria: String,
        tooltip: Option<String>,
        command: Command,
        role: &'static str,
        cx: &Context<Self>,
    ) -> AnyElement {
        let (bg, shadows) = self.thread_pill_chrome();
        let timeline = self.pill_timeline(at, role);
        let scope = self.pill_scope();
        let chip_part = if chip.is_empty() {
            None
        } else {
            Some(
                self.pill_part(
                    div()
                        .flex_none()
                        .h(design(24.))
                        .px(design(10.))
                        .rounded(design(12.))
                        .bg(rgba((0xffffff << 8) | if dim_chip { 20 } else { 36 }))
                        .text_size(design(13.))
                        .line_height(design(24.))
                        .font_weight(FontWeight(600.))
                        .whitespace_nowrap()
                        .text_color(rgba((0xffffff << 8) | if dim_chip { 140 } else { 255 }))
                        .child(chip),
                    format!("pill-{scope}-{role}-{at}-chip"),
                    timeline,
                    |el, frame| {
                        el.opacity(frame.chip_opacity)
                            .h(design(24. * frame.chip_scale))
                    },
                ),
            )
        };
        let text_part = self.pill_part(
            div()
                .min_w_0()
                .truncate()
                .font_weight(FontWeight(500.))
                .text_color(rgba((0xffffff << 8) | if dim_text { 77 } else { 140 }))
                .when(strike_text, |s| s.line_through())
                .child(text),
            format!("pill-{scope}-{role}-{at}-text"),
            timeline,
            |el, frame| {
                el.opacity(frame.text_opacity)
                    .ml(design(frame.text_shift_x))
            },
        );
        let label_part = self.pill_part(
            div().flex_none().text_color(rgb(0xffffff)).child(label),
            format!("pill-{scope}-{role}-{at}-label"),
            timeline,
            |el, frame| {
                el.opacity(frame.label_opacity)
                    .ml(design(frame.label_shift_x))
            },
        );
        let tail_part = self.pill_part(
            self.thread_pill_tail(self.t("notes.pill.open")),
            format!("pill-{scope}-{role}-{at}-go"),
            timeline,
            |el, frame| el.opacity(frame.go_opacity).h(design(26. * frame.go_scale)),
        );
        let middle = div()
            .flex()
            .items_center()
            .gap(design(8.))
            .min_w_0()
            .overflow_hidden()
            .when_some(chip_part, |row, chip| row.child(chip))
            .child(text_part);
        let pill = div()
            .id(SharedString::from(format!("{id_prefix}-{at}")))
            .focusable()
            .tab_stop(true)
            .role(Role::Button)
            .aria_label(aria)
            .flex()
            .items_center()
            .gap(design(8.))
            .h(design(38.))
            .max_w_full()
            .min_w_0()
            .pl(design(13.))
            .pr(design(6.))
            .rounded(design(19.))
            .bg(rgb(bg))
            .shadow(shadows)
            .text_size(design(14.5))
            .line_height(design(20.))
            .font_weight(FontWeight(600.))
            .text_color(rgb(0xffffff))
            .cursor_pointer()
            .when_some(tooltip, |s, tooltip| {
                s.tooltip(move |_, cx| {
                    cx.new(|_| super::ask_panel::AskTooltip(tooltip.clone()))
                        .into()
                })
            })
            .on_click(
                cx.listener(move |this, _, window, cx| this.command(command.clone(), window, cx)),
            )
            .child(
                div()
                    .size(design(17.))
                    .flex_shrink_0()
                    .flex()
                    .items_center()
                    .justify_center()
                    .child(
                        svg()
                            .path(icon)
                            .size(design(17.))
                            .text_color(rgb(icon_color)),
                    ),
            )
            .child(label_part)
            .child(middle)
            .child(tail_part);
        let pill = self.pill_part(
            pill,
            format!("pill-{scope}-{role}-{at}-settle"),
            timeline,
            |el, frame| {
                el.opacity(frame.pill_opacity)
                    .h(design(38. * frame.pill_scale))
            },
        );
        self.pill_part(
            div().w_full().flex().py(design(14.)).child(pill),
            format!("pill-{scope}-{role}-{at}-room"),
            timeline,
            |el, frame| el.h(design(66. * frame.room)).overflow_hidden(),
        )
    }
    pub(super) fn routine_pill(&self, at: usize, entry: &Value, cx: &Context<Self>) -> AnyElement {
        let kind = entry["kind"].as_str().unwrap_or("set");
        let kind = match kind {
            "set" | "changed" | "paused" | "resumed" | "removed" | "ran" => kind,
            _ => "set",
        };
        let label = self.t(&format!("routine.pill.{kind}"));
        let chip = if kind == "ran" {
            let stamp = entry["routine"]
                .get("at")
                .and_then(Value::as_i64)
                .or_else(|| entry["at"].as_i64())
                .unwrap_or(0);
            scoria::routine_words::when(
                stamp,
                &self.prefs.language,
                chrono::Utc::now().timestamp_millis(),
                false,
            )
            .unwrap_or_default()
        } else {
            entry["say"].as_str().unwrap_or("").to_owned()
        };
        let text = entry["text"].as_str().unwrap_or("").to_owned();
        let id = if kind == "ran" {
            entry["routine"]["id"].as_str().unwrap_or("").to_owned()
        } else {
            entry["routine"].as_str().unwrap_or("").to_owned()
        };
        let aria = [label.as_str(), chip.as_str(), text.as_str()]
            .into_iter()
            .filter(|part| !part.is_empty())
            .collect::<Vec<_>>()
            .join(": ");
        let tooltip = (!text.is_empty()).then(|| text.clone());
        let dim_chip = matches!(kind, "paused" | "removed");
        let dim_text = kind == "removed";
        self.action_pill(
            at,
            "routine-pill",
            "routine.svg",
            0xffffff,
            label,
            chip,
            text,
            dim_chip,
            dim_text,
            kind == "removed",
            aria,
            tooltip,
            Command::OpenRoutineFromPill(id),
            "routine",
            cx,
        )
    }
    pub(super) fn calendar_pill(&self, at: usize, entry: &Value, cx: &Context<Self>) -> AnyElement {
        let kind = entry["kind"].as_str().unwrap_or("added");
        let kind = match kind {
            "added" | "moved" | "changed" | "done" | "undone" | "removed" => kind,
            _ => "added",
        };
        let label = self.t(&format!("cal.pill.{kind}"));
        let chip = entry["when"].as_str().unwrap_or("").to_owned();
        let text = entry["title"].as_str().unwrap_or("").to_owned();
        let id = entry["item"].as_str().unwrap_or("").to_owned();
        let key = entry["key"].as_str().unwrap_or("").to_owned();
        let aria = [label.as_str(), chip.as_str(), text.as_str()]
            .into_iter()
            .filter(|part| !part.is_empty())
            .collect::<Vec<_>>()
            .join(": ");
        let tooltip = (!text.is_empty()).then(|| text.clone());
        let p = self.palette();
        let light = p.surface == 0xffffff;
        let basalt = self.prefs.theme == "basalt";
        let icon_color = if light {
            0xd63028
        } else if basalt {
            0xd93a5b
        } else {
            0xff7369
        };
        let removed = kind == "removed";
        self.action_pill(
            at,
            "calendar-pill",
            "calendar.svg",
            icon_color,
            label,
            chip,
            text,
            removed,
            removed,
            false,
            aria,
            tooltip,
            Command::OpenCalendarFromPill(id, key),
            "calendar",
            cx,
        )
    }
    fn notes_body(&self, id: &str) -> anyhow::Result<Value> {
        let value = self
            .store
            .read(&format!("notes/{id}"))?
            .unwrap_or_else(|| json!({"items":[],"next":1}));
        if let Some(sealed) = value.get("sealed") {
            let (key, _) = self
                .unlocked
                .get(id)
                .ok_or_else(|| anyhow::anyhow!("Unlock the chat to read its notes"))?;
            key.open(&serde_json::from_value(sealed.clone())?)
        } else {
            Ok(value)
        }
    }
    pub(super) fn note_exists(&self, id: &str) -> bool {
        self.notes.data["items"]
            .as_array()
            .is_some_and(|items| items.iter().any(|note| note["id"].as_str() == Some(id)))
    }
    pub(super) fn open_notes(&mut self) {
        self.notes = NotesUi::default();
        if let Some(id) = &self.active {
            match self.notes_body(id) {
                Ok(body) => {
                    let lock = self.notes_lock().cloned();
                    self.notes.count.known(
                        id.clone(),
                        lock,
                        scoria::header_chrome::unfinished_notes(&body),
                    );
                    self.notes.data = body;
                    self.sync_note_done();
                }
                Err(e) => self.status = e.to_string(),
            }
        }
    }
    fn save_notes(&mut self) {
        if self.read_only || self.protection_changing.load(Ordering::Acquire) {
            return;
        }
        let Some(id) = &self.active else {
            return;
        };
        let result = (|| -> anyhow::Result<()> {
            let locked = self
                .library
                .chats
                .iter()
                .any(|chat| &chat.id == id && chat.extra.contains_key("lock"));
            let value = if let Some((key, _)) = self.unlocked.get(id).filter(|_| locked) {
                json!({"version":1,"sealed":key.seal(&self.notes.data)?})
            } else {
                if self
                    .library
                    .chats
                    .iter()
                    .any(|c| &c.id == id && c.extra.contains_key("lock"))
                {
                    anyhow::bail!("Unlock the chat before editing notes");
                }
                let mut value = self.notes.data.clone();
                value["version"] = 1.into();
                value
            };
            self.store.write(&format!("notes/{id}"), &value)
        })();
        if let Err(e) = result {
            self.status = e.to_string();
        } else {
            let lock = self.notes_lock().cloned();
            self.notes.count.known(
                id.clone(),
                lock,
                scoria::header_chrome::unfinished_notes(&self.notes.data),
            );
            self.sync_note_done();
        }
    }
    pub(super) fn update_note_text(&mut self, text: String) {
        let Some(id) = &self.notes.current else {
            return;
        };
        if let Some(note) = self.notes.data["items"].as_array_mut().and_then(|items| {
            items
                .iter_mut()
                .find(|item| item["id"].as_str() == Some(id))
        }) {
            if note["text"].as_str() == Some(&text) {
                return;
            }
            note["text"] = text.into();
            if let Some(object) = note.as_object_mut() {
                object.remove("html");
            }
            note["edited"] = chrono::Utc::now().timestamp_millis().into();
            self.save_notes();
        }
    }
    pub(super) fn update_rich_note(&mut self, document: &scoria::note_edit::EditDocument) {
        if !document.dirty() {
            return;
        }
        let Some(id) = &self.notes.current else {
            return;
        };
        let html = document.html();
        let text = document.stored_text();
        if let Some(note) = self.notes.data["items"].as_array_mut().and_then(|items| {
            items
                .iter_mut()
                .find(|note| note["id"].as_str() == Some(id))
        }) {
            if note["html"].as_str() == Some(&html) && note["text"].as_str() == Some(&text) {
                return;
            }
            note["html"] = html.into();
            note["text"] = text.into();
            note["edited"] = chrono::Utc::now().timestamp_millis().into();
            self.save_notes();
        }
    }
    pub(super) fn leave_note(&mut self) {
        self.notes.confirm = None;
        self.notes.confirm_until = None;
        let Some(id) = self.notes.current.take() else {
            return;
        };
        if let Some(items) = self.notes.data["items"].as_array_mut() {
            let before = items.len();
            items.retain(|note| {
                note["id"] != id || !note["text"].as_str().unwrap_or("").trim().is_empty()
            });
            if items.len() != before {
                self.save_notes();
            }
        }
    }
    pub(super) fn note_command(
        &mut self,
        command: NoteCommand,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let done = matches!(&command, NoteCommand::Done(_));
        match command {
            NoteCommand::EditRich => {
                if !self.notes.preview && self.inputs["notes"].read(cx).rich_document().is_some() {
                    window.focus(&self.inputs["notes"].read(cx).focus_handle(cx), cx);
                    return;
                }
                self.notes.preview = false;
                if let Some(note) = self.notes.data["items"].as_array().and_then(|items| {
                    items
                        .iter()
                        .find(|note| note["id"].as_str() == self.notes.current.as_deref())
                }) {
                    let document = scoria::note_edit::EditDocument::new(
                        &scoria::note_document::Document::from_note(note),
                    );
                    self.inputs["notes"].update(cx, |input, cx| {
                        input.set_rich_document(document, window, cx)
                    });
                    window.focus(&self.inputs["notes"].read(cx).focus_handle(cx), cx);
                }
            }
            NoteCommand::Format(format) => {
                self.inputs["notes"]
                    .update(cx, |input, cx| input.format_selection(format, window, cx));
                window.focus(&self.inputs["notes"].read(cx).focus_handle(cx), cx);
            }
            NoteCommand::Paragraph(style) => {
                self.inputs["notes"]
                    .update(cx, |input, cx| input.set_paragraph_style(style, window, cx));
                window.focus(&self.inputs["notes"].read(cx).focus_handle(cx), cx);
            }
            NoteCommand::CheckCurrent => {
                self.inputs["notes"].update(cx, |input, cx| input.toggle_current_check(window, cx));
                window.focus(&self.inputs["notes"].read(cx).focus_handle(cx), cx);
            }
            NoteCommand::EditText => {
                self.notes.preview = false;
                if let Some(note) = self.notes.data["items"].as_array().and_then(|items| {
                    items
                        .iter()
                        .find(|note| note["id"].as_str() == self.notes.current.as_deref())
                }) {
                    let text = note["text"].as_str().unwrap_or("").to_owned();
                    self.inputs["notes"].update(cx, |input, cx| input.set_text(text, window, cx));
                    window.focus(&self.inputs["notes"].read(cx).focus_handle(cx), cx);
                }
            }
            NoteCommand::ToggleCheck(id, node) => {
                if let Some(note) = self.notes.data["items"]
                    .as_array_mut()
                    .and_then(|items| items.iter_mut().find(|note| note["id"] == id))
                {
                    let mut document = scoria::note_document::Document::from_note(note);
                    if document.toggle_check(node) {
                        note["html"] = document.html().into();
                        note["text"] = document.text().into();
                        note["edited"] = chrono::Utc::now().timestamp_millis().into();
                        self.save_notes();
                    }
                }
            }
            NoteCommand::Layout(list) => {
                self.prefs.extra.insert(
                    "notesLayout".into(),
                    json!(if list { "list" } else { "grid" }),
                );
                self.save_preferences();
            }
            NoteCommand::Back => {
                self.leave_note();
                window.focus(&self.focus, cx);
            }
            NoteCommand::Add => {
                if self.active.is_none() {
                    self.status = "Start a chat before adding its notes.".into();
                    return;
                }
                let next = self.notes.data["next"].as_u64().unwrap_or(1);
                let id = format!("n{next}");
                let Some(following) = next.checked_add(1) else {
                    self.status = "Note identifier limit reached.".into();
                    return;
                };
                self.notes.data["next"] = following.into();
                if !self.notes.data["items"].is_array() {
                    self.notes.data["items"] = json!([]);
                }
                if let Some(items) = self.notes.data["items"].as_array_mut() {
                    items.push(json!({"id":id,"text":"","html":"","done":false,"at":chrono::Utc::now().timestamp_millis(),"by":"user","reminded":0}));
                }
                self.notes.current = Some(id);
                self.notes.preview = false;
                self.inputs["notes"].update(cx, |i, cx| i.clear(window, cx));
                window.focus(&self.inputs["notes"].read(cx).focus_handle(cx), cx);
                self.save_notes();
            }
            NoteCommand::Edit(id) => {
                self.notes.preview = self.notes.data["items"]
                    .as_array()
                    .and_then(|items| items.iter().find(|item| item["id"] == id))
                    .and_then(|note| note["html"].as_str())
                    .is_some_and(|html| !html.is_empty());
                let text = self.notes.data["items"]
                    .as_array()
                    .and_then(|items| items.iter().find(|item| item["id"] == id))
                    .and_then(|item| item["text"].as_str())
                    .unwrap_or("")
                    .to_owned();
                self.notes.current = Some(id);
                self.notes.confirm = None;
                self.inputs["notes"].update(cx, |i, cx| i.set_text(text, window, cx));
                if self.notes.preview {
                    window.focus(&self.focus, cx);
                } else {
                    window.focus(&self.inputs["notes"].read(cx).focus_handle(cx), cx);
                }
            }
            NoteCommand::Done(id) | NoteCommand::Pin(id) => {
                if let Some(note) = self.notes.data["items"]
                    .as_array_mut()
                    .and_then(|items| items.iter_mut().find(|item| item["id"] == id))
                {
                    let field = if done { "done" } else { "pinned" };
                    note[field] = (!note[field].as_bool().unwrap_or(false)).into();
                    self.save_notes();
                }
            }
            NoteCommand::Delete(id) => {
                if self.notes.confirm.as_ref() != Some(&id)
                    || !self
                        .notes
                        .confirm_until
                        .is_some_and(|until| until > std::time::Instant::now())
                {
                    self.notes.confirm = Some(id);
                    let until = std::time::Instant::now() + Duration::from_secs(3);
                    self.notes.confirm_until = Some(until);
                    cx.spawn(async move |this, cx| {
                        cx.background_executor().timer(Duration::from_secs(3)).await;
                        let _ = this.update(cx, |this, cx| {
                            if this.notes.confirm_until == Some(until) {
                                this.notes.confirm = None;
                                this.notes.confirm_until = None;
                                cx.notify();
                            }
                        });
                    })
                    .detach();
                    cx.notify();
                    return;
                }
                if let Some(items) = self.notes.data["items"].as_array_mut() {
                    items.retain(|item| item["id"] != id);
                }
                self.notes.current = None;
                self.notes.confirm = None;
                self.notes.confirm_until = None;
                self.save_notes();
                window.focus(&self.focus, cx);
            }
        }
        cx.notify();
    }
    pub(super) fn notes_view(&self, cx: &Context<Self>) -> Vec<AnyElement> {
        if let Some(id) = &self.notes.current {
            let note = self.notes.data["items"]
                .as_array()
                .and_then(|items| items.iter().find(|note| note["id"] == *id));
            let mut rows = if self.notes.preview {
                let document = note
                    .map(scoria::note_document::Document::from_note)
                    .unwrap_or_default();
                vec![
                    self.rich_note_page(&document, false, id, cx),
                    self.button(
                        "note-edit-text",
                        self.t("notes.editText"),
                        Command::Note(NoteCommand::EditText),
                        cx,
                    ),
                ]
            } else if self.inputs["notes"].read(cx).rich_document().is_some() {
                vec![self.rich_note_toolbar(cx), self.field("notes", 380.)]
            } else {
                let mut rows = vec![self.field("notes", 300.)];
                if note
                    .and_then(|note| note["html"].as_str())
                    .is_some_and(|html| !html.is_empty())
                {
                    rows.push(self.hint(self.t("notes.plainHint")));
                }
                rows
            };
            rows.push(
                div()
                    .flex()
                    .children([
                        self.button(
                            "note-done",
                            self.t("notes.done"),
                            Command::Note(NoteCommand::Done(id.clone())),
                            cx,
                        ),
                        self.button(
                            "note-pin",
                            self.t("notes.pin"),
                            Command::Note(NoteCommand::Pin(id.clone())),
                            cx,
                        ),
                        self.button(
                            "note-delete",
                            self.t(if self.notes.confirm.as_ref() == Some(id) {
                                "notes.deleteForever"
                            } else {
                                "notes.delete"
                            }),
                            Command::Note(NoteCommand::Delete(id.clone())),
                            cx,
                        ),
                    ])
                    .into_any_element(),
            );
            return rows;
        }
        Vec::new()
    }

    fn note_tool(
        &self,
        name: &'static str,
        label: String,
        command: Command,
        selected: bool,
        cx: &Context<Self>,
    ) -> AnyElement {
        let p = self.palette();
        div()
            .id(name)
            .focusable()
            .tab_stop(true)
            .role(Role::Button)
            .aria_label(label)
            .when(matches!(name, "notes-list" | "notes-grid"), |s| {
                s.role(Role::RadioButton).aria_toggled(if selected {
                    Toggled::True
                } else {
                    Toggled::False
                })
            })
            .size(design(34.))
            .rounded(design(10.))
            .flex()
            .items_center()
            .justify_center()
            .cursor_pointer()
            .when(selected, |s| s.bg(rgb(p.raised)))
            .hover(move |s| s.bg(rgb(p.raised)))
            .on_click(
                cx.listener(move |this, _, window, cx| this.command(command.clone(), window, cx)),
            )
            .child(
                svg()
                    .path(SharedString::from(format!("{name}.svg")))
                    .size(design(20.))
                    .text_color(rgb(if name == "notes-compose" {
                        0xffcc00
                    } else {
                        p.text
                    })),
            )
            .into_any_element()
    }

    pub(super) fn notes_panel(&self, window: &Window, cx: &Context<Self>) -> AnyElement {
        let p = self.palette();
        let width = ((f32::from(window.viewport_size().width) / size_ui::zoom(window)) - 16.)
            .clamp(0., 560.);
        let left = (if self.sidebar { 300_f32 } else { 60. }).min(
            ((f32::from(window.viewport_size().width) / size_ui::zoom(window)) - width - 8.)
                .max(8.),
        );
        let list = self.prefs.extra.get("notesLayout").and_then(Value::as_str) == Some("list");
        let mut notes: Vec<_> = self.notes.data["items"]
            .as_array()
            .into_iter()
            .flatten()
            .collect();
        notes.sort_by_key(|note| {
            (
                std::cmp::Reverse(note["pinned"].as_bool().unwrap_or(false)),
                std::cmp::Reverse(
                    note["edited"]
                        .as_i64()
                        .filter(|t| *t != 0)
                        .or_else(|| note["at"].as_i64())
                        .unwrap_or(0),
                ),
            )
        });
        let mut body = div()
            .id("notes-content")
            .overflow_y_scroll()
            .min_h_0()
            .flex_1();
        let header = if self.notes.current.is_some() {
            div()
                .h(design(58.))
                .flex()
                .items_center()
                .px(design(12.))
                .child(
                    div()
                        .id("notes-back")
                        .role(Role::Button)
                        .cursor_pointer()
                        .flex()
                        .items_center()
                        .gap(design(6.))
                        .text_size(design(13.))
                        .text_color(rgb(p.muted))
                        .on_click(cx.listener(|this, _, window, cx| {
                            this.command(Command::Note(NoteCommand::Back), window, cx)
                        }))
                        .child(
                            svg()
                                .path("provider-back.svg")
                                .size(design(12.))
                                .text_color(rgb(p.muted)),
                        )
                        .child(self.t("notes.title")),
                )
                .child(div().flex_1())
                .child(self.button(
                    "notes-format",
                    self.t("notes.format"),
                    Command::Note(NoteCommand::EditRich),
                    cx,
                ))
                .child(self.note_tool(
                    "notes-close",
                    self.t("notes.close"),
                    Command::Close,
                    false,
                    cx,
                ))
        } else {
            div()
                .h(design(58.))
                .flex()
                .items_center()
                .pl(design(20.))
                .pr(design(12.))
                .child(
                    div()
                        .flex_1()
                        .flex()
                        .gap(design(8.))
                        .text_size(design(18.))
                        .font_weight(FontWeight::SEMIBOLD)
                        .child(self.t("notes.title"))
                        .when(!notes.is_empty(), |s| {
                            s.child(
                                div()
                                    .text_color(rgb(p.muted))
                                    .child(notes.len().to_string()),
                            )
                        }),
                )
                .child(
                    div()
                        .flex()
                        .rounded(design(12.))
                        .bg(rgba((p.text << 8) | 12))
                        .child(self.note_tool(
                            "notes-list",
                            self.t("notes.view.list"),
                            Command::Note(NoteCommand::Layout(true)),
                            list,
                            cx,
                        ))
                        .child(self.note_tool(
                            "notes-grid",
                            self.t("notes.view.grid"),
                            Command::Note(NoteCommand::Layout(false)),
                            !list,
                            cx,
                        )),
                )
                .child(self.note_tool(
                    "notes-compose",
                    self.t("notes.new"),
                    Command::Note(NoteCommand::Add),
                    false,
                    cx,
                ))
                .child(self.note_tool(
                    "notes-close",
                    self.t("notes.close"),
                    Command::Close,
                    false,
                    cx,
                ))
        };
        let height;
        if self.notes.current.is_some() {
            height =
                if self.notes.preview || self.inputs["notes"].read(cx).rich_document().is_some() {
                    640.
                } else {
                    460.
                };
            // Rich editing and formatting remain open; retain the existing safe plain-text editor.
            body = body.child(
                div()
                    .p(design(20.))
                    .flex()
                    .flex_col()
                    .gap(design(12.))
                    .children(self.notes_view(cx)),
            );
        } else if notes.is_empty() {
            height = 197.;
            body = body.child(
                div()
                    .pt(design(40.))
                    .px(design(28.))
                    .pb(design(30.))
                    .text_center()
                    .child(
                        div()
                            .text_size(design(15.))
                            .font_weight(FontWeight::SEMIBOLD)
                            .mb(design(6.))
                            .child(self.t("notes.empty")),
                    )
                    .child(self.hint(self.t("notes.hint"))),
            );
        } else {
            let columns = if width < 470. { 2 } else { 3 };
            let card_width = ((width - 40. - 14. * (columns - 1) as f32) / columns as f32).max(0.);
            let card_height = card_width / 1.18;
            let count = notes.len();
            let mut cards = div()
                .flex()
                .flex_wrap()
                .gap(design(14.))
                .px(design(20.))
                .pt(design(4.))
                .pb(design(22.))
                .when(list, |s| s.gap_0().px(design(10.)).pt_0().pb(design(14.)));
            for note in notes {
                let Some(id) = note["id"].as_str() else {
                    continue;
                };
                let id = id.to_owned();
                let text = note["text"].as_str().unwrap_or("");
                let mut lines = text.lines().filter(|line| !line.trim().is_empty());
                let name = lines.next().unwrap_or("").trim();
                let name = name
                    .strip_prefix("[ ] ")
                    .or_else(|| name.strip_prefix("[x] "))
                    .or_else(|| name.strip_prefix("- "))
                    .unwrap_or(name);
                let pinned = note["pinned"] == true;
                let done = note["done"] == true;
                let title = div()
                    .flex()
                    .items_center()
                    .gap(design(4.))
                    .when(pinned, |s| {
                        s.child(
                            svg()
                                .path("pin.svg")
                                .size(design(13.))
                                .text_color(rgb(p.muted)),
                        )
                    })
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(design(6.))
                            .when(done, |s| {
                                s.child(
                                    svg()
                                        .path("check.svg")
                                        .size(design(12.))
                                        .text_color(rgb(p.accent)),
                                )
                            })
                            .child(
                                div()
                                    .text_size(design(14.))
                                    .line_height(design(18.))
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .truncate()
                                    .child(if name.is_empty() {
                                        self.t("notes.new")
                                    } else {
                                        name.into()
                                    }),
                            ),
                    );
                let content = if list {
                    div()
                        .w_full()
                        .px(design(12.))
                        .py(design(10.))
                        .flex()
                        .flex_col()
                        .gap(design(2.))
                        .rounded(design(12.))
                        .hover(move |s| s.bg(rgb(p.raised)))
                        .child(title)
                        .child(
                            div()
                                .text_size(design(12.5))
                                .line_height(design(16.))
                                .text_color(rgb(p.muted))
                                .truncate()
                                .child(lines.next().unwrap_or("").to_owned()),
                        )
                } else {
                    div()
                        .w(design(card_width))
                        .flex()
                        .flex_col()
                        .gap(design(8.))
                        .child(
                            div()
                                .h(design(card_height))
                                .w_full()
                                .overflow_hidden()
                                .rounded(design(14.))
                                .border(design(1.))
                                .when(pinned, |s| s.border(design(2.)))
                                .border_color(rgb(if pinned { 0xffcc00 } else { p.border }))
                                .bg(rgb(p.raised))
                                .p(design(11.))
                                .child(
                                    div()
                                        .text_size(design(9.))
                                        .line_height(design(13.))
                                        .when(done, |s| s.opacity(0.55))
                                        .child(self.rich_note_page(
                                            &scoria::note_document::Document::from_note(note),
                                            true,
                                            &id,
                                            cx,
                                        )),
                                ),
                        )
                        .child(title.text_center())
                };
                cards = cards.child(
                    div()
                        .id(SharedString::from(format!("note-{id}")))
                        .focusable()
                        .tab_stop(true)
                        .role(Role::Button)
                        .aria_label(if name.is_empty() {
                            self.t("notes.new")
                        } else {
                            name.into()
                        })
                        .cursor_pointer()
                        .when(list, |s| s.w_full())
                        .on_click(cx.listener(move |this, _, window, cx| {
                            this.note_command(NoteCommand::Edit(id.clone()), window, cx)
                        }))
                        .child(content),
                );
            }
            height = if list {
                58. + 14. + count as f32 * 56.
            } else {
                58. + 26. + count.div_ceil(columns) as f32 * (card_height + 46.)
            };
            body = body.child(cards);
        }
        div()
            .absolute()
            .inset_0()
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, _, window, cx| {
                    this.command(Command::Close, window, cx);
                }),
            )
            .child(
                div()
                    .id("notes-panel")
                    .role(Role::Dialog)
                    .aria_label(self.t("notes.title"))
                    .absolute()
                    .left(design(left))
                    .top(design(12.))
                    .w(design(width))
                    .h(design(
                        height.min(
                            ((f32::from(window.viewport_size().height) / size_ui::zoom(window))
                                - 28.)
                                .max(0.),
                        ),
                    ))
                    .flex()
                    .flex_col()
                    .rounded(design(24.))
                    .bg(rgb(p.surface))
                    .shadow_lg()
                    .overflow_hidden()
                    .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                    .child(header.flex_shrink_0())
                    .child(body),
            )
            .into_any_element()
    }
}
