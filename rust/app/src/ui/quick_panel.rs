use super::*;
use scoria::quick_config::Config;
use std::{
    cell::RefCell,
    collections::VecDeque,
    rc::{Rc, Weak},
};

#[derive(Clone)]
pub enum QuickCommand {
    #[allow(dead_code)]
    Show,
    Hide,
    Renew,
    Expand,
    Delete,
    Enabled,
    #[allow(dead_code)]
    Shortcut,
    Settings(String),
}
pub(crate) enum Request {
    Show,
    Toggle,
    Hide,
    Renew,
    Expand,
    Delete,
    Settings(String),
    Enabled(bool),
    Shortcut(String),
    Record(bool),
    Geometry {
        resize: bool,
        reset: bool,
        at: (f64, f64),
    },
}
pub(super) struct QuickUi {
    pub registry: Weak<RefCell<Desktop>>,
    pub is_quick: bool,
    pub(super) hidden: bool,
    pub(super) unseen: bool,
    pub(super) deleting: bool,
    delete_armed: Option<std::time::Instant>,
    recording: bool,
    record_focus: FocusHandle,
    interceptor: Option<Subscription>,
    blur: Option<Subscription>,
}
impl QuickUi {
    pub fn new(cx: &App) -> Self {
        Self {
            registry: Weak::new(),
            is_quick: false,
            hidden: true,
            unseen: false,
            deleting: false,
            delete_armed: None,
            recording: false,
            record_focus: cx.focus_handle(),
            interceptor: None,
            blur: None,
        }
    }
}
type FactoryFn = dyn Fn(&mut Window, &mut Context<Scoria>) -> Scoria;
#[derive(Clone)]
pub(crate) struct PeerFactory(Rc<FactoryFn>);
impl PeerFactory {
    fn create(&self, window: &mut Window, cx: &mut Context<Scoria>) -> Scoria {
        (self.0)(window, cx)
    }
    fn entity(&self, window: &mut Window, cx: &mut App) -> Entity<Scoria> {
        cx.new(|cx| self.create(window, cx))
    }
}
pub(crate) struct Desktop {
    pub main: WindowHandle<Scoria>,
    pub main_entity: WeakEntity<Scoria>,
    pub quick: Option<WindowHandle<QuickShell>>,
    pub selected: Option<WeakEntity<Scoria>>,
    pub requests: VecDeque<Request>,
    pub config: Config,
    pub profile: PathBuf,
    pub error: String,
    pub shortcut_failed: bool,
    pub factory: PeerFactory,
    pub photos: Vec<(AnyWindowHandle, Option<WeakEntity<Scoria>>)>,
}
impl Desktop {
    pub fn attach(main: &Entity<Scoria>, window: &mut Window, cx: &mut App) -> Rc<RefCell<Self>> {
        let root = main.read(cx);
        let profile = root.profile.clone();
        let config = Config::load(&profile);
        let error = config
            .as_ref()
            .err()
            .map(ToString::to_string)
            .unwrap_or_default();
        let value = Rc::new(RefCell::new(Self {
            main: window.window_handle().downcast().unwrap(),
            main_entity: main.downgrade(),
            quick: None,
            selected: None,
            requests: VecDeque::new(),
            config: config.unwrap_or_default(),
            profile,
            error,
            shortcut_failed: false,
            factory: root.peer_factory(),
            photos: Vec::new(),
        }));
        let shortcut = value.borrow().config.shortcut.clone();
        main.update(cx, |root, cx| {
            root.quick.registry = Rc::downgrade(&value);
            root.inputs["quick-shortcut"]
                .update(cx, |input, cx| input.set_text(shortcut, window, cx));
        });
        value
    }
}

