use super::*;
use scoria::{
    chat_tree::{self, Group, Node},
    model::Chat,
};
use std::cell::{Cell, RefCell};
use std::rc::Rc;

#[derive(Clone)]
pub enum SidebarCommand {
    Toggle(String),
    More(String),
    NewIn(Option<String>),
    RemoveProject(String),
    #[allow(dead_code)]
    NewRoutine,
    Pin(String),
    Split(String),
    Unpair(String),
}
struct PairView {
    pair: scoria::workspace_mode::SplitPair,
    anchor: usize,
    rows: Vec<(usize, usize)>,
}
pub(super) struct SidebarUi {
    opened: std::collections::BTreeSet<String>,
    routines_collapsed: bool,
    thumbs: BTreeMap<String, Option<Arc<RenderImage>>>,
    thumb_urls: BTreeMap<String, String>,
    delete_confirm: Option<(String, std::time::Instant)>,
    pub(super) split_room: bool,
    pub(super) drop_over: bool,
    pub(super) split_sidebar: Option<bool>,
    routine_revision: u64,
    routine_items: Vec<scoria::routines::Routine>,
    hovered_chat: RefCell<Option<String>>,
    veiled: RefCell<BTreeMap<(String, u32, u32), Arc<RenderImage>>>,
    pub(super) routines_anchor: Rc<Cell<Option<Bounds<Pixels>>>>,
}
impl SidebarUi {
    pub(super) fn new(prefs: &Preferences) -> Self {
        Self {
            opened: Default::default(),
            routines_collapsed: prefs
                .extra
                .get("nativeRoutinesCollapsed")
                .and_then(Value::as_bool)
                .unwrap_or(false),
            thumbs: BTreeMap::new(),
            thumb_urls: BTreeMap::new(),
            delete_confirm: None,
            split_room: false,
            drop_over: false,
            split_sidebar: None,
            routine_revision: u64::MAX,
            routine_items: Vec::new(),
            hovered_chat: RefCell::new(None),
            veiled: RefCell::new(BTreeMap::new()),
            routines_anchor: Rc::new(Cell::new(None)),
        }
    }
}
#[derive(Clone)]
pub(super) struct SidebarDrag {
    id: String,
    title: String,
    mode: scoria::workspace_mode::Mode,
}
struct SidebarDragView(String);
impl Render for SidebarDragView {
    fn render(&mut self, _window: &mut Window, _cx: &mut Context<Self>) -> impl IntoElement {
        div()
            .px(design(14.))
            .py(design(10.))
            .rounded(design(12.))
            .bg(rgb(0x20272d))
            .text_color(rgb(0xe7e9eb))
            .child(self.0.clone())
    }
}

