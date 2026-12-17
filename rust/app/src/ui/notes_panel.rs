use super::*;

#[derive(Clone)]
pub enum NoteCommand {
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
}
impl Default for NotesUi {
    fn default() -> Self {
        Self {
            data: json!({"items":[],"next":1}),
            current: None,
            confirm: None,
        }
    }
}
impl Scoria {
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
    pub(super) fn open_notes(&mut self) {
        self.notes = NotesUi::default();
        if let Some(id) = &self.active {
            match self.notes_body(id) {
                Ok(body) => self.notes.data = body,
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
    pub(super) fn note_command(
        &mut self,
        command: NoteCommand,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let done = matches!(&command, NoteCommand::Done(_));
        match command {
            NoteCommand::Back => {
                self.notes.current = None;
                self.notes.confirm = None;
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
                self.inputs["notes"].update(cx, |i, cx| i.clear(window, cx));
                self.save_notes();
            }
            NoteCommand::Edit(id) => {
                let text = self.notes.data["items"]
                    .as_array()
                    .and_then(|items| items.iter().find(|item| item["id"] == id))
                    .and_then(|item| item["text"].as_str())
                    .unwrap_or("")
                    .to_owned();
                self.notes.current = Some(id);
                self.notes.confirm = None;
                self.inputs["notes"].update(cx, |i, cx| i.set_text(text, window, cx));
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
                if self.notes.confirm.as_ref() != Some(&id) {
                    self.notes.confirm = Some(id);
                    return;
                }
                if let Some(items) = self.notes.data["items"].as_array_mut() {
                    items.retain(|item| item["id"] != id);
                }
                self.notes.current = None;
                self.notes.confirm = None;
                self.save_notes();
            }
        }
        cx.notify();
    }
    pub(super) fn notes_view(&self, cx: &Context<Self>) -> Vec<AnyElement> {
        if let Some(id) = &self.notes.current {
            return vec![
                self.button(
                    "notes-back",
                    "‹ All notes",
                    Command::Note(NoteCommand::Back),
                    cx,
                ),
                self.field("notes", 300.),
                div()
                    .flex()
                    .children([
                        self.button(
                            "note-done",
                            "Toggle done",
                            Command::Note(NoteCommand::Done(id.clone())),
                            cx,
                        ),
                        self.button(
                            "note-pin",
                            "Pin",
                            Command::Note(NoteCommand::Pin(id.clone())),
                            cx,
                        ),
                        self.button(
                            "note-delete",
                            if self.notes.confirm.as_ref() == Some(id) {
                                "Delete permanently"
                            } else {
                                "Delete"
                            },
                            Command::Note(NoteCommand::Delete(id.clone())),
                            cx,
                        ),
                    ])
                    .into_any_element(),
            ];
        }
        let mut rows = vec![self.button(
            "add-note",
            "+ New note",
            Command::Note(NoteCommand::Add),
            cx,
        )];
        let mut notes: Vec<_> = self.notes.data["items"]
            .as_array()
            .into_iter()
            .flatten()
            .collect();
        notes.sort_by_key(|n| !n["pinned"].as_bool().unwrap_or(false));
        if notes.is_empty() {
            rows.push(self.hint("No notes yet."));
        }
        for note in notes {
            if let Some(id) = note["id"].as_str() {
                rows.push(self.block(vec![
                        self.button(
                            format!("note-{id}"),
                            note["text"]
                                .as_str()
                                .unwrap_or("")
                                .lines()
                                .next()
                                .filter(|s| !s.is_empty())
                                .unwrap_or("New note")
                                .to_owned(),
                            Command::Note(NoteCommand::Edit(id.into())),
                            cx,
                        ),
                        self.hint(if note["done"] == true {
                            "Done"
                        } else if note["pinned"] == true {
                            "Pinned"
                        } else {
                            ""
                        }),
                    ]));
            }
        }
        rows
    }
}
