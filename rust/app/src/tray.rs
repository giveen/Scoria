//! Native desktop tray protocol. A tray is usable only while a host is actually registered.
//! The application must keep its chat/routine owner alive while a window is hidden.
use serde::Serialize;
use std::sync::{Arc, Mutex, mpsc};

#[cfg(target_os = "linux")]
pub mod linux;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Labels {
    pub open: String,
    pub quick: String,
    pub quit: String,
}
impl Default for Labels {
    fn default() -> Self {
        Self {
            open: "Open Scoria".into(),
            quick: "Quick chat".into(),
            quit: "Quit Scoria".into(),
        }
    }
}
impl Labels {
    /// Electron's desktop/lang.js strings are separate from the renderer's dictionaries.
    pub fn for_locale(code: &str) -> Self {
        let (open, quick, quit) = match code {
            "it" => ("Apri Scoria", "Chat rapida", "Esci da Scoria"),
            "fr" => ("Ouvrir Scoria", "Chat rapide", "Quitter Scoria"),
            "pt" => ("Abrir Scoria", "Chat rápido", "Sair do Scoria"),
            "ru" => ("Открыть Scoria", "Быстрый чат", "Выйти из Scoria"),
            "uk" => ("Відкрити Scoria", "Швидкий чат", "Вийти з Scoria"),
            "zh" => ("打开 Scoria", "快速聊天", "退出 Scoria"),
            _ => return Self::default(),
        };
        Self {
            open: open.into(),
            quick: quick.into(),
            quit: quit.into(),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Event {
    OpenMain,
    OpenQuick,
    Quit,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize)]
pub struct State {
    pub registered: bool,
    pub host_available: bool,
    pub error: String,
}

pub(crate) struct Shared {
    #[cfg(target_os = "linux")]
    pub labels: Labels,
    #[cfg(target_os = "linux")]
    pub quick_available: bool,
    #[cfg(target_os = "linux")]
    pub revision: u32,
    pub state: State,
    #[cfg(target_os = "linux")]
    pub events: mpsc::Sender<Event>,
}
#[cfg(target_os = "linux")]
impl Shared {
    pub fn event(&self, id: i32) -> bool {
        let event = match id {
            1 => Event::OpenMain,
            2 if self.quick_available => Event::OpenQuick,
            4 => Event::Quit,
            _ => return false,
        };
        self.events.send(event).is_ok()
    }
}

/// Queues native activation requests for the GPUI foreground thread. No UI code runs on D-Bus.
pub struct Tray {
    pub(crate) shared: Arc<Mutex<Shared>>,
    events: Mutex<mpsc::Receiver<Event>>,
    #[cfg(target_os = "linux")]
    driver: linux::Driver,
}
impl Tray {
    #[cfg(target_os = "linux")]
    pub fn new(labels: Labels, quick_available: bool) -> anyhow::Result<Self> {
        Self::connect(None, labels, quick_available)
    }

    /// A private bus address is injectable without modifying the application's process environment.
    #[cfg(target_os = "linux")]
    pub fn with_address(
        address: &str,
        labels: Labels,
        quick_available: bool,
    ) -> anyhow::Result<Self> {
        Self::connect(Some(address), labels, quick_available)
    }

    #[cfg(target_os = "linux")]
    fn connect(
        address: Option<&str>,
        labels: Labels,
        quick_available: bool,
    ) -> anyhow::Result<Self> {
        let (send, receive) = mpsc::channel();
        let shared = Arc::new(Mutex::new(Shared {
            labels,
            quick_available,
            revision: 1,
            state: State::default(),
            events: send,
        }));
        let driver = linux::Driver::new(address, shared.clone())?;
        Ok(Self {
            shared,
            events: Mutex::new(receive),
            driver,
        })
    }

    pub fn state(&self) -> State {
        self.shared.lock().unwrap().state.clone()
    }

    pub fn next_event(&self) -> Option<Event> {
        self.events.lock().unwrap().try_recv().ok()
    }

    #[cfg(target_os = "linux")]
    pub fn update(&self, labels: Labels, quick_available: bool) -> anyhow::Result<()> {
        let revision = {
            let mut shared = self.shared.lock().unwrap();
            if shared.labels == labels && shared.quick_available == quick_available {
                return Ok(());
            }
            shared.labels = labels;
            shared.quick_available = quick_available;
            shared.revision = shared.revision.wrapping_add(1);
            shared.revision
        };
        #[cfg(target_os = "linux")]
        self.driver.menu_changed(revision)?;
        Ok(())
    }
    #[cfg(not(target_os = "linux"))]
    pub fn update(&self, _: Labels, _: bool) -> anyhow::Result<()> {
        anyhow::bail!("Native tray integration is not implemented on this platform yet")
    }

    /// Reconcile the watcher/host, including a restarted watcher. Call off the foreground thread.
    #[cfg(target_os = "linux")]
    pub fn reconcile(&self) -> State {
        self.driver.reconcile();
        self.state()
    }

    #[cfg(target_os = "linux")]
    pub fn service_name(&self) -> &str {
        self.driver.service_name()
    }
}
