//! Only processes created by Browser::launch are enrolled here. Shutdown never scans the
//! system process list or acquires the DevTools mutex, so an in-flight print cannot block it.
use super::*;
use std::{
    process::{ChildStderr, ExitStatus},
    sync::{OnceLock, Weak},
};

#[derive(Default)]
struct Registry {
    quitting: bool,
    processes: Vec<Weak<OwnedProcess>>,
}
fn registry() -> &'static Mutex<Registry> {
    static REGISTRY: OnceLock<Mutex<Registry>> = OnceLock::new();
    REGISTRY.get_or_init(Mutex::default)
}

pub(super) struct OwnedProcess {
    child: Mutex<Option<Child>>,
}
impl OwnedProcess {
    pub(super) fn spawn(command: &mut Command) -> Result<Arc<Self>> {
        // The registry lock spans spawn and enrollment. Once prepare_shutdown returns,
        // no later launch can create an unregistered Chrome process.
        let mut registry = registry()
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if registry.quitting {
            bail!("The application is closing; no browser was started");
        }
        let child = command.spawn().context("Start isolated Chrome browser")?;
        let process = Arc::new(Self {
            child: Mutex::new(Some(child)),
        });
        registry
            .processes
            .retain(|process| process.strong_count() > 0);
        registry.processes.push(Arc::downgrade(&process));
        Ok(process)
    }
    pub(super) fn stderr(&self) -> Option<ChildStderr> {
        self.child
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .as_mut()
            .and_then(|child| child.stderr.take())
    }
    pub(super) fn id(&self) -> Option<u32> {
        self.child
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .as_ref()
            .map(Child::id)
    }
    pub(super) fn try_wait(&self) -> Result<Option<ExitStatus>> {
        self.child
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .as_mut()
            .context("Owned browser process has stopped")?
            .try_wait()
            .map_err(Into::into)
    }
    pub(super) fn wait_gracefully(&self) -> Result<()> {
        let deadline = Instant::now() + Duration::from_secs(3);
        loop {
            {
                let mut child = self
                    .child
                    .lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner);
                let Some(process) = child.as_mut() else {
                    return Ok(());
                };
                if process.try_wait()?.is_some() {
                    child.take();
                    return Ok(());
                }
            }
            if Instant::now() >= deadline {
                self.stop();
                return Ok(());
            }
            thread::sleep(Duration::from_millis(20));
        }
    }
    pub(super) fn stop(&self) {
        let child = self
            .child
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .take();
        if let Some(mut child) = child {
            stop_child(&mut child);
        }
    }
}
impl Drop for OwnedProcess {
    fn drop(&mut self) {
        if let Some(mut child) = self
            .child
            .get_mut()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .take()
        {
            stop_child(&mut child);
        }
    }
}

pub struct BrowserShutdown {
    processes: Vec<Arc<OwnedProcess>>,
}
/// Close enrollment synchronously in the app quit callback, then run finish on its
/// background executor. The handles are weak until this point and never retain idle browsers.
pub fn prepare_shutdown() -> BrowserShutdown {
    let mut registry = registry()
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    registry.quitting = true;
    BrowserShutdown {
        processes: std::mem::take(&mut registry.processes)
            .into_iter()
            .filter_map(|process| process.upgrade())
            .collect(),
    }
}
impl BrowserShutdown {
    pub fn finish(self) {
        // Signal/reap independent browser processes in parallel so a slow platform kill
        // cannot delay cancellation of every other export/browser during the quit budget.
        thread::scope(|scope| {
            for process in self.processes {
                scope.spawn(move || process.stop());
            }
        });
    }
}
