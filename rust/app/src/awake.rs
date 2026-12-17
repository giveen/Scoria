//! Routine-scoped native sleep inhibition. Configuration matches Electron's profile/awake.json.
use crate::store::Store;
use anyhow::{Context, Result};
use serde::{Deserialize, Serialize};
use std::{
    path::PathBuf,
    sync::{
        Mutex,
        atomic::{AtomicU64, Ordering},
    },
};

pub mod macos;
pub mod windows;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Config {
    pub on: bool,
    pub lid: bool,
}
impl Default for Config {
    fn default() -> Self {
        Self {
            on: true,
            lid: !cfg!(target_os = "macos"),
        }
    }
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct State {
    #[serde(flatten)]
    pub config: Config,
    pub held: bool,
    pub active: bool,
    pub platform: String,
    pub error: String,
}
impl Default for State {
    fn default() -> Self {
        Self {
            config: Config::default(),
            held: false,
            active: false,
            platform: match std::env::consts::OS {
                "macos" => "darwin",
                "windows" => "win32",
                name => name,
            }
            .into(),
            error: String::new(),
        }
    }
}
pub trait InhibitorLease: Send {
    fn alive(&self) -> Result<bool>;
}
pub trait InhibitorBackend: Send {
    fn acquire(&mut self, lid: bool) -> Result<Box<dyn InhibitorLease>>;
    fn select_lid(&mut self, _: bool) {}
    fn effective_lid(&self, requested: bool) -> bool {
        requested
    }
}
struct Driver {
    backend: Box<dyn InhibitorBackend>,
    lease: Option<Box<dyn InhibitorLease>>,
    lid: Option<bool>,
    broken: bool,
    error: String,
    selection: u64,
}
pub struct Awake {
    store: Store,
    driver: Mutex<Driver>,
    state: Mutex<State>,
    selection: AtomicU64,
}
impl Awake {
    pub fn new(profile: PathBuf) -> Result<Self> {
        #[cfg(target_os = "linux")]
        let backend = Box::new(linux::Logind::default());
        #[cfg(target_os = "windows")]
        let backend = Box::new(windows::Windows::new(profile.clone())?);
        #[cfg(target_os = "macos")]
        let backend = Box::new(macos::MacOS::new(profile.clone()));
        #[cfg(not(any(target_os = "linux", target_os = "windows", target_os = "macos")))]
        let backend = Box::new(Unsupported);
        Self::with_backend(Store::new(profile), backend)
    }
    pub fn with_backend(store: Store, backend: Box<dyn InhibitorBackend>) -> Result<Self> {
        let config = load(&store)?;
        Ok(Self {
            store,
            driver: Mutex::new(Driver {
                backend,
                lease: None,
                lid: None,
                broken: false,
                error: String::new(),
                selection: 0,
            }),
            state: Mutex::new(State {
                config,
                ..State::default()
            }),
            selection: AtomicU64::new(0),
        })
    }
    pub fn state(&self) -> Result<State> {
        Ok(self
            .state
            .lock()
            .map_err(|_| anyhow::anyhow!("Sleep inhibitor state unavailable"))?
            .clone())
    }
    pub fn set(&self, on: Option<bool>, lid: Option<bool>) -> Result<State> {
        let saved = self.store.update("awake", |previous| {
            let mut value = previous
                .filter(serde_json::Value::is_object)
                .unwrap_or_else(|| serde_json::json!(Config::default()));
            if let Some(on) = on {
                value["on"] = serde_json::json!(on);
            }
            if let Some(lid) = lid {
                value["lid"] = serde_json::json!(lid);
            }
            Ok(value)
        })?;
        let config = serde_json::from_value(saved)?;
        let mut state = self
            .state
            .lock()
            .map_err(|_| anyhow::anyhow!("Sleep inhibitor state unavailable"))?;
        if lid.is_some_and(|lid| lid != state.config.lid) {
            self.selection.fetch_add(1, Ordering::Release);
        }
        state.config = config;
        Ok(state.clone())
    }
    /// Run on the background executor: platform authorization can take time.
    pub fn reconcile(&self, held: bool) -> Result<State> {
        let config = load(&self.store)?;
        let selection = self.selection.load(Ordering::Acquire);
        let mut driver = self
            .driver
            .lock()
            .map_err(|_| anyhow::anyhow!("Sleep inhibitor unavailable"))?;
        if driver.lid != Some(config.lid) || driver.selection != selection {
            driver.lease = None;
            driver.backend.select_lid(config.lid);
            driver.broken = false;
            driver.error.clear();
            driver.lid = Some(config.lid);
            driver.selection = selection;
        }
        if !held {
            driver.broken = false;
            driver.error.clear();
        }
        let want = held && config.on;
        if !want {
            driver.lease = None;
        }
        if want && let Some(lease) = &driver.lease {
            match lease.alive() {
                Ok(true) => {}
                result => {
                    driver.error = match result {
                        Err(error) => error.to_string(),
                        _ => "The system released its sleep inhibitor.".into(),
                    };
                    driver.lease = None;
                    driver.broken = true;
                }
            }
        }
        if want && driver.lease.is_none() && !driver.broken {
            match driver.backend.acquire(config.lid) {
                Ok(lease) => {
                    driver.lease = Some(lease);
                    driver.error.clear();
                }
                Err(error) => {
                    driver.error = error.to_string();
                    driver.broken = true;
                }
            }
        }
        let mut latest = load(&self.store)?;
        if latest != config || self.selection.load(Ordering::Acquire) != selection {
            driver.lease = None;
        }
        latest.lid = driver.backend.effective_lid(latest.lid);
        let next = State {
            config: latest,
            held,
            active: driver.lease.is_some(),
            error: if want {
                driver.error.clone()
            } else {
                String::new()
            },
            ..State::default()
        };
        *self
            .state
            .lock()
            .map_err(|_| anyhow::anyhow!("Sleep inhibitor state unavailable"))? = next.clone();
        Ok(next)
    }
}
fn load(store: &Store) -> Result<Config> {
    store
        .read("awake")?
        .map(serde_json::from_value)
        .transpose()
        .context("Read sleep settings")
        .map(|config| config.unwrap_or_default())
}

#[cfg(not(any(target_os = "linux", target_os = "windows", target_os = "macos")))]
struct Unsupported;
#[cfg(not(any(target_os = "linux", target_os = "windows", target_os = "macos")))]
impl InhibitorBackend for Unsupported {
    fn acquire(&mut self, _: bool) -> Result<Box<dyn InhibitorLease>> {
        anyhow::bail!("Native sleep inhibition is not implemented on this platform yet")
    }
}

#[cfg(target_os = "linux")]
pub mod linux {
    use super::*;
    use std::{os::fd::AsFd, time::Duration};
    use zbus::{
        blocking::{Connection, Proxy, connection::Builder},
        zvariant::OwnedFd,
    };
    #[derive(Default)]
    pub struct Logind {
        connection: Option<Connection>,
    }
    impl Logind {
        pub fn with_connection(connection: Connection) -> Self {
            Self {
                connection: Some(connection),
            }
        }
    }
    struct Lease(OwnedFd);
    impl InhibitorLease for Lease {
        fn alive(&self) -> Result<bool> {
            use nix::poll::{PollFd, PollFlags, PollTimeout, poll};
            let mut fds = [PollFd::new(
                self.0.as_fd(),
                PollFlags::POLLERR | PollFlags::POLLHUP,
            )];
            poll(&mut fds, PollTimeout::ZERO)?;
            Ok(!fds[0]
                .revents()
                .unwrap_or(PollFlags::POLLERR)
                .intersects(PollFlags::POLLERR | PollFlags::POLLHUP | PollFlags::POLLNVAL))
        }
    }
    impl InhibitorBackend for Logind {
        fn acquire(&mut self, lid: bool) -> Result<Box<dyn InhibitorLease>> {
            let connection = match &self.connection {
                Some(connection) => connection.clone(),
                None => Builder::system()?
                    .method_timeout(Duration::from_secs(5))
                    .build()
                    .context("Connect to system sleep service")?,
            };
            let proxy = Proxy::new(
                &connection,
                "org.freedesktop.login1",
                "/org/freedesktop/login1",
                "org.freedesktop.login1.Manager",
            )?;
            let what = if lid {
                "sleep:idle:handle-lid-switch"
            } else {
                "sleep:idle"
            };
            let fd: OwnedFd = proxy
                .call("Inhibit", &(what, "Scoria", "Routines are on", "block"))
                .context("The system refused sleep inhibition")?;
            Ok(Box::new(Lease(fd)))
        }
    }
}
