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

/// Saved split pairs (Source `SplitPairs`, `openghost.split.pairs` semantics).
/// A pair is workspace metadata only; messages and chat records stay separate.
#[derive(Clone, Debug, PartialEq, serde::Deserialize, serde::Serialize)]
pub struct SplitPair {
    pub left: String,
    pub right: String,
    #[serde(default = "split_ratio_default")]
    pub ratio: f32,
}
fn split_ratio_default() -> f32 {
    0.5
}
impl SplitPair {
    pub fn contains(&self, id: &str) -> bool {
        self.left == id || self.right == id
    }
}
/// Validate saved pairs in order, matching Source `SplitPairs`: both sides are
/// nonempty, different, and used by one pair at most.
pub fn clean_pairs(values: Vec<SplitPair>) -> Vec<SplitPair> {
    let mut used = std::collections::BTreeSet::new();
    values
        .into_iter()
        .filter(|pair| {
            !pair.left.is_empty()
                && !pair.right.is_empty()
                && pair.left != pair.right
                && used.insert(pair.left.clone())
                && used.insert(pair.right.clone())
        })
        .map(|pair| SplitPair {
            ratio: pair.ratio.clamp(0.0, 1.0),
            ..pair
        })
        .collect()
}
pub fn pair_for<'a>(pairs: &'a [SplitPair], id: &str) -> Option<&'a SplitPair> {
    pairs.iter().find(|pair| pair.contains(id))
}
/// Source `SplitPairs.set`: replace any pairs that share either chat, put the new
/// pair first, and keep an unchanged pair's ratio unless it differs.
pub fn set_pair(
    pairs: &mut Vec<SplitPair>,
    left: &str,
    right: &str,
    ratio: f32,
) -> Option<SplitPair> {
    if left.is_empty() || right.is_empty() || left == right {
        return None;
    }
    let ratio = if ratio.is_finite() {
        ratio.clamp(0.0, 1.0)
    } else {
        0.5
    };
    if let Some(existing) = pairs
        .iter_mut()
        .find(|pair| pair.left == left && pair.right == right)
    {
        existing.ratio = ratio;
        return Some(existing.clone());
    }
    pairs.retain(|pair| !pair.contains(left) && !pair.contains(right));
    let pair = SplitPair {
        left: left.to_owned(),
        right: right.to_owned(),
        ratio,
    };
    pairs.insert(0, pair.clone());
    Some(pair)
}
/// Source `SplitPairs.remove`: drop the pair that holds this chat.
pub fn remove_pair_for(pairs: &mut Vec<SplitPair>, id: &str) -> bool {
    let before = pairs.len();
    pairs.retain(|pair| !pair.contains(id));
    pairs.len() != before
}
/// Source `SplitPairs.prune`: drop pairs whose chats are both not present.
pub fn prune_pairs(pairs: &mut Vec<SplitPair>, mut exists: impl FnMut(&str) -> bool) -> bool {
    let before = pairs.len();
    pairs.retain(|pair| exists(&pair.left) && exists(&pair.right));
    pairs.len() != before
}

/// Remembered split-pane state for one workspace (mode.saved() key).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct SplitMemory {
    pub open: bool,
    pub chat: Option<String>,
    pub ratio: Option<f32>,
}
impl SplitMemory {
    /// Restore only an open split whose secondary chat still exists in the
    /// target workspace and is not already the primary chat.
    pub fn restore_chat(
        &self,
        exists: impl Fn(&str) -> bool,
        primary: Option<&str>,
    ) -> Option<String> {
        if !self.open {
            return None;
        }
        self.chat
            .clone()
            .filter(|id| Some(id.as_str()) != primary && exists(id))
    }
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