pub(crate) struct QuickShell {
    pub active: Entity<Scoria>,
    retired: Vec<Entity<Scoria>>,
    registry: Weak<RefCell<Desktop>>,
    factory: PeerFactory,
    delete_pending: bool,
}
impl QuickShell {
    pub fn new(
        factory: PeerFactory,
        registry: Weak<RefCell<Desktop>>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let active = factory.entity(window, cx);
        active.update(cx, |pane, _| {
            pane.quick.registry = registry.clone();
            pane.quick.is_quick = true;
            pane.force_quick_workspace();
        });
        if let Some(registry) = registry.upgrade() {
            registry.borrow_mut().selected = Some(active.downgrade());
        }
        Self {
            active,
            retired: Vec::new(),
            registry,
            factory,
            delete_pending: false,
        }
    }
    fn blank(&self, window: &mut Window, cx: &mut Context<Self>) -> Entity<Scoria> {
        let pane = self.factory.entity(window, cx);
        pane.update(cx, |pane, _| {
            pane.quick.registry = self.registry.clone();
            pane.quick.is_quick = true;
            pane.force_quick_workspace();
        });
        pane
    }
    fn selected(&self) {
        if let Some(registry) = self.registry.upgrade() {
            registry.borrow_mut().selected = Some(self.active.downgrade());
        }
    }
    pub fn set_hidden(&self, hidden: bool, cx: &mut Context<Self>) {
        for pane in std::iter::once(&self.active).chain(&self.retired) {
            pane.update(cx, |pane, _| {
                pane.quick.hidden = hidden;
                if hidden {
                    pane.quick.delete_armed = None;
                }
            });
            if hidden {
                pane.update(cx, |pane, cx| pane.close_photo(false, cx));
            }
        }
    }
    pub fn shown(
        &mut self,
        away_ms: u128,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> anyhow::Result<()> {
        let pane = self.active.read(cx);
        if scoria::quick_config::renew_after_absence(
            pane.active.is_some(),
            pane.busy,
            pane.quick.unseen,
            away_ms,
        ) {
            self.renew(window, cx)?;
        }
        Ok(())
    }
    pub fn visible(&self, cx: &mut Context<Self>) {
        self.set_hidden(false, cx);
        self.active.update(cx, |pane, _| pane.quick.unseen = false);
    }
    pub fn report_error(&self, error: String, cx: &mut Context<Self>) {
        self.active.update(cx, |pane, cx| {
            pane.status = error;
            cx.notify();
        });
    }
    pub fn focus(&self, window: &mut Window, cx: &mut Context<Self>) {
        window.focus(&self.active.read(cx).composer.read(cx).focus_handle(cx), cx);
        window.refresh();
        window.activate_window();
    }
    pub fn renew(&mut self, window: &mut Window, cx: &mut Context<Self>) -> anyhow::Result<()> {
        anyhow::ensure!(
            !self.delete_pending,
            "Wait for the quick chat deletion to finish."
        );
        self.active.update(cx, |pane, _| pane.persist_checked())?;
        let next = self.blank(window, cx);
        let hidden = self.active.read(cx).quick.hidden;
        next.update(cx, |pane, _| pane.quick.hidden = hidden);
        let previous = std::mem::replace(&mut self.active, next);
        if previous.read(cx).busy {
            self.retired.push(previous);
        } else {
            drop(previous);
        }
        self.selected();
        self.prune(cx);
        self.focus(window, cx);
        cx.notify();
        Ok(())
    }
    pub fn prune(&mut self, cx: &mut Context<Self>) {
        self.retired.retain(|pane| {
            pane.read(cx).busy || pane.update(cx, |pane, _| pane.persist_checked()).is_err()
        });
    }
    pub fn owns(&self, id: &str, cx: &App) -> bool {
        std::iter::once(&self.active)
            .chain(&self.retired)
            .any(|pane| pane.read(cx).active.as_deref() == Some(id))
    }
    /// Return true for a busy owner (selected in this window), false only after idle ownership is released.
    pub fn claim(
        &mut self,
        id: &str,
        allow_idle: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> anyhow::Result<bool> {
        anyhow::ensure!(!self.delete_pending, "This quick chat is being deleted.");
        self.prune(cx);
        if self.active.read(cx).active.as_deref() == Some(id) {
            if self.active.read(cx).busy {
                self.focus(window, cx);
                return Ok(true);
            }
            anyhow::ensure!(
                allow_idle,
                "The main chat is busy; leave the quick chat here until it finishes."
            );
            self.renew(window, cx)?;
            return Ok(false);
        }
        if let Some(at) = self
            .retired
            .iter()
            .position(|pane| pane.read(cx).active.as_deref() == Some(id))
        {
            let claimed = self.retired[at].clone();
            if !claimed.read(cx).busy {
                anyhow::ensure!(
                    allow_idle,
                    "The main chat is busy; leave the quick chat here until it finishes."
                );
                claimed.update(cx, |pane, _| pane.persist_checked())?;
                self.retired.remove(at);
                drop(claimed);
                return Ok(false);
            }
            self.active.update(cx, |pane, _| pane.persist_checked())?;
            self.retired.remove(at);
            let previous = std::mem::replace(&mut self.active, claimed);
            if previous.read(cx).busy {
                self.retired.push(previous);
            } else {
                drop(previous);
            }
            self.selected();
            self.focus(window, cx);
            cx.notify();
            return Ok(true);
        }
        Ok(false)
    }
    pub fn expand_id(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> anyhow::Result<Option<String>> {
        anyhow::ensure!(!self.delete_pending, "This quick chat is being deleted.");
        if self.active.read(cx).busy {
            return Ok(None);
        }
        let id = self.active.read(cx).active.clone();
        if id.is_some() {
            self.renew(window, cx)?;
        }
        Ok(id)
    }
    pub fn delete(&mut self, cx: &mut Context<Self>) -> anyhow::Result<()> {
        self.active.update(cx, |pane, _| {
            pane.persist_checked()?;
            if pane.active.is_some() {
                pane.quick.deleting = true;
                pane.cancel.store(true, Ordering::Release);
                pane.answer_approval(None, false);
                pane.status = "Deleting quick chat…".into();
            }
            Ok::<_, anyhow::Error>(())
        })?;
        self.delete_pending = self.active.read(cx).active.is_some();
        cx.notify();
        Ok(())
    }
    pub fn finish_delete(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> anyhow::Result<()> {
        if !self.delete_pending || self.active.read(cx).busy {
            return Ok(());
        }
        let outcome = self.active.update(cx, |pane, _| {
            pane.persist_checked()?;
            let id = pane
                .active
                .clone()
                .ok_or_else(|| anyhow::anyhow!("The quick chat to delete no longer exists"))?;
            let service = pane.routines.service.clone();
            let deleted = if let Some(service) = service {
                service.delete_chat(&id)?
            } else {
                scoria::model::delete_permanently(&pane.store, &id, || Ok(()))?
            };
            pane.revoke_helpers(&id);
            if let Some(chat) = deleted {
                scoria::model::release_chat_folder(&chat.chat, &scoria::model::chats_home());
                return Ok(chat.cleanup_error);
            }
            Ok::<_, anyhow::Error>(None)
        });
        self.delete_pending = false;
        self.active
            .update(cx, |pane, _| pane.quick.deleting = false);
        let cleanup_error = outcome?;
        // No worker can checkpoint after busy=false; its replacement loads the freshly deleted index.
        let next = self.blank(window, cx);
        let previous = std::mem::replace(&mut self.active, next);
        // Scoria::drop persists normal panes. A committed deletion has released this owner permanently.
        previous.update(cx, |pane, _| {
            pane.active = None;
            pane.unlocked.clear();
            pane.read_only = true;
        });
        drop(previous);
        if let Some(error) = cleanup_error {
            self.report_error(error, cx);
        }
        self.selected();
        self.focus(window, cx);
        cx.notify();
        Ok(())
    }
    pub fn busy(&self, cx: &App) -> bool {
        std::iter::once(&self.active)
            .chain(&self.retired)
            .any(|pane| pane.read(cx).busy)
    }
    pub fn busy_id(&self, id: &str, cx: &App) -> bool {
        std::iter::once(&self.active)
            .chain(&self.retired)
            .any(|pane| pane.read(cx).busy && pane.read(cx).active.as_deref() == Some(id))
    }
    pub fn cancel_all(&self, cx: &App) {
        for pane in std::iter::once(&self.active).chain(&self.retired) {
            pane.read(cx).cancel.store(true, Ordering::Release);
        }
    }
}
impl Render for QuickShell {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        window.set_rem_size(px(16. * size_ui::resolved(window, cx)));
        div()
            .relative()
            .size_full()
            .child(self.active.clone())
            .child(
                div()
                    .absolute()
                    .right(design(4.))
                    .bottom(design(4.))
                    .w(design(18.))
                    .h(design(18.))
                    .flex()
                    .items_center()
                    .justify_center()
                    .child(
                        svg()
                            .path("resize-corner.svg")
                            .size(design(12.))
                            .text_color(rgb(self.active.read(cx).palette().muted)),
                    )
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(|this, event: &MouseDownEvent, _, _| {
                            if let Some(registry) = this.registry.upgrade() {
                                registry.borrow_mut().requests.push_back(Request::Geometry {
                                    resize: true,
                                    reset: event.click_count == 2,
                                    at: (
                                        f32::from(event.position.x).into(),
                                        f32::from(event.position.y).into(),
                                    ),
                                });
                            }
                        }),
                    ),
            )
    }
}

impl Scoria {
    fn finish_quick_record(&mut self, cx: &mut Context<Self>) {
        if !self.quick.recording {
            return;
        }
        self.quick.recording = false;
        self.quick.interceptor = None;
        if let Some(registry) = self.quick.registry.upgrade() {
            registry
                .borrow_mut()
                .requests
                .push_back(Request::Record(false));
        }
        cx.notify();
    }
    fn quick_record(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.quick.recording {
            self.finish_quick_record(cx);
            return;
        }
        let Some(registry) = self.quick.registry.upgrade() else {
            return;
        };
        if !registry.borrow().config.on {
            return;
        }
        self.quick.recording = true;
        registry
            .borrow_mut()
            .requests
            .push_back(Request::Record(true));
        let focus = self.quick.record_focus.clone();
        window.focus(&focus, cx);
        self.quick.blur =
            Some(cx.on_blur(&focus, window, |this, _, cx| this.finish_quick_record(cx)));
        let view = cx.entity().downgrade();
        let handle = window.window_handle();
        self.quick.interceptor = Some(cx.intercept_keystrokes(move |event, window, cx| {
            if window.window_handle() != handle {
                return;
            }
            let _ = view.update(cx, |this, cx| this.quick_record_key(&event.keystroke, cx));
            window.prevent_default();
            cx.stop_propagation();
        }));
        cx.notify();
    }
    fn quick_record_key(&mut self, key: &Keystroke, cx: &mut Context<Self>) {
        if !self.quick.recording {
            return;
        }
        if key.key == "escape" {
            self.finish_quick_record(cx);
            return;
        }
        let mut name = match key.key.as_str() {
            "space" => "Space".into(),
            "enter" | "return" => "Enter".into(),
            "tab" => "Tab".into(),
            "backspace" => "Backspace".into(),
            "delete" => "Delete".into(),
            "insert" => "Insert".into(),
            "home" => "Home".into(),
            "end" => "End".into(),
            "pageup" | "page-up" => "PageUp".into(),
            "pagedown" | "page-down" => "PageDown".into(),
            "up" => "Up".into(),
            "down" => "Down".into(),
            "left" => "Left".into(),
            "right" => "Right".into(),
            value => value.to_ascii_uppercase(),
        };
        if key.modifiers.shift
            && let Some(at) = "!@#$%^&*()_+{}|:\"<>?~"
                .chars()
                .position(|c| name == c.to_string())
        {
            name = "1234567890-=[]\\;',./`"
                .chars()
                .nth(at)
                .unwrap()
                .to_string();
        }
        let mut parts = Vec::new();
        if key.modifiers.control {
            parts.push("Control".to_string());
        }
        if key.modifiers.alt {
            parts.push("Alt".into());
        }
        if key.modifiers.shift {
            parts.push("Shift".into());
        }
        if key.modifiers.platform {
            parts.push(
                if cfg!(target_os = "macos") {
                    "Command"
                } else {
                    "Super"
                }
                .into(),
            );
        }
        parts.push(name);
        let shortcut = parts.join("+");
        if !scoria::quick_config::valid_shortcut(&shortcut) {
            return;
        }
        self.finish_quick_record(cx);
        if let Some(registry) = self.quick.registry.upgrade() {
            registry
                .borrow_mut()
                .requests
                .push_back(Request::Shortcut(shortcut));
        }
    }
    fn peer_factory(&self) -> PeerFactory {
        let profile = self.profile.clone();
        let store = self.store.clone();
        let read_only = self.read_only;
        let providers = self.shared_providers.clone();
        let models = self.shared_models.clone();
        let edited = self.model_picker.edited.clone();
        let configured = self.model_picker.configured.clone();
        let manual = self.model_picker.manual.clone();
        let catalogues = self.model_picker.catalogues.clone();
        let browser = self.browser.manager.clone();
        let skills = self.skills.service.clone();
        let auth = self.auth.service.clone();
        let context = self.user_context.service.clone();
        let backdrop = self.backdrops.service.clone();
        let awake = self.awake.service.clone();
        let notify = self.notifications.service.clone();
        let native = self.notifications.native.clone();
        let owner = self.notifications.owner.clone();
        let protection = self.protection_changing.clone();
        let routines = self.routines.service.clone();
        let busy = self.routines.busy.clone();
        let mcp = self.mcp.peer();
        let basalt = self.basalt.peer();
        let copilot = self.copilot.peer();
        let antigravity = self.antigravity.peer();
        PeerFactory(Rc::new(move |window, cx| {
            let mut pane = Self::new(profile.clone(), None, None, false, window, cx);
            pane.store = store.clone();
            pane.read_only |= read_only;
            pane.shared_providers = providers.clone();
            pane.shared_models = models.clone();
            pane.model_picker.edited = edited.clone();
            pane.model_picker.configured = configured.clone();
            pane.model_picker.manual = manual.clone();
            pane.model_picker.catalogues = catalogues.clone();
            if let Ok(value) = providers.lock() {
                pane.providers = value.clone();
            }
            if let Ok(value) = models.lock() {
                pane.models = value.clone();
            }
            pane.browser.manager = browser.clone();
            pane.skills.service = skills.clone();
            pane.auth.service = auth.clone();
            pane.user_context.service = context.clone();
            pane.backdrops.service = backdrop.clone();
            pane.awake.service = awake.clone();
            pane.notifications.service = notify.clone();
            pane.notifications.native = native.clone();
            pane.notifications.owner = owner.clone();
            pane.protection_changing = protection.clone();
            pane.routines.service = routines.clone();
            pane.routines.busy = busy.clone();
            pane.mcp = mcp.peer();
            pane.basalt = basalt.peer();
            pane.copilot = copilot.peer();
            pane.antigravity = antigravity.peer();
            pane.sidebar = false;
            pane.is_pane = true;
            pane.parent = None;
            pane
        }))
    }
    pub(super) fn quick_command(&mut self, command: QuickCommand, cx: &mut Context<Self>) {
        if matches!(command, QuickCommand::Delete) {
            if self.active.is_none() {
                return;
            }
            let now = std::time::Instant::now();
            let armed = self
                .quick
                .delete_armed
                .take()
                .is_some_and(|at| now.duration_since(at) < Duration::from_secs(3));
            if !armed {
                self.quick.delete_armed = Some(now);
                cx.spawn(async move |this, cx| {
                    cx.background_executor().timer(Duration::from_secs(3)).await;
                    let _ = this.update(cx, |this, cx| {
                        if this.quick.delete_armed == Some(now) {
                            this.quick.delete_armed = None;
                            cx.notify();
                        }
                    });
                })
                .detach();
                cx.notify();
                return;
            }
        } else {
            self.quick.delete_armed = None;
        }
        let Some(registry) = self.quick.registry.upgrade() else {
            self.status = "Quick chat is not available on this display backend yet.".into();
            return;
        };
        let mut registry = registry.borrow_mut();
        let request = match command {
            QuickCommand::Show => Request::Show,
            QuickCommand::Hide => Request::Hide,
            QuickCommand::Renew => Request::Renew,
            QuickCommand::Expand => Request::Expand,
            QuickCommand::Delete => Request::Delete,
            QuickCommand::Settings(page) => Request::Settings(page),
            QuickCommand::Enabled => Request::Enabled(!registry.config.on),
            QuickCommand::Shortcut => Request::Shortcut(self.input_text("quick-shortcut", cx)),
        };
        registry.requests.push_back(request);
    }
    pub(crate) fn quick_open_id(
        &mut self,
        id: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> anyhow::Result<()> {
        anyhow::ensure!(
            self.quick_can_accept(),
            "The main chat is busy; leave the quick chat here until it finishes."
        );
        self.persist_checked()?;
        self.library = Library::load(&self.store)?;
        self.open_chat(id, window, cx);
        Ok(())
    }
    pub(crate) fn quick_can_accept(&self) -> bool {
        !self.busy
            && self.pending_approval.is_none()
            && !self.read_only
            && !self.protection_changing.load(Ordering::Acquire)
    }
    pub(crate) fn quick_prepare_accept(&mut self) -> anyhow::Result<()> {
        anyhow::ensure!(
            self.quick_can_accept(),
            "The main chat is busy; leave this quick chat here until it finishes."
        );
        self.persist_checked()
    }
    pub(super) fn quick_busy_id(&self, id: &str, cx: &App) -> bool {
        self.quick
            .registry
            .upgrade()
            .and_then(|r| r.borrow().quick)
            .is_some_and(|h| {
                h.read_with(cx, |shell, cx| shell.busy_id(id, cx))
                    .unwrap_or(true)
            })
    }
    pub(super) fn quick_looking_keys(
        &self,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Option<Vec<String>> {
        let Some(registry) = self.quick.registry.upgrade() else {
            let mut ids = Vec::new();
            let looking = window.is_visible() && window.is_window_active();
            let candidates = if (self.is_pane || self.routine_worker)
                && let Some(owner) = self
                    .notifications
                    .owner
                    .upgrade()
                    .filter(|owner| owner.entity_id() != cx.entity_id())
            {
                let root = owner.read(cx);
                if looking {
                    ids.extend(root.active.clone());
                    if root.split_open
                        && let Some(split) = &root.split
                    {
                        if split.entity_id() == cx.entity_id() {
                            ids.extend(self.active.clone());
                        } else {
                            ids.extend(split.read(cx).active.clone());
                        }
                    }
                }
                // A split can be the mutable current entity: do not read it again through its parent.
                let mut photos = Vec::new();
                if self.is_pane && !self.routine_worker {
                    photos.extend(self.photo_candidates(cx.entity().downgrade(), cx));
                }
                if self.routine_worker || !root.split_open {
                    photos.extend(root.photo_candidates(owner.downgrade(), cx));
                }
                photos
            } else {
                if looking {
                    ids.extend(self.active.clone());
                    if let Some(split) = self.split.as_ref().filter(|_| self.split_open) {
                        ids.extend(split.read(cx).active.clone());
                    }
                }
                self.photo_candidates(cx.entity().downgrade(), cx)
            };
            for (handle, owner) in candidates {
                if handle
                    .update(cx, |_, window, _| {
                        window.is_visible() && window.is_window_active()
                    })
                    .unwrap_or(false)
                    && let Some(owner) = owner.and_then(|owner| owner.upgrade())
                {
                    if owner.entity_id() == cx.entity_id() {
                        ids.extend(self.active.clone());
                    } else {
                        ids.extend(owner.read(cx).active.clone());
                    }
                }
            }
            return Some(ids.into_iter().map(|id| format!("chat:{id}")).collect());
        };
        let registry = registry.borrow();
        let mut candidates: Vec<(AnyWindowHandle, Option<WeakEntity<Scoria>>)> =
            vec![(registry.main.into(), Some(registry.main_entity.clone()))];
        if let Some(quick) = registry.quick {
            candidates.push((quick.into(), registry.selected.clone()));
        }
        candidates.extend(registry.photos.clone());
        drop(registry);
        let mut ids = Vec::new();
        for (handle, view) in candidates {
            let looking = if handle == window.window_handle() {
                window.is_visible() && window.is_window_active()
            } else {
                handle
                    .update(cx, |_, window, _| {
                        window.is_visible() && window.is_window_active()
                    })
                    .unwrap_or(false)
            };
            if !looking {
                continue;
            }
            if let Some(view) = view.and_then(|v| v.upgrade()) {
                if view.entity_id() == cx.entity_id() {
                    ids.extend(self.active.clone());
                    if self.split_open
                        && let Some(pane) = &self.split
                    {
                        ids.extend(pane.read(cx).active.clone());
                    }
                } else {
                    let root = view.read(cx);
                    ids.extend(root.active.clone());
                    if root.split_open
                        && let Some(pane) = &root.split
                    {
                        if pane.entity_id() == cx.entity_id() {
                            ids.extend(self.active.clone());
                        } else {
                            ids.extend(pane.read(cx).active.clone());
                        }
                    }
                }
            }
        }
        Some(ids.into_iter().map(|id| format!("chat:{id}")).collect())
    }
    pub(crate) fn quick_open_settings(&mut self, page: String, cx: &mut Context<Self>) {
        self.settings = Some(page);
        cx.notify();
    }
    pub(crate) fn quick_shortcut_text(
        &mut self,
        text: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.inputs["quick-shortcut"].update(cx, |input, cx| input.set_text(text, window, cx));
    }
    pub(super) fn claim_quick_owner(
        &mut self,
        id: &str,
        cx: &mut Context<Self>,
    ) -> anyhow::Result<bool> {
        if self.quick.is_quick {
            return Ok(false);
        }
        let Some(registry) = self.quick.registry.upgrade() else {
            return Ok(false);
        };
        let handle = registry.borrow().quick;
        let Some(handle) = handle else {
            return Ok(false);
        };
        if !handle.read_with(cx, |quick, cx| quick.owns(id, cx))? {
            return Ok(false);
        }
        let allow_idle = self.quick_can_accept();
        if allow_idle && !handle.read_with(cx, |quick, cx| quick.busy_id(id, cx))? {
            self.persist_checked()?;
        }
        let held = handle.update(cx, |quick, window, cx| {
            quick.claim(id, allow_idle, window, cx)
        })??;
        if held {
            registry.borrow_mut().requests.push_back(Request::Show);
        } else {
            self.library = Library::load(&self.store)?;
        }
        Ok(held)
    }
    pub(super) fn quick_settings(&self, cx: &Context<Self>) -> AnyElement {
        let Some(registry) = self.quick.registry.upgrade() else {
            return self.block(vec![
                self.label(self.t("settings.quick")),
                self.hint("Quick chat is not available on this display backend yet."),
            ]);
        };
        let registry = registry.borrow();
        let p = self.palette();
        let mut rows = vec![
            div()
                .flex()
                .items_center()
                .justify_between()
                .child(self.label(self.t("settings.quick")))
                .child(
                    div()
                        .id("quick-enabled")
                        .role(Role::Switch)
                        .focusable()
                        .tab_stop(true)
                        .flex()
                        .items_center()
                        .w(design(36.))
                        .h(design(22.))
                        .px(design(3.))
                        .rounded_full()
                        .cursor_pointer()
                        .bg(rgb(if registry.config.on {
                            p.accent
                        } else {
                            p.border
                        }))
                        .when(registry.config.on, |s| s.justify_end())
                        .child(div().size(design(16.)).rounded_full().bg(rgb(
                            if registry.config.on {
                                p.on_accent
                            } else {
                                p.muted
                            },
                        )))
                        .on_click(cx.listener(|this, _, window, cx| {
                            this.command(Command::Quick(QuickCommand::Enabled), window, cx)
                        })),
                )
                .into_any_element(),
            self.hint(self.t("settings.quick.hint")),
        ];
        if registry.config.on {
            let parts: Vec<String> = registry
                .config
                .shortcut
                .split('+')
                .map(|s| s.trim().to_owned())
                .filter(|s| !s.is_empty())
                .collect();
            rows.push(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .pt(design(6.))
                    .child(div().text_size(design(13.5)).child("Shortcut"))
                    .child(
                        div()
                            .id("quick-record")
                            .track_focus(&self.quick.record_focus)
                            .tab_stop(true)
                            .role(Role::TextInput)
                            .aria_label(self.t("settings.quick.keys"))
                            .flex()
                            .items_center()
                            .gap(design(5.))
                            .cursor_pointer()
                            .on_mouse_down(
                                MouseButton::Left,
                                cx.listener(|this, _, window, cx| this.quick_record(window, cx)),
                            )
                            .capture_key_down(cx.listener(
                                |this, event: &KeyDownEvent, window, cx| {
                                    if !this.quick.recording
                                        && matches!(event.keystroke.key.as_str(), "enter" | "space")
                                    {
                                        this.quick_record(window, cx);
                                        window.prevent_default();
                                        cx.stop_propagation();
                                    }
                                },
                            ))
                            .when(self.quick.recording, |s| {
                                s.child(
                                    div()
                                        .px(design(10.))
                                        .py(design(4.))
                                        .rounded(design(7.))
                                        .bg(rgb(p.raised))
                                        .border(design(1.))
                                        .border_color(rgb(p.accent))
                                        .text_size(design(12.5))
                                        .child(self.t("settings.quick.press")),
                                )
                            })
                            .when(!self.quick.recording, |s| {
                                s.children(parts.into_iter().map(|key| {
                                    div()
                                        .px(design(9.))
                                        .py(design(4.))
                                        .rounded(design(7.))
                                        .bg(rgb(p.raised))
                                        .border(design(1.))
                                        .border_color(rgb(p.border))
                                        .text_size(design(12.5))
                                        .font_weight(FontWeight::MEDIUM)
                                        .child(key)
                                }))
                            }),
                    )
                    .into_any_element(),
            );
        }
        if !registry.error.is_empty() {
            rows.push(self.hint(registry.error.clone()));
        }
        self.block(rows)
    }
    pub(super) fn quick_header(&self, cx: &Context<Self>) -> AnyElement {
        div()
            .h(design(40.))
            .flex()
            .items_center()
            .justify_between()
            .px(design(6.))
            .child(
                div()
                    .flex()
                    .child(self.button("quick-new", "+", Command::Quick(QuickCommand::Renew), cx))
                    .when(self.active.is_some(), |s| {
                        let p = self.palette();
                        s.child(
                            div()
                                .id("quick-delete")
                                .size(design(28.))
                                .rounded(design(8.))
                                .flex()
                                .items_center()
                                .justify_center()
                                .cursor_pointer()
                                .hover(|s| s.bg(rgb(p.raised)))
                                .on_click(cx.listener(|this, _, window, cx| {
                                    this.command(Command::Quick(QuickCommand::Delete), window, cx)
                                }))
                                .child(if self.quick.delete_armed.is_some() {
                                    div()
                                        .text_size(design(13.))
                                        .text_color(rgb(p.accent))
                                        .child("!")
                                        .into_any_element()
                                } else {
                                    svg()
                                        .path("trash.svg")
                                        .size(design(15.))
                                        .text_color(rgb(p.muted))
                                        .into_any_element()
                                }),
                        )
                    }),
            )
            .child(
                div()
                    .flex_1()
                    .h_full()
                    .flex()
                    .items_center()
                    .justify_center()
                    .child("Scoria")
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(|this, event: &MouseDownEvent, _, _| {
                            if let Some(registry) = this.quick.registry.upgrade() {
                                registry.borrow_mut().requests.push_back(Request::Geometry {
                                    resize: false,
                                    reset: event.click_count == 2,
                                    at: (
                                        f32::from(event.position.x).into(),
                                        f32::from(event.position.y).into(),
                                    ),
                                });
                            }
                        }),
                    ),
            )
            .child(
                div()
                    .flex()
                    .when(!self.busy, |s| {
                        let p = self.palette();
                        s.child(
                            div()
                                .id("quick-expand")
                                .role(Role::Button)
                                .size(design(28.))
                                .rounded(design(8.))
                                .flex()
                                .items_center()
                                .justify_center()
                                .cursor_pointer()
                                .hover(move |s| s.bg(rgb(p.raised)))
                                .child(
                                    svg()
                                        .path("arrow-up-right.svg")
                                        .size(design(13.))
                                        .text_color(rgb(p.muted)),
                                )
                                .on_click(cx.listener(|this, _, window, cx| {
                                    this.command(Command::Quick(QuickCommand::Expand), window, cx)
                                })),
                        )
                    })
                    .child(self.icon_button(
                        "quick-close",
                        "",
                        "settings-close.svg",
                        13.,
                        Command::Quick(QuickCommand::Hide),
                        cx,
                    )),
            )
            .into_any_element()
    }
}
