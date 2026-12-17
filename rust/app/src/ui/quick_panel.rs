use super::*;
use scoria::quick_config::Config;
use std::{
    cell::RefCell,
    collections::VecDeque,
    rc::{Rc, Weak},
};

#[derive(Clone)]
pub enum QuickCommand {
    Show,
    Hide,
    Renew,
    Expand,
    Enabled,
    Shortcut,
    Settings(String),
}
pub(crate) enum Request {
    Show,
    Toggle,
    Hide,
    Renew,
    Expand,
    Settings(String),
    Enabled(bool),
    Shortcut(String),
}
#[derive(Default)]
pub(super) struct QuickUi {
    pub registry: Weak<RefCell<Desktop>>,
    pub is_quick: bool,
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
        });
        if let Some(registry) = registry.upgrade() {
            registry.borrow_mut().selected = Some(active.downgrade());
        }
        Self {
            active,
            retired: Vec::new(),
            registry,
            factory,
        }
    }
    fn blank(&self, window: &mut Window, cx: &mut Context<Self>) -> Entity<Scoria> {
        let pane = self.factory.entity(window, cx);
        pane.update(cx, |pane, _| {
            pane.quick.registry = self.registry.clone();
            pane.quick.is_quick = true;
        });
        pane
    }
    fn selected(&self) {
        if let Some(registry) = self.registry.upgrade() {
            registry.borrow_mut().selected = Some(self.active.downgrade());
        }
    }
    pub fn focus(&self, window: &mut Window, cx: &mut Context<Self>) {
        window.focus(&self.active.read(cx).composer.read(cx).focus_handle(cx), cx);
        window.refresh();
        window.activate_window();
    }
    pub fn renew(&mut self, window: &mut Window, cx: &mut Context<Self>) -> anyhow::Result<()> {
        self.active.update(cx, |pane, _| pane.persist_checked())?;
        let next = self.blank(window, cx);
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
        if self.active.read(cx).busy {
            return Ok(None);
        }
        let id = self.active.read(cx).active.clone();
        if id.is_some() {
            self.renew(window, cx)?;
        }
        Ok(id)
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
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div().size_full().child(self.active.clone())
    }
}

impl Scoria {
    fn peer_factory(&self) -> PeerFactory {
        let profile = self.profile.clone();
        let store = self.store.clone();
        let read_only = self.read_only;
        let providers = self.shared_providers.clone();
        let models = self.shared_models.clone();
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
        let mcp = self.mcp.clients.clone();
        let basalt = self.basalt.peer();
        PeerFactory(Rc::new(move |window, cx| {
            let mut pane = Self::new(profile.clone(), None, None, false, window, cx);
            pane.store = store.clone();
            pane.read_only |= read_only;
            pane.shared_providers = providers.clone();
            pane.shared_models = models.clone();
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
            pane.mcp.clients = mcp.clone();
            pane.basalt = basalt.peer();
            pane.sidebar = false;
            pane.is_pane = true;
            pane.parent = None;
            pane
        }))
    }
    pub(super) fn quick_command(&mut self, command: QuickCommand, cx: &mut Context<Self>) {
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
        let registry = self.quick.registry.upgrade()?;
        let registry = registry.borrow();
        let mut candidates: Vec<(AnyWindowHandle, Option<WeakEntity<Scoria>>)> =
            vec![(registry.main.into(), Some(registry.main_entity.clone()))];
        if let Some(quick) = registry.quick {
            candidates.push((quick.into(), registry.selected.clone()));
        }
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
        self.block(vec![
            self.label(self.t("settings.quick")),
            self.hint(self.t("settings.quick.hint")),
            self.button(
                "quick-enabled",
                if registry.config.on { "On" } else { "Off" },
                Command::Quick(QuickCommand::Enabled),
                cx,
            ),
            self.hint(format!(
                "Shortcut: {}{}",
                registry.config.shortcut,
                if registry.shortcut_failed {
                    " · unavailable"
                } else {
                    ""
                }
            )),
            self.field("quick-shortcut", 42.),
            self.button(
                "quick-shortcut-save",
                "Set shortcut",
                Command::Quick(QuickCommand::Shortcut),
                cx,
            ),
            self.button(
                "quick-open",
                "Open quick chat",
                Command::Quick(QuickCommand::Show),
                cx,
            ),
            self.hint(registry.error.clone()),
        ])
    }
    pub(super) fn quick_header(&self, cx: &Context<Self>) -> AnyElement {
        div()
            .h(px(40.))
            .flex()
            .items_center()
            .justify_between()
            .px(px(6.))
            .child(self.button("quick-new", "+", Command::Quick(QuickCommand::Renew), cx))
            .child(self.label("Scoria"))
            .child(
                div()
                    .flex()
                    .when(!self.busy, |s| {
                        s.child(self.button(
                            "quick-expand",
                            "↗",
                            Command::Quick(QuickCommand::Expand),
                            cx,
                        ))
                    })
                    .child(self.button("quick-close", "×", Command::Quick(QuickCommand::Hide), cx)),
            )
            .into_any_element()
    }
}