fn group(chat: &Chat) -> Group<'_> {
    Group {
        pinned: chat.pinned,
        routine: chat
            .extra
            .get("routine")
            .is_some_and(scoria::localization::js_truthy),
        home: chat.space.is_some(),
        folder: &chat.folder,
    }
}
impl Scoria {
    pub(super) fn sync_sidebar_privacy(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let wanted: std::collections::BTreeSet<_> = self
            .library
            .chats
            .iter()
            .filter(|chat| !chat.extra.contains_key("lock"))
            .filter_map(|chat| {
                chat.extra
                    .get("preview")
                    .and_then(|preview| preview["photo"].as_str())
                    .map(str::to_owned)
            })
            .collect();
        let gone: Vec<_> = self
            .sidebar_state
            .thumbs
            .keys()
            .filter(|url| !wanted.contains(*url))
            .cloned()
            .collect();
        for url in gone {
            if let Some(Some(image)) = self.sidebar_state.thumbs.remove(&url) {
                cx.drop_image(image, Some(window));
            }
        }
        self.sidebar_state
            .thumb_urls
            .retain(|_, target| wanted.contains(target));
    }
    pub(super) fn sync_sidebar_routines(&mut self) {
        let revision = self.store.revision();
        if self.sidebar_state.routine_revision != revision {
            if let Some(items) = self
                .routines
                .service
                .as_ref()
                .and_then(|service| service.list().ok())
            {
                self.sidebar_state.routine_items = items;
            }
            self.sidebar_state.routine_revision = revision;
        }
    }
    pub(super) fn routine_items_for(&self, chat: &str) -> Vec<scoria::routines::Routine> {
        self.sidebar_state
            .routine_items
            .iter()
            .filter(|item| item.chat == chat)
            .cloned()
            .collect()
    }
    fn toggle_sidebar_pin(&mut self, id: &str, cx: &mut Context<Self>) {
        if self.read_only || self.protection_changing.load(Ordering::Acquire) {
            return;
        }
        let Some(chat) = self
            .library
            .chats
            .iter()
            .find(|chat| chat.id == id)
            .cloned()
        else {
            return;
        };
        if !chat.pinned {
            let plain = chat.extra.get("kind").and_then(Value::as_str) == Some("chat");
            let count = self
                .library
                .chats
                .iter()
                .filter(|one| {
                    one.pinned
                        && (one.extra.get("kind").and_then(Value::as_str) == Some("chat")) == plain
                })
                .count();
            if count >= 5 {
                self.status = self.t("chat.pinLimit").replace("{n}", "5");
                cx.notify();
                return;
            }
        }
        let before = self.library.clone();
        if let Some(target) = self.library.chats.iter_mut().find(|chat| chat.id == id) {
            target.pinned = !target.pinned;
        }
        if let Err(error) = self.library.save(&self.store) {
            self.library = before;
            self.status = error.to_string();
        }
        cx.notify();
    }
    /// Open a chat in the second pane from a row action or a split drop.
    pub(super) fn open_chat_beside(
        &mut self,
        id: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(chat) = self
            .library
            .chats
            .iter()
            .find(|chat| chat.id == id)
            .cloned()
        else {
            return;
        };
        if self.settings.is_some()
            || self.overlay.is_some()
            || self.photo.active()
            || self.quick.is_quick
            || self.is_pane
            || !self.workspace_matches(&chat)
            || self.active.as_deref() == Some(id)
            || self.focus_other_pane(id, window, cx)
            || self.split_open
                && self
                    .split
                    .as_ref()
                    .is_some_and(|pane| pane.read(cx).active.as_deref() == Some(id))
        {
            return;
        }
        if !self.sidebar_state.split_room {
            self.status = "There is not enough room for two chat panes on this display.".into();
            cx.notify();
            return;
        }
        if self.split.as_ref().is_some_and(|pane| {
            let pane = pane.read(cx);
            pane.busy
                || pane.pending_approval.is_some()
                || pane.active_message_edit_exists()
                || pane.protection_changing.load(Ordering::Acquire)
        }) {
            self.status = "End the other pane’s reply or edit before replacing it.".into();
            cx.notify();
            return;
        }
        let zoom = size_ui::zoom(window);
        let width = f32::from(window.viewport_size().width) / zoom;
        let screen = f32::from(size_ui::area(window, cx).size.width) / zoom;
        let target = 1000_f32.min(screen * 0.92).max(width);
        if target < 970. {
            self.status = "There is not enough room for two chat panes on this display.".into();
            cx.notify();
            return;
        }
        if target > width {
            window.resize(size(px(target * zoom), window.viewport_size().height));
        }
        if target
            - (if self.sidebar_shown() {
                self.sidebar_width()
            } else {
                0.
            })
            < 970.
        {
            self.sidebar_state.split_sidebar = Some(self.sidebar);
            self.sidebar = false;
        }
        if !self.split_open {
            self.toggle_split(window, cx);
        }
        if !self.split_open {
            return;
        }
        if let Some(pane) = self.split.clone() {
            let id = id.to_owned();
            window.defer(cx, move |window, cx| {
                pane.update(cx, |pane, cx| pane.open_chat(id, window, cx))
            });
        }
        cx.notify();
    }
    pub(super) fn sidebar_drop(
        &mut self,
        drag: &SidebarDrag,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let over = std::mem::take(&mut self.sidebar_state.drop_over);
        if !over
            || !self.sidebar_state.split_room
            || self.settings.is_some()
            || self.overlay.is_some()
            || self.photo.active()
            || drag.mode != self.workspace_mode.state.mode
        {
            return;
        }
        self.open_chat_beside(&drag.id, window, cx);
    }
    pub(super) fn sidebar_preview_for(&self, messages: &[Value]) -> Value {
        let mut value = scoria::chat_preview::of(messages);
        if let Some(url) = value["photo"]
            .as_str()
            .and_then(|url| self.sidebar_state.thumb_urls.get(url))
        {
            value["photo"] = json!(url);
        }
        value
    }
    pub(super) fn start_sidebar_updates(&mut self, window: &Window, cx: &mut Context<Self>) {
        cx.spawn_in(window, async move |this, cx| {
            let mut clock = std::time::Instant::now();
            loop {
                cx.background_executor()
                    .timer(Duration::from_millis(30))
                    .await;
                let job = this.update(cx, |this, cx| {
                    if this.quick.is_quick || this.is_pane {
                        return None;
                    }
                    if clock.elapsed() >= Duration::from_secs(30) {
                        clock = std::time::Instant::now();
                        cx.notify();
                    }
                    if this.protection_changing.load(Ordering::Acquire) {
                        return None;
                    }
                    let missing = this.library.chats.iter().find(|chat| {
                        !chat.temporary
                            && !chat.extra.contains_key("lock")
                            && !chat.extra.contains_key("preview")
                    });
                    if let Some(chat) = missing {
                        return Some((chat.clone(), true, this.store.clone()));
                    }
                    this.library
                        .chats
                        .iter()
                        .find(|chat| {
                            !chat.temporary
                                && !chat.extra.contains_key("lock")
                                && chat
                                    .extra
                                    .get("preview")
                                    .and_then(|preview| preview["photo"].as_str())
                                    .is_some_and(|url| {
                                        !url.is_empty()
                                            && scoria::photo::automatic_thumbnail(url)
                                            && !this.sidebar_state.thumbs.contains_key(url)
                                    })
                        })
                        .cloned()
                        .map(|chat| {
                            let url = chat.extra["preview"]["photo"].as_str().unwrap().to_owned();
                            this.sidebar_state.thumbs.insert(url, None);
                            (chat, false, this.store.clone())
                        })
                });
                let Ok(Some((chat, derive, store))) = job else {
                    if job.is_err() {
                        break;
                    }
                    cx.background_executor()
                        .timer(Duration::from_millis(970))
                        .await;
                    continue;
                };
                let owner = chat.clone();
                let result = cx
                    .background_executor()
                    .spawn(async move {
                        let cancel = AtomicBool::new(false);
                        let mut preview = if derive {
                            store
                                .read(&format!("chats/{}", chat.id))
                                .ok()
                                .flatten()
                                .filter(|value| value.get("sealed").is_none())
                                .and_then(|value| {
                                    value["messages"]
                                        .as_array()
                                        .map(|messages| scoria::chat_preview::of(messages))
                                })
                                .unwrap_or_else(|| json!({"text":"","mine":false,"photo":""}))
                        } else {
                            chat.extra["preview"].clone()
                        };
                        let source = preview["photo"].as_str().unwrap_or_default().to_owned();
                        if source.starts_with("data:") {
                            preview["photo"] = json!(
                                scoria::chat_preview::data_thumbnail(&source, &cancel)
                                    .unwrap_or_default()
                            );
                        }
                        let url = preview["photo"].as_str().unwrap_or_default().to_owned();
                        let image = if !url.is_empty() && scoria::photo::automatic_thumbnail(&url) {
                            let item = scoria::photo::Item {
                                url: url.clone(),
                                name: String::new(),
                                href: String::new(),
                                width: 112.,
                                height: 112.,
                            };
                            scoria::photo::load(
                                store.root().parent().unwrap_or(store.root()),
                                Some(&chat.id),
                                &item,
                                None,
                                &cancel,
                            )
                            .and_then(scoria::chat_preview::square)
                            .ok()
                            .map(|image| Arc::new(RenderImage::new(vec![image::Frame::new(image)])))
                        } else {
                            None
                        };
                        (preview, source, url, image)
                    })
                    .await;
                if this
                    .update(cx, |this, cx| {
                        if this.protection_changing.load(Ordering::Acquire) {
                            return;
                        }
                        let Some(chat) = this.library.chats.iter_mut().find(|chat| {
                            chat.id == owner.id
                                && !chat.extra.contains_key("lock")
                                && chat.updated == owner.updated
                                && if derive {
                                    !chat.extra.contains_key("preview")
                                } else {
                                    chat.extra.get("preview") == owner.extra.get("preview")
                                }
                        }) else {
                            if !derive
                                && let Some(source) = owner
                                    .extra
                                    .get("preview")
                                    .and_then(|preview| preview["photo"].as_str())
                            {
                                this.sidebar_state.thumbs.remove(source);
                            }
                            return;
                        };
                        let (preview, source, url, image) = result;
                        let previous = chat.extra.insert("preview".into(), preview.clone());
                        if !this.read_only
                            && let Err(error) = this.library.save(&this.store)
                        {
                            if let Some(chat) = this
                                .library
                                .chats
                                .iter_mut()
                                .find(|chat| chat.id == owner.id)
                            {
                                if let Some(previous) = previous {
                                    chat.extra.insert("preview".into(), previous);
                                } else {
                                    chat.extra.remove("preview");
                                }
                            }
                            this.status = error.to_string();
                            return;
                        }
                        if !source.is_empty() {
                            this.sidebar_state.thumb_urls.insert(source, url.clone());
                        }
                        if !url.is_empty() {
                            this.sidebar_state.thumbs.insert(url, image);
                        }
                        cx.notify();
                    })
                    .is_err()
                {
                    break;
                }
            }
        })
        .detach();
    }
    pub(super) fn sidebar_command(
        &mut self,
        action: SidebarCommand,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match action {
            SidebarCommand::NewRoutine => {
                self.settings = None;
                self.view = self.workspace_mode.state.mode.view().into();
                self.overlay = Some("routines".into());
                self.routines.panel_mode = Some(routine_panel::RoutinePanelMode::New);
                self.routine_command(routine_panel::RoutineCommand::Create, window, cx);
            }
            SidebarCommand::Pin(id) => self.toggle_sidebar_pin(&id, cx),
            SidebarCommand::Split(id) => self.open_chat_beside(&id, window, cx),
            SidebarCommand::Unpair(id) => self.unpair_split(&id, window, cx),
            SidebarCommand::RemoveProject(path) => {
                if self.read_only {
                    return;
                }
                if !self
                    .sidebar_state
                    .delete_confirm
                    .as_ref()
                    .is_some_and(|(key, until)| key == &path && *until > std::time::Instant::now())
                {
                    let until = std::time::Instant::now() + Duration::from_secs(3);
                    self.sidebar_state.delete_confirm = Some((path.clone(), until));
                    cx.spawn(async move |this, cx| {
                        cx.background_executor().timer(Duration::from_secs(3)).await;
                        let _ = this.update(cx, |this, cx| {
                            if this
                                .sidebar_state
                                .delete_confirm
                                .as_ref()
                                .is_some_and(|(key, current)| key == &path && *current == until)
                            {
                                this.sidebar_state.delete_confirm = None;
                                cx.notify();
                            }
                        });
                    })
                    .detach();
                } else {
                    self.sidebar_state.delete_confirm = None;
                    if let Err(error) = self.sidebar_delete_project(&path, window, cx) {
                        self.status = error.to_string();
                    }
                }
            }
            SidebarCommand::More(key) => {
                if !self.sidebar_state.opened.remove(&key) {
                    self.sidebar_state.opened.insert(key);
                }
            }
            SidebarCommand::Toggle(key) => {
                if self.read_only {
                    return;
                }
                if key == "routines" {
                    self.sidebar_state.routines_collapsed = !self.sidebar_state.routines_collapsed;
                    self.prefs.extra.insert(
                        "nativeRoutinesCollapsed".into(),
                        json!(self.sidebar_state.routines_collapsed),
                    );
                    self.save_preferences();
                } else {
                    let before = self.library.clone();
                    let target = if key == "home" {
                        Some(&mut self.library.home)
                    } else {
                        self.library
                            .folders
                            .iter_mut()
                            .find(|folder| folder["path"].as_str() == Some(key.as_str()))
                    };
                    if let Some(target) = target {
                        target["collapsed"] =
                            json!(!target["collapsed"].as_bool().unwrap_or(false));
                        if let Err(error) = self.library.save(&self.store) {
                            self.library = before;
                            self.status = error.to_string();
                        }
                    }
                }
            }
            SidebarCommand::NewIn(path) => {
                if self.read_only
                    || self.busy
                    || self.pending_approval.is_some()
                    || self.active_message_edit_exists()
                {
                    self.status =
                        "End the current reply or edit before starting a new chat.".into();
                    return;
                }
                self.command(Command::New(false), window, cx);
                if self.active.is_none() {
                    self.prefs.workspace = path.clone().unwrap_or_default();
                    self.save_preferences();
                    let key = path.unwrap_or_else(|| "home".into());
                    let target = if key == "home" {
                        Some(&mut self.library.home)
                    } else {
                        self.library
                            .folders
                            .iter_mut()
                            .find(|folder| folder["path"].as_str() == Some(key.as_str()))
                    };
                    if let Some(target) = target {
                        target["collapsed"] = json!(false);
                        if let Err(error) = self.library.save(&self.store) {
                            self.status = error.to_string();
                        }
                    }
                }
            }
        }
        cx.notify();
    }
    fn sidebar_delete_project(
        &mut self,
        path: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> anyhow::Result<()> {
        anyhow::ensure!(
            !self.read_only && !self.protection_changing.load(Ordering::Acquire),
            "Wait for chat protection before deleting a project."
        );
        let same = |value: &str| {
            if cfg!(target_os = "linux") {
                value == path
            } else {
                value.to_lowercase() == path.to_lowercase()
            }
        };
        let ids: std::collections::BTreeSet<_> = self
            .library
            .chats
            .iter()
            .filter(|chat| chat.space.is_none() && same(&chat.folder))
            .map(|chat| chat.id.clone())
            .collect();
        let owns = |pane: &Scoria| pane.active.as_ref().is_some_and(|id| ids.contains(id));
        let blocked = |pane: &Scoria| {
            owns(pane)
                && (pane.busy
                    || pane.pending_approval.is_some()
                    || pane.active_message_edit_exists()
                    || pane.forking
                    || pane.attachments_loading
                    || pane.protection_changing.load(Ordering::Acquire))
        };
        anyhow::ensure!(
            !blocked(self)
                && !self
                    .split
                    .as_ref()
                    .is_some_and(|pane| blocked(pane.read(cx)))
                && !ids.iter().any(|id| self.routines.chat_busy(id)),
            "End replies, edits and routines in this project before deleting it."
        );
        let deleted = if let Some(service) = &self.routines.service {
            service.delete_project(path, !cfg!(target_os = "linux"))?
        } else {
            scoria::model::delete_project_permanently(
                &self.store,
                path,
                !cfg!(target_os = "linux"),
                || Ok(()),
            )?
        };
        let deleted: std::collections::BTreeSet<_> = deleted
            .into_iter()
            .map(|item| {
                if let Some(error) = item.cleanup_error {
                    self.status = error;
                }
                item.chat.id
            })
            .collect();
        // Release every editable owner after the commit, before any autosave can recreate it.
        if self.active.as_ref().is_some_and(|id| deleted.contains(id)) {
            self.clear_locked_chat(window, cx);
        }
        if let Some(pane) = self.split.clone() {
            pane.update(cx, |pane, cx| {
                if pane.active.as_ref().is_some_and(|id| deleted.contains(id)) {
                    pane.clear_locked_chat(window, cx);
                }
            });
        }
        self.unlocked.retain(|id, _| !deleted.contains(id));
        self.library = Library::load(&self.store)?;
        if same(&self.prefs.workspace) {
            self.prefs.workspace.clear();
            self.save_preferences();
        }
        Ok(())
    }

    fn sidebar_sections(&self, query: &str, cx: &Context<Self>) -> Vec<AnyElement> {
        use scoria::sidebar_model::{self, SectionKind};
        let query = query.trim();
        let plain = self.workspace_mode.state.mode == scoria::workspace_mode::Mode::Chat;
        let routines = &self.sidebar_state.routine_items;
        let mut effective = self.library.clone();
        let mut pair_views: BTreeMap<usize, PairView> = BTreeMap::new();
        let mut pair_matches: BTreeMap<String, bool> = BTreeMap::new();
        let fits_pair = |chat: &Chat| {
            !chat.temporary
                && !chat.archived
                && !chat.trashed
                && (chat.extra.get("kind").and_then(Value::as_str) == Some("chat")) == plain
        };
        for pair in self.split_pairs.clone() {
            let left = self
                .library
                .chats
                .iter()
                .position(|chat| chat.id == pair.left && fits_pair(chat));
            let right = self
                .library
                .chats
                .iter()
                .position(|chat| chat.id == pair.right && fits_pair(chat));
            let (Some(left), Some(right)) = (left, right) else {
                continue;
            };
            let roots: std::collections::BTreeSet<String> =
                [pair.left.clone(), pair.right.clone()].into();
            let left_rows = self.pair_branch_rows(left, &roots, plain);
            let right_rows = self.pair_branch_rows(right, &roots, plain);
            let rows: Vec<(usize, usize)> = left_rows.into_iter().chain(right_rows).collect();
            if rows.is_empty() {
                continue;
            }
            let member: Vec<usize> = rows.iter().map(|(index, _)| *index).collect();
            let any_match = query.is_empty()
                || member
                    .iter()
                    .any(|index| self.sidebar_match(&self.library.chats[*index], query, true));
            // Source `pairChats`: the first pinned root anchors, else the left chat.
            let anchor = if self.library.chats[left].pinned {
                left
            } else if self.library.chats[right].pinned {
                right
            } else {
                left
            };
            let pinned = rows
                .iter()
                .any(|(index, _)| self.library.chats[*index].pinned);
            let updated = rows
                .iter()
                .map(|(index, _)| self.library.chats[*index].updated)
                .max()
                .unwrap_or(0);
            if !any_match {
                for index in &member {
                    effective.chats[*index].temporary = true;
                }
                continue;
            }
            let anchor_id = self.library.chats[anchor].id.clone();
            pair_matches.insert(anchor_id, true);
            for index in member {
                if index == anchor {
                    effective.chats[index].pinned = pinned;
                    effective.chats[index].updated = updated;
                } else {
                    effective.chats[index].temporary = true;
                }
            }
            pair_views.insert(anchor, PairView { anchor, rows, pair });
        }
        let mut active_rows: std::collections::BTreeSet<usize> = std::collections::BTreeSet::new();
        let pane_active = self
            .split
            .as_ref()
            .and_then(|pane| pane.read(cx).active.clone());
        for (index, chat) in self.library.chats.iter().enumerate() {
            if self.active.as_ref() == Some(&chat.id) || pane_active.as_ref() == Some(&chat.id) {
                active_rows.insert(index);
            }
        }
        for view in pair_views.values() {
            if view.rows.iter().any(|(index, _)| {
                let id = &self.library.chats[*index].id;
                self.active.as_ref() == Some(id) || pane_active.as_ref() == Some(id)
            }) {
                active_rows.insert(view.anchor);
            }
        }
        let sections = sidebar_model::sections(
            &effective,
            plain,
            query,
            &self.t("chats.home"),
            !cfg!(target_os = "linux"),
            |chat| {
                pair_matches
                    .get(&chat.id)
                    .copied()
                    .unwrap_or_else(|| self.sidebar_match(chat, query, true))
            },
            |id| {
                routines
                    .iter()
                    .filter(|routine| routine.chat == id && routine.live())
                    .map(|routine| routine.next)
                    .min()
            },
        );
        let mut rows = Vec::new();
        let mut folders_head = false;
        let mut loose_seen = false;
        for section in sections {
            loose_seen |= section.kind == SectionKind::Loose;
            let (key, label, saved, grouped, trimmed, new_chat) = match section.kind {
                SectionKind::Routines => (
                    "routines".to_owned(),
                    self.t("routine.title"),
                    self.sidebar_state.routines_collapsed,
                    true,
                    true,
                    None,
                ),
                SectionKind::Pinned => (
                    "pinned".to_owned(),
                    self.t("chats.pinned"),
                    false,
                    false,
                    false,
                    None,
                ),
                SectionKind::Loose => (
                    "loose".to_owned(),
                    self.t("chats.home"),
                    false,
                    false,
                    false,
                    None,
                ),
                SectionKind::Home => (
                    "home".to_owned(),
                    self.t("chats.home"),
                    self.library.home["collapsed"].as_bool().unwrap_or(false),
                    true,
                    true,
                    Some(None),
                ),
                SectionKind::Project(index) => {
                    if !folders_head {
                        rows.push(self.sidebar_folder_heading(cx));
                        folders_head = true;
                    }
                    let folder = &self.library.folders[index];
                    let path = folder["path"].as_str().unwrap_or_default().to_owned();
                    (
                        path.clone(),
                        folder["name"].as_str().unwrap_or(&path).to_owned(),
                        folder["collapsed"].as_bool().unwrap_or(false),
                        true,
                        false,
                        Some(Some(path)),
                    )
                }
            };
            let draft = self.active.is_none()
                && !self.temporary
                && match section.kind {
                    SectionKind::Loose => plain,
                    SectionKind::Home => self.prefs.workspace.is_empty(),
                    SectionKind::Project(index) => {
                        self.library.folders[index]["path"].as_str()
                            == Some(self.prefs.workspace.as_str())
                    }
                    _ => false,
                };
            let collapsed = sidebar_model::collapsed(saved, !query.is_empty(), draft);
            if grouped {
                let p = self.palette();
                let toggle = Command::Sidebar(SidebarCommand::Toggle(key.clone()));
                let keyboard = toggle.clone();
                let mut head = div().flex().items_center().gap(design(4.)).child(
                    div()
                        .id(SharedString::from(format!("sidebar-group-{key}")))
                        .flex_1()
                        .h(design(38.))
                        .px(design(12.))
                        .flex()
                        .items_center()
                        .gap(design(8.))
                        .cursor_pointer()
                        .focusable()
                        .tab_stop(true)
                        .role(Role::Button)
                        .aria_label(format!(
                            "{label}, {}",
                            if collapsed { "collapsed" } else { "expanded" }
                        ))
                        .text_color(rgb(p.text))
                        .text_size(design(14.))
                        .child(
                            svg()
                                .path(match section.kind {
                                    SectionKind::Routines => "routine.svg",
                                    SectionKind::Home
                                    | SectionKind::Pinned
                                    | SectionKind::Loose => "bubble.svg",
                                    SectionKind::Project(_) => {
                                        if collapsed {
                                            "chevron-right.svg"
                                        } else {
                                            "chevron-down.svg"
                                        }
                                    }
                                })
                                .size(design(15.))
                                .text_color(rgb(p.muted)),
                        )
                        .child(label)
                        .on_click(cx.listener(move |this, _, window, cx| {
                            this.command(toggle.clone(), window, cx)
                        }))
                        .on_key_down(cx.listener(move |this, event: &KeyDownEvent, window, cx| {
                            if matches!(event.keystroke.key.as_str(), "enter" | "space") {
                                this.command(keyboard.clone(), window, cx);
                                window.prevent_default();
                                cx.stop_propagation();
                            }
                        })),
                );
                if matches!(section.kind, SectionKind::Project(_))
                    && let Some(path) = new_chat
                {
                    head = head.child(self.button(
                        format!("sidebar-new-{key}"),
                        "+",
                        Command::Sidebar(SidebarCommand::NewIn(path)),
                        cx,
                    ));
                }
                if section.kind == SectionKind::Routines {
                    let anchor = self.sidebar_state.routines_anchor.clone();
                    head = head.relative().child(
                        canvas(
                            move |bounds, _, _| anchor.set(Some(bounds)),
                            |_, _, _, _| {},
                        )
                        .absolute()
                        .inset_0(),
                    );
                }
                if matches!(section.kind, SectionKind::Project(_)) {
                    let confirming =
                        self.sidebar_state
                            .delete_confirm
                            .as_ref()
                            .is_some_and(|(path, until)| {
                                path == &key && *until > std::time::Instant::now()
                            });
                    let p = self.palette();
                    let remove_key = key.clone();
                    head = head.child(
                        div()
                            .id(SharedString::from(format!("sidebar-delete-{key}")))
                            .size(design(24.))
                            .rounded(design(6.))
                            .flex()
                            .items_center()
                            .justify_center()
                            .cursor_pointer()
                            .hover(|s| s.bg(rgb(p.raised)))
                            .on_click(cx.listener(move |this, _, window, cx| {
                                this.command(
                                    Command::Sidebar(SidebarCommand::RemoveProject(
                                        remove_key.clone(),
                                    )),
                                    window,
                                    cx,
                                )
                            }))
                            .child(if confirming {
                                div()
                                    .text_size(design(12.))
                                    .text_color(rgb(p.accent))
                                    .child("!")
                                    .into_any_element()
                            } else {
                                svg()
                                    .path("trash.svg")
                                    .size(design(14.))
                                    .text_color(rgb(p.muted))
                                    .into_any_element()
                            }),
                    );
                }
                rows.push(head.into_any_element());
            } else {
                rows.push(
                    self.sidebar_section(if section.kind == SectionKind::Pinned {
                        "chats.pinned"
                    } else {
                        "chats.home"
                    }),
                );
            }
            if collapsed {
                continue;
            }
            if draft && query.is_empty() {
                let p = self.palette();
                rows.push(
                    div()
                        .h(design(40.))
                        .px(design(12.))
                        .rounded(design(12.))
                        .bg(rgb(p.raised))
                        .flex()
                        .items_center()
                        .gap(design(10.))
                        .child(div().size(design(4.)).rounded_full().bg(rgb(p.muted)))
                        .child(
                            div()
                                .text_size(design(13.5))
                                .text_color(rgb(p.text))
                                .child(self.t("chat.new")),
                        )
                        .into_any_element(),
                );
            }
            let shown: Vec<_> = section
                .indices
                .iter()
                .enumerate()
                .filter_map(|(position, index)| active_rows.contains(index).then_some(position))
                .collect();
            let visible = if trimmed {
                sidebar_model::trim(
                    &section.depths,
                    &shown,
                    self.sidebar_state.opened.contains(&key),
                    !query.is_empty(),
                )
            } else {
                sidebar_model::Trimmed {
                    indices: (0..section.indices.len()).collect(),
                    more: false,
                    hidden: 0,
                }
            };
            for position in visible.indices {
                let index = section.indices[position];
                if let Some(view) = pair_views.get(&index) {
                    rows.push(self.sidebar_pair_group(view, cx));
                } else {
                    rows.push(self.sidebar_chat_row(
                        &self.library.chats[index],
                        section.depths[position],
                        cx,
                    ));
                }
            }
            if visible.more {
                let opened = self.sidebar_state.opened.contains(&key);
                let label = if opened {
                    self.t("chats.showLess")
                } else {
                    format!("{}  {}", self.t("chats.showAll"), visible.hidden)
                };
                rows.push(self.button(
                    format!("sidebar-more-{key}"),
                    label,
                    Command::Sidebar(SidebarCommand::More(key.clone())),
                    cx,
                ));
            }
            if section.indices.is_empty() && !draft {
                if section.kind == SectionKind::Routines {
                    rows.push(
                        div()
                            .ml(design(38.))
                            .mr(design(20.))
                            .mb(design(10.))
                            .child(self.hint(self.t("routine.empty")))
                            .into_any_element(),
                    );
                } else if matches!(section.kind, SectionKind::Project(_)) {
                    rows.push(
                        div()
                            .px(design(20.))
                            .child(self.hint(self.t("chats.empty")))
                            .into_any_element(),
                    );
                }
            }
        }
        if plain && !loose_seen && query.is_empty() && self.active.is_none() && !self.temporary {
            rows.push(self.sidebar_section("chats.home"));
            rows.push(
                div()
                    .h(design(42.))
                    .px(design(20.))
                    .flex()
                    .items_center()
                    .child(self.hint(self.t("chat.new")))
                    .into_any_element(),
            );
        }
        if !plain && !folders_head {
            rows.push(self.sidebar_folder_heading(cx));
            rows.push(
                div()
                    .px(design(12.))
                    .child(self.hint(self.t(if query.is_empty() {
                        "chats.noFolders"
                    } else {
                        "chats.nothing"
                    })))
                    .into_any_element(),
            );
        }
        rows
    }
    fn sidebar_folder_heading(&self, cx: &Context<Self>) -> AnyElement {
        let p = self.palette();
        div()
            .mt(design(14.))
            .px(design(10.))
            .flex()
            .justify_between()
            .items_center()
            .child(self.hint(self.t("chats.folders")))
            .child(
                div()
                    .id("choose-folder")
                    .size(design(24.))
                    .rounded(design(6.))
                    .flex()
                    .items_center()
                    .justify_center()
                    .cursor_pointer()
                    .hover(|s| s.bg(rgb(p.raised)))
                    .on_click(cx.listener(|this, _, window, cx| {
                        this.command(Command::ChooseFolder, window, cx)
                    }))
                    .child(
                        svg()
                            .path("folder-add.svg")
                            .size(design(15.))
                            .text_color(rgb(p.muted)),
                    ),
            )
            .into_any_element()
    }
    fn sidebar_section(&self, key: &str) -> AnyElement {
        div()
            .px(design(12.))
            .py(design(8.))
            .text_size(design(14.))
            .child(self.hint(self.t(key)))
            .into_any_element()
    }
    fn sidebar_match(&self, chat: &Chat, query: &str, labels: bool) -> bool {
        if query.is_empty() {
            return true;
        }
        let locked = chat.extra.contains_key("lock") && !self.unlocked.contains_key(&chat.id);
        let title = if locked {
            ""
        } else {
            self.unlocked
                .get(&chat.id)
                .map(|(_, title)| title.as_str())
                .unwrap_or(&chat.title)
        };
        title.to_lowercase().contains(query)
            || labels
                && chat
                    .extra
                    .get("label")
                    .and_then(Value::as_str)
                    .is_some_and(|label| label.to_lowercase().contains(query))
    }
    pub(super) fn sidebar_archived(&self, query: &str, cx: &Context<Self>) -> Vec<AnyElement> {
        if matches!(self.view.as_str(), "archive" | "trash") {
            return Vec::new();
        }
        let mut rows = Vec::new();
        for trash in [false, true] {
            let mut chats: Vec<_> = self
                .library
                .chats
                .iter()
                .filter(|chat| {
                    !chat.temporary
                        && self.workspace_matches(chat)
                        && if trash {
                            chat.trashed
                        } else {
                            chat.archived && !chat.trashed
                        }
                })
                .filter(|chat| self.sidebar_match(chat, query.trim(), false))
                .collect();
            chats.sort_by_key(|chat| std::cmp::Reverse(chat.updated));
            if chats.is_empty() {
                continue;
            }
            rows.push(self.sidebar_section(if trash {
                "chats.trash"
            } else {
                "chats.archived"
            }));
            rows.extend(
                chats
                    .into_iter()
                    .map(|chat| self.sidebar_chat_row(chat, 0, cx)),
            );
        }
        rows
    }
    pub(super) fn sidebar_chats(&self, query: &str, cx: &Context<Self>) -> Vec<AnyElement> {
        if !matches!(self.view.as_str(), "archive" | "trash") {
            return self.sidebar_sections(query, cx);
        }
        let query = query.trim();
        let p = self.palette();
        let flat = matches!(self.view.as_str(), "archive" | "trash");
        let plain = self.workspace_mode.state.mode == scoria::workspace_mode::Mode::Chat;
        let chats: Vec<_> = self
            .library
            .chats
            .iter()
            .filter(|chat| {
                !chat.temporary
                    && self.workspace_matches(chat)
                    && match self.view.as_str() {
                        "archive" => chat.archived && !chat.trashed,
                        "trash" => chat.trashed,
                        _ => !chat.archived && !chat.trashed,
                    }
            })
            .filter(|chat| self.sidebar_match(chat, query, !flat))
            .collect();
        let mut ordered = Vec::new();
        if flat {
            let mut visible = chats.clone();
            visible.sort_by_key(|chat| std::cmp::Reverse(chat.updated));
            ordered.extend(visible.into_iter().map(|chat| (chat, 0)));
        } else {
            for pinned in [true, false] {
                let visible: Vec<_> = chats
                    .iter()
                    .copied()
                    .filter(|chat| chat.pinned == pinned)
                    .collect();
                let by_id: std::collections::HashMap<_, _> = visible
                    .iter()
                    .map(|chat| (chat.id.as_str(), *chat))
                    .collect();
                let nodes: Vec<_> = visible
                    .iter()
                    .map(|chat| Node {
                        id: &chat.id,
                        updated: chat.updated,
                        parent: chat.extra.get("fork").and_then(Value::as_str).filter(|id| {
                            by_id.get(id).is_some_and(|parent| {
                                chat_tree::same_group(
                                    group(chat),
                                    group(parent),
                                    plain,
                                    !cfg!(target_os = "linux"),
                                )
                            })
                        }),
                    })
                    .collect();
                ordered.extend(
                    chat_tree::tree(&nodes)
                        .into_iter()
                        .map(|row| (visible[row.index], row.depth)),
                );
            }
        }
        if ordered.is_empty() {
            if self.library.chats.iter().any(|chat| {
                !chat.temporary
                    && self.workspace_matches(chat)
                    && (chat.archived || chat.trashed)
                    && self.sidebar_match(chat, query, false)
            }) {
                return Vec::new();
            }
            return vec![
                self.sidebar_section("chats.home"),
                div()
                    .h(design(32.))
                    .px(design(18.))
                    .flex()
                    .items_center()
                    .bg(rgb(p.raised))
                    .rounded(design(12.))
                    .text_size(design(14.))
                    .text_color(rgb(p.muted))
                    .child(self.t(if query.is_empty() {
                        "chat.new"
                    } else {
                        "chats.nothing"
                    }))
                    .into_any_element(),
            ];
        }
        let mut rows = Vec::new();
        let mut previous = None;
        for (chat, depth) in ordered {
            if previous.is_none() || (!flat && previous != Some(chat.pinned)) {
                rows.push(self.sidebar_section(if flat {
                    if self.view == "trash" {
                        "chats.trash"
                    } else {
                        "chats.archived"
                    }
                } else if chat.pinned {
                    "chats.pinned"
                } else {
                    "chats.home"
                }));
            }
            previous = Some(chat.pinned);
            rows.push(self.sidebar_chat_row(chat, depth, cx));
        }
        rows
    }
    fn sidebar_chat_row(&self, chat: &Chat, depth: usize, cx: &Context<Self>) -> AnyElement {
        use scoria::sidebar_visual::{self, MarkTone, RowMark};
        let p = self.palette();
        let light = p.surface == 0xffffff;
        let basalt = self.prefs.theme == "basalt";
        let zoom = self.size_state.zoom;
        let id = chat.id.clone();
        let active = self.active.as_ref() == Some(&chat.id);
        let shown_in_split = self.split_open
            && self
                .split
                .as_ref()
                .is_some_and(|pane| pane.read(cx).active.as_deref() == Some(chat.id.as_str()));
        let can_drag = self.sidebar_state.split_room
            && !self.quick.is_quick
            && !self.is_pane
            && !active
            && !shown_in_split;
        let can_split = can_drag && self.workspace_matches(chat);
        let keyboard = id.clone();
        let context_id = id.clone();
        let hovered = self.sidebar_state.hovered_chat.borrow().as_deref() == Some(chat.id.as_str());
        let fork = chat
            .extra
            .get("fork")
            .and_then(Value::as_str)
            .is_some_and(|id| {
                !id.is_empty()
                    && self
                        .library
                        .chats
                        .iter()
                        .any(|source| source.id == id && !source.temporary)
            });
        let protected = chat.extra.contains_key("lock");
        let unlocked = protected && self.unlocked.contains_key(&chat.id);
        let locked = protected && !unlocked;
        let locked_label = self.t("chat.locked");
        let actual_title = self
            .unlocked
            .get(&chat.id)
            .map(|(_, title)| title.as_str())
            .unwrap_or(&chat.title);
        let title = if locked {
            locked_label.as_str()
        } else {
            actual_title
        };
        let busy = self.sidebar_chat_busy(&chat.id, cx);
        let unread = self.sidebar_chat_unread(&chat.id, cx);
        let has_routines = self
            .sidebar_state
            .routine_items
            .iter()
            .any(|item| item.chat == chat.id);
        let routine_live = has_routines
            && self
                .sidebar_state
                .routine_items
                .iter()
                .any(|item| item.chat == chat.id && item.live());
        let quick = chat
            .extra
            .get("quick")
            .is_some_and(scoria::localization::js_truthy);
        let mark = sidebar_visual::mark_precedence(
            busy,
            protected,
            has_routines.then_some(routine_live),
            fork,
            quick,
        );
        let tone = sidebar_visual::mark_tone(mark, active, unread, unlocked, routine_live);
        let selection = sidebar_visual::selection_rgb(light, basalt);
        let mark_color = match tone {
            MarkTone::Selection => (selection << 8) | 255,
            MarkTone::Text(alpha) => (p.text << 8) | (alpha * 255.).round() as u32,
        };
        let preview = if locked {
            String::new()
        } else {
            chat.extra
                .get("preview")
                .map(|preview| {
                    scoria::chat_preview::cached_words(
                        &json!({"preview":preview}),
                        &self.t("chat.you"),
                    )
                })
                .unwrap_or_default()
        };
        let time = self.sidebar_time(chat);
        let thumbnail = (!locked && !hovered)
            .then(|| {
                chat.extra
                    .get("preview")
                    .and_then(|preview| preview["photo"].as_str())
                    .and_then(|url| self.sidebar_state.thumbs.get(url))
                    .and_then(|image| image.clone())
            })
            .flatten();
        let mark_view = match mark {
            RowMark::Busy => {
                let accent = if light {
                    0x171717
                } else if basalt {
                    0xff7a3d
                } else {
                    0xfafafa
                };
                svg()
                    .path("sidebar-ghost.svg")
                    .w(design(15.))
                    .h(design(16.4))
                    .text_color(rgb(accent))
                    .into_any_element()
            }
            RowMark::Protected => svg()
                .path(if unlocked {
                    "sidebar-lock-open.svg"
                } else {
                    "sidebar-lock.svg"
                })
                .size(design(14.))
                .text_color(rgba(mark_color))
                .into_any_element(),
            RowMark::Routine => svg()
                .path("routine.svg")
                .size(design(14.))
                .text_color(rgba(mark_color))
                .into_any_element(),
            RowMark::Fork => svg()
                .path("fork.svg")
                .size(design(14.))
                .text_color(rgba(mark_color))
                .into_any_element(),
            RowMark::Quick => svg()
                .path("sidebar-bolt.svg")
                .size(design(13.))
                .text_color(rgba(mark_color))
                .into_any_element(),
            RowMark::Dot => {
                let size = if unread {
                    5. * sidebar_visual::UNREAD_DOT_SCALE
                } else {
                    5.
                };
                let dot = div()
                    .w(design(size))
                    .h(design(size))
                    .rounded_full()
                    .bg(rgba(mark_color));
                if unread {
                    dot.shadow(vec![BoxShadow {
                        color: rgba(
                            (selection << 8)
                                | (sidebar_visual::UNREAD_GLOW_ALPHA * 255.).round() as u32,
                        )
                        .into(),
                        offset: point(px(0.), px(0.)),
                        blur_radius: px(sidebar_visual::UNREAD_GLOW_RADIUS * zoom),
                        spread_radius: px(0.),
                        inset: false,
                    }])
                    .into_any_element()
                } else {
                    dot.into_any_element()
                }
            }
        };
        let veiled_text = locked.then(|| sidebar_visual::veiled(&chat.id));
        let veiled_width = veiled_text
            .as_ref()
            .map(|text| text.chars().count() as f32 * 7.8 + 14.)
            .unwrap_or(0.);
        let veiled_image = if let Some(text) = &veiled_text {
            let key = (chat.id.clone(), p.surface, zoom.to_bits());
            let cached = self.sidebar_state.veiled.borrow().get(&key).cloned();
            if cached.is_some() {
                cached
            } else {
                let svg = format!(
                    "<svg xmlns=\"http://www.w3.org/2000/svg\" width=\"{veiled_width}\" height=\"22\" viewBox=\"0 0 {veiled_width} 22\"><defs><filter id=\"veil\" x=\"-30%\" y=\"-60%\" width=\"160%\" height=\"220%\"><feGaussianBlur stdDeviation=\"3.5\"/></filter></defs><text x=\"7\" y=\"16\" font-family=\"Noto Sans, sans-serif\" font-size=\"14\" font-weight=\"500\" fill=\"#{:06x}\" opacity=\"0.5\" filter=\"url(#veil)\">{text}</text></svg>",
                    p.text
                );
                let rendered = cx
                    .svg_renderer()
                    .render_single_frame(svg.as_bytes(), zoom)
                    .ok();
                if let Some(image) = &rendered {
                    let mut cache = self.sidebar_state.veiled.borrow_mut();
                    if cache.len() > 512 {
                        cache.clear();
                    }
                    cache.insert(key, image.clone());
                }
                rendered
            }
        } else {
            None
        };
        let mut actions = div()
            .absolute()
            .right(design(4.))
            .top(design(12.))
            .flex()
            .items_center()
            .rounded(design(9.))
            .bg(rgb(p.raised));
        if can_split {
            let split_id = chat.id.clone();
            let split_key = split_id.clone();
            actions = actions.child(
                div()
                    .id(SharedString::from(format!("chat-split-{}", chat.id)))
                    .focusable()
                    .tab_stop(true)
                    .role(Role::Button)
                    .aria_label(self.t("split.open"))
                    .size(design(26.))
                    .flex()
                    .items_center()
                    .justify_center()
                    .rounded(design(7.))
                    .cursor_pointer()
                    .text_color(rgba((p.text << 8) | 128))
                    .hover(move |s| {
                        s.bg(rgba((p.text << 8) | 20))
                            .text_color(rgba((p.text << 8) | 235))
                    })
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(|_, _, _, cx| cx.stop_propagation()),
                    )
                    .on_click(cx.listener(move |this, _, window, cx| {
                        cx.stop_propagation();
                        this.command(
                            Command::Sidebar(SidebarCommand::Split(split_id.clone())),
                            window,
                            cx,
                        )
                    }))
                    .on_key_down(cx.listener(move |this, event: &KeyDownEvent, window, cx| {
                        if matches!(event.keystroke.key.as_str(), "enter" | "space") {
                            this.command(
                                Command::Sidebar(SidebarCommand::Split(split_key.clone())),
                                window,
                                cx,
                            );
                            window.prevent_default();
                            cx.stop_propagation();
                        }
                    }))
                    .child(
                        svg()
                            .path("split.svg")
                            .size(design(15.))
                            .text_color(rgba((p.text << 8) | 128)),
                    ),
            );
        }
        let pin_id = chat.id.clone();
        let pin_key = pin_id.clone();
        actions = actions.child(
            div()
                .id(SharedString::from(format!("chat-pin-{}", chat.id)))
                .focusable()
                .tab_stop(true)
                .role(Role::Button)
                .aria_label(self.t(if chat.pinned {
                    "chat.unpin"
                } else {
                    "chat.pin"
                }))
                .size(design(26.))
                .flex()
                .items_center()
                .justify_center()
                .rounded(design(7.))
                .cursor_pointer()
                .text_color(if chat.pinned {
                    rgba((p.text << 8) | 217)
                } else {
                    rgba((p.text << 8) | 128)
                })
                .hover(move |s| {
                    s.bg(rgba((p.text << 8) | 20))
                        .text_color(rgba((p.text << 8) | 235))
                })
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(|_, _, _, cx| cx.stop_propagation()),
                )
                .on_click(cx.listener(move |this, _, window, cx| {
                    cx.stop_propagation();
                    this.command(
                        Command::Sidebar(SidebarCommand::Pin(pin_id.clone())),
                        window,
                        cx,
                    )
                }))
                .on_key_down(cx.listener(move |this, event: &KeyDownEvent, window, cx| {
                    if matches!(event.keystroke.key.as_str(), "enter" | "space") {
                        this.command(
                            Command::Sidebar(SidebarCommand::Pin(pin_key.clone())),
                            window,
                            cx,
                        );
                        window.prevent_default();
                        cx.stop_propagation();
                    }
                }))
                .child(
                    svg()
                        .path(if chat.pinned {
                            "sidebar-pin-on.svg"
                        } else {
                            "sidebar-pin.svg"
                        })
                        .size(design(15.))
                        .text_color(if chat.pinned {
                            rgba((p.text << 8) | 217)
                        } else {
                            rgba((p.text << 8) | 128)
                        }),
                ),
        );
        let more_id = chat.id.clone();
        let more_key = more_id.clone();
        actions = actions.child(
            div()
                .id(SharedString::from(format!("chat-more-{}", chat.id)))
                .focusable()
                .tab_stop(true)
                .role(Role::Button)
                .aria_label(self.t("chat.more"))
                .size(design(26.))
                .flex()
                .items_center()
                .justify_center()
                .rounded(design(7.))
                .cursor_pointer()
                .text_color(rgba((p.text << 8) | 128))
                .hover(move |s| {
                    s.bg(rgba((p.text << 8) | 20))
                        .text_color(rgba((p.text << 8) | 235))
                })
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(|_, _, _, cx| cx.stop_propagation()),
                )
                .on_click(cx.listener(move |this, _, window, cx| {
                    cx.stop_propagation();
                    this.open_sidebar_chat_menu(&more_id, window, cx)
                }))
                .on_key_down(cx.listener(move |this, event: &KeyDownEvent, window, cx| {
                    if matches!(event.keystroke.key.as_str(), "enter" | "space") {
                        this.open_sidebar_chat_menu(&more_key, window, cx);
                        window.prevent_default();
                        cx.stop_propagation();
                    }
                }))
                .child(
                    svg()
                        .path("sidebar-more.svg")
                        .size(design(15.))
                        .text_color(rgba((p.text << 8) | 128)),
                ),
        );
        let hover_id = id.clone();
        let title_view = if let Some(text) = veiled_text {
            if let Some(image) = veiled_image {
                div()
                    .w_full()
                    .min_w_0()
                    .overflow_hidden()
                    .child(img(image).w(design(veiled_width)).h(design(22.)))
                    .into_any_element()
            } else {
                div()
                    .w_full()
                    .min_w_0()
                    .truncate()
                    .text_color(rgba((p.text << 8) | 128))
                    .child(text)
                    .into_any_element()
            }
        } else {
            div()
                .w_full()
                .min_w_0()
                .truncate()
                .child(title.to_owned())
                .into_any_element()
        };
        let tooltip_label = locked.then(|| locked_label.clone());
        let aria_label = if locked {
            locked_label.clone()
        } else {
            title.to_owned()
        };
        div()
            .id(SharedString::from(format!("chat-{}", chat.id)))
            .role(Role::Button)
            .track_focus(&self.chrome_row_focus(&chat.id, cx))
            .tab_index(0)
            .aria_label(aria_label)
            .relative()
            .flex()
            .gap(design(10.))
            .items_center()
            .h(design(50.))
            .pl(design(10. + depth as f32 * 16.))
            .pr(design(if hovered { 86. } else { 8. }))
            .rounded(design(9.))
            .cursor_pointer()
            .text_size(design(14.))
            .when(active, |s| s.bg(rgb(p.raised)))
            .hover(move |s| s.bg(rgb(p.raised)))
            .when_some(tooltip_label, |row, label| {
                row.tooltip(move |_, cx| {
                    cx.new(|_| super::ask_panel::AskTooltip(label.clone()))
                        .into()
                })
            })
            .on_hover(cx.listener(move |this, is_hovered, _, cx| {
                let mut slot = this.sidebar_state.hovered_chat.borrow_mut();
                let changed = if *is_hovered {
                    if slot.as_deref() == Some(hover_id.as_str()) {
                        false
                    } else {
                        *slot = Some(hover_id.clone());
                        true
                    }
                } else if slot.as_deref() == Some(hover_id.as_str()) {
                    *slot = None;
                    true
                } else {
                    false
                };
                drop(slot);
                if changed {
                    cx.notify();
                }
            }))
            .on_click(cx.listener(move |this, _, window, cx| {
                this.command(Command::Open(id.clone()), window, cx)
            }))
            .on_mouse_down(
                MouseButton::Right,
                cx.listener(move |this, _, window, cx| {
                    cx.stop_propagation();
                    this.open_sidebar_chat_menu(&context_id, window, cx);
                }),
            )
            .on_key_down(cx.listener(move |this, event: &KeyDownEvent, window, cx| {
                if event.keystroke.key == "f10" && event.keystroke.modifiers.shift
                    || event.keystroke.key == "contextmenu"
                {
                    this.open_sidebar_chat_menu(&keyboard, window, cx);
                    window.prevent_default();
                    cx.stop_propagation();
                }
            }))
            .when(can_drag, |row| {
                row.on_drag(
                    SidebarDrag {
                        id: chat.id.clone(),
                        title: title.to_owned(),
                        mode: self.workspace_mode.state.mode,
                    },
                    |drag, _, _, cx| cx.new(|_| SidebarDragView(drag.title.clone())),
                )
            })
            .child(
                div()
                    .relative()
                    .w(design(18.))
                    .h(design(18.))
                    .flex_shrink_0()
                    .flex()
                    .items_center()
                    .justify_center()
                    .child(mark_view),
            )
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .flex_col()
                    .gap(design(2.))
                    .child(title_view)
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(design(6.))
                            .text_size(design(12.))
                            .text_color(rgb(p.muted))
                            .when(!hovered, |line| {
                                line.child(div().flex_shrink_0().child(time))
                            })
                            .child(div().flex_1().truncate().child(preview)),
                    ),
            )
            .when_some(thumbnail, |row, image| {
                row.child(
                    img(image)
                        .size(design(32.))
                        .rounded(design(8.))
                        .object_fit(ObjectFit::Cover),
                )
            })
            .when(hovered, |row| row.child(actions))
            .into_any_element()
    }
    /// Fork rows under one pair root, with the same rules as Source `pairChats`
    /// `branch`: other pair roots start their own group, never nest here.
    fn pair_branch_rows(
        &self,
        root: usize,
        roots: &std::collections::BTreeSet<String>,
        plain: bool,
    ) -> Vec<(usize, usize)> {
        let fits = |chat: &Chat| {
            !chat.temporary
                && !chat.archived
                && !chat.trashed
                && (chat.extra.get("kind").and_then(Value::as_str) == Some("chat")) == plain
        };
        let mut members = std::collections::BTreeSet::new();
        members.insert(self.library.chats[root].id.clone());
        loop {
            let mut changed = false;
            for chat in &self.library.chats {
                if !fits(chat) || roots.contains(&chat.id) || members.contains(&chat.id) {
                    continue;
                }
                if let Some(parent) = chat.extra.get("fork").and_then(Value::as_str)
                    && parent != chat.id
                    && members.contains(parent)
                {
                    members.insert(chat.id.clone());
                    changed = true;
                }
            }
            if !changed {
                break;
            }
        }
        let indices: Vec<usize> = self
            .library
            .chats
            .iter()
            .enumerate()
            .filter(|(_, chat)| members.contains(&chat.id))
            .map(|(index, _)| index)
            .collect();
        let nodes: Vec<Node<'_>> = indices
            .iter()
            .map(|index| {
                let chat = &self.library.chats[*index];
                Node {
                    id: &chat.id,
                    parent: chat.extra.get("fork").and_then(Value::as_str),
                    updated: chat.updated,
                }
            })
            .collect();
        chat_tree::tree(&nodes)
            .into_iter()
            .map(|row| (indices[row.index], row.depth))
            .collect()
    }

    fn sidebar_pair_group(&self, view: &PairView, cx: &Context<Self>) -> AnyElement {
        let p = self.palette();
        let pane = self.split.as_ref().map(|pane| pane.read(cx));
        let active = self.split_open
            && self.active.as_deref() == Some(view.pair.left.as_str())
            && pane.and_then(|pane| pane.active.as_deref()) == Some(view.pair.right.as_str());
        let border = if active {
            rgba((p.text << 8) | 0x38)
        } else {
            rgba((p.text << 8) | 0x1f)
        };
        let label = self.t("split.label");
        let close_label = self.t("split.close");
        let unpair = view.pair.left.clone();
        let head = div()
            .h(design(28.))
            .flex()
            .items_center()
            .justify_between()
            .pl(design(8.))
            .pr(design(2.))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(design(7.))
                    .text_size(design(11.))
                    .text_color(rgb(p.muted))
                    .child(
                        svg()
                            .path("split.svg")
                            .size(design(14.))
                            .text_color(rgb(p.muted)),
                    )
                    .child(label),
            )
            .child(
                div()
                    .id(SharedString::from(format!("pair-close-{}", view.pair.left)))
                    .size(design(24.))
                    .flex()
                    .items_center()
                    .justify_center()
                    .rounded(design(8.))
                    .cursor_pointer()
                    .focusable()
                    .tab_stop(true)
                    .role(Role::Button)
                    .aria_label(close_label)
                    .text_color(rgb(p.muted))
                    .hover(move |s| s.bg(rgb(p.raised)))
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.command(
                            Command::Sidebar(SidebarCommand::Unpair(unpair.clone())),
                            window,
                            cx,
                        )
                    }))
                    .child(
                        svg()
                            .path("settings-close.svg")
                            .size(design(12.))
                            .text_color(rgb(p.muted)),
                    ),
            );
        let mut group = div()
            .id(SharedString::from(format!("chat-pair-{}", view.pair.left)))
            .role(Role::Group)
            .aria_label(self.t("split.label"))
            .flex()
            .flex_col()
            .mt(design(4.))
            .mb(design(8.))
            .p(design(6.))
            .rounded(design(16.))
            .border(design(1.))
            .border_color(border)
            .child(head);
        for (index, depth) in &view.rows {
            let chat = &self.library.chats[*index];
            group = group.child(self.sidebar_chat_row(chat, *depth, cx));
        }
        group.into_any_element()
    }
    pub(super) fn sidebar_time(&self, chat: &Chat) -> String {
        use chrono::{Datelike, Timelike};
        use scoria::sidebar_model::{self, Age, age};
        let now = chrono::Utc::now().timestamp_millis();
        if chat
            .extra
            .get("routine")
            .is_some_and(scoria::localization::js_truthy)
        {
            let next = self
                .sidebar_state
                .routine_items
                .iter()
                .filter(|routine| routine.chat == chat.id && routine.live())
                .map(|routine| routine.next)
                .min();
            return next
                .and_then(chrono::DateTime::from_timestamp_millis)
                .map(|date| {
                    let date = date.with_timezone(&chrono::Local);
                    if date.timestamp_millis().saturating_sub(now) < 86_400_000 {
                        sidebar_model::clock(&self.prefs.language, date.hour(), date.minute())
                    } else if date.timestamp_millis().saturating_sub(now) < 604_800_000 {
                        sidebar_model::weekday(
                            &self.prefs.language,
                            date.weekday().num_days_from_sunday(),
                        )
                    } else {
                        sidebar_model::month_day(&self.prefs.language, date.month(), date.day())
                    }
                })
                .unwrap_or_default();
        }
        match age(chat.updated, now) {
            Age::Now => self.t("time.now"),
            Age::Minutes(n) => self.t("time.minutes").replace("{n}", &n.to_string()),
            Age::Hours(n) => self.t("time.hours").replace("{n}", &n.to_string()),
            Age::Days(n) => self.t("time.days").replace("{n}", &n.to_string()),
            Age::Weeks(n) => format!("{n}w"),
            Age::Date => chrono::DateTime::from_timestamp_millis(chat.updated)
                .map(|date| {
                    let date = date.with_timezone(&chrono::Local);
                    sidebar_model::month_day(&self.prefs.language, date.month(), date.day())
                })
                .unwrap_or_default(),
        }
    }
}
