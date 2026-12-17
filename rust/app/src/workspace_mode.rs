//! Conversation kind is persistent; navigation pages must never determine tool privileges.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum Mode {
    Chat,
    #[default]
    Scoria,
}
impl Mode {
    pub fn from_saved(value: Option<&str>) -> Self {
        if value == Some("chat") {
            Self::Chat
        } else {
            Self::Scoria
        }
    }
    pub fn for_kind(kind: Option<&str>) -> Self {
        Self::from_saved(kind)
    }
    pub fn saved(self) -> &'static str {
        match self {
            Self::Chat => "chat",
            Self::Scoria => "ghost",
        }
    }
    pub fn view(self) -> &'static str {
        match self {
            Self::Chat => "consumer",
            Self::Scoria => "chats",
        }
    }
    pub fn new_kind(self) -> Option<&'static str> {
        match self {
            Self::Chat => Some("chat"),
            Self::Scoria => None,
        }
    }
}

/// Outer None means a draft with no record; Some(None) is an existing agent
/// record whose kind is absent. This distinction matches original isPlainChat.
pub fn is_plain(record_kind: Option<Option<&str>>, workspace: Mode) -> bool {
    record_kind
        .map(|kind| Mode::for_kind(kind) == Mode::Chat)
        .unwrap_or(workspace == Mode::Chat)
}
pub fn new_folder(mode: Mode, temporary: bool, selected: &str) -> &str {
    if temporary || mode == Mode::Chat {
        ""
    } else {
        selected
    }
}
pub fn memory_enabled(global: bool, temporary: bool, memory_off: bool) -> bool {
    global && !temporary && !memory_off
}
pub fn memory_off(value: Option<&serde_json::Value>) -> bool {
    value.is_some_and(crate::localization::js_truthy)
}

#[derive(Default, Clone)]
pub struct Draft {
    pub text: String,
    pub attachments: Vec<crate::attachments::Attachment>,
}
fn draft_body(
    value: serde_json::Value,
    key: Option<&crate::crypto::SecretKey>,
    protected: bool,
) -> anyhow::Result<serde_json::Value> {
    if let Some(sealed) = value.get("sealed") {
        return key
            .ok_or_else(|| anyhow::anyhow!("Unlock the chat before reading its draft"))?
            .open(&serde_json::from_value(sealed.clone())?);
    }
    anyhow::ensure!(!protected, "Protected draft is not sealed");
    Ok(value)
}
pub fn load_draft(
    store: &crate::store::Store,
    id: &str,
    key: Option<&crate::crypto::SecretKey>,
    protected: bool,
) -> anyhow::Result<Draft> {
    let Some(value) = store.read(&format!("drafts/{id}"))? else {
        return Ok(Draft::default());
    };
    let body = draft_body(value, key, protected)?;
    anyhow::ensure!(body.is_object(), "Draft is malformed");
    anyhow::ensure!(
        body.get("text").is_none_or(serde_json::Value::is_string),
        "Draft text is malformed"
    );
    let text = body["text"].as_str().unwrap_or_default().to_owned();
    let attachments = body
        .get("nativeAttachments")
        .map(|value| serde_json::from_value(value.clone()))
        .transpose()?
        .unwrap_or_default();
    Ok(Draft { text, attachments })
}
pub fn save_draft(
    store: &crate::store::Store,
    id: &str,
    key: Option<&crate::crypto::SecretKey>,
    protected: bool,
    draft: &Draft,
) -> anyhow::Result<()> {
    save_draft_fields(
        store,
        id,
        key,
        protected,
        &draft.text,
        Some(&draft.attachments),
    )
}
/// Source composer files stay in memory; text updates preserve opaque persisted fields.
pub fn save_text_draft(
    store: &crate::store::Store,
    id: &str,
    key: Option<&crate::crypto::SecretKey>,
    protected: bool,
    text: &str,
) -> anyhow::Result<()> {
    save_draft_fields(store, id, key, protected, text, None)
}
fn save_draft_fields(
    store: &crate::store::Store,
    id: &str,
    key: Option<&crate::crypto::SecretKey>,
    protected: bool,
    text: &str,
    attachments: Option<&[crate::attachments::Attachment]>,
) -> anyhow::Result<()> {
    anyhow::ensure!(
        !protected || key.is_some(),
        "Unlock the chat before saving its draft"
    );
    store.transaction(|tx| {
        let name = format!("drafts/{id}");
        let before = tx.read(&name)?;
        if before.is_none() && text.is_empty() && attachments.is_none_or(<[_]>::is_empty) {
            return Ok(());
        }
        let mut body = match before {
            Some(value) => draft_body(value, key, protected)?,
            None => serde_json::json!({"version":1}),
        };
        anyhow::ensure!(body.is_object(), "Draft is malformed");
        anyhow::ensure!(
            body.get("text").is_none_or(serde_json::Value::is_string),
            "Draft text is malformed"
        );
        if let Some(attachments) = body.get("nativeAttachments") {
            serde_json::from_value::<Vec<crate::attachments::Attachment>>(attachments.clone())?;
        }
        body["text"] = serde_json::json!(text);
        if let Some(attachments) = attachments {
            body["nativeAttachments"] = serde_json::to_value(attachments)?;
        }
        let value = if protected {
            serde_json::json!({"version":1,"sealed":key.unwrap().seal(&body)?})
        } else {
            body
        };
        tx.write(&name, &value)
    })
}

#[derive(Debug, Eq, PartialEq)]
pub enum Switch {
    Unchanged,
    Restore(String),
    NewDraft,
}
#[derive(Default)]
pub struct Workspace {
    pub mode: Mode,
    chat: Option<String>,
    scoria: Option<String>,
}
impl Workspace {
    pub fn new(mode: Mode) -> Self {
        Self {
            mode,
            ..Default::default()
        }
    }
    fn remember(&mut self, active: Option<&str>) {
        let target = match self.mode {
            Mode::Chat => &mut self.chat,
            Mode::Scoria => &mut self.scoria,
        };
        *target = active.filter(|id| !id.is_empty()).map(str::to_owned);
    }
    pub fn switch(
        &mut self,
        next: Mode,
        active: Option<&str>,
        lookup: impl Fn(&str) -> Option<Mode>,
    ) -> Switch {
        if next == self.mode {
            return Switch::Unchanged;
        }
        self.remember(active);
        self.mode = next;
        let wanted = match next {
            Mode::Chat => &self.chat,
            Mode::Scoria => &self.scoria,
        };
        match wanted.as_ref().filter(|id| lookup(id) == Some(next)) {
            Some(id) => Switch::Restore(id.clone()),
            None => Switch::NewDraft,
        }
    }
    /// Follow a specifically opened record without restoring another record.
    pub fn follow(&mut self, kind: Option<&str>, previous_active: Option<&str>) -> bool {
        let next = Mode::for_kind(kind);
        if self.mode == next {
            return false;
        }
        self.remember(previous_active);
        self.mode = next;
        true
    }
}
