//! macOS idle assertion and original administrator-authorized lid watchdog.
use super::{InhibitorBackend, InhibitorLease};
use anyhow::{Context, Result};
use std::{
    fs::{self, OpenOptions},
    io::{Read, Write},
    path::PathBuf,
    process::{Child, Command, Stdio},
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, AtomicU64, Ordering},
    },
    time::{Duration, Instant},
};

static NEXT: AtomicU64 = AtomicU64::new(1);

pub fn authorization_script(parent: u32, flag: &str) -> String {
    let quoted = format!("'{}'", flag.replace('\'', "'\\''"));
    let shell = format!(
        "pmset -a disablesleep 1; (while kill -0 {parent} 2>/dev/null && [ -e {quoted} ]; do sleep 5; done; pmset -a disablesleep 0) > /dev/null 2>&1 &"
    );
    format!(
        "do shell script \"{}\" with administrator privileges",
        shell.replace('\\', "\\\\").replace('"', "\\\"")
    )
}

pub struct MacOS {
    profile: PathBuf,
    caffeinate: PathBuf,
    ioreg: PathBuf,
    osascript: PathBuf,
    refused: Arc<AtomicBool>,
    prepared: bool,
}
impl MacOS {
    pub fn new(profile: PathBuf) -> Self {
        Self::with_programs(
            profile,
            "/usr/bin/caffeinate".into(),
            "/usr/sbin/ioreg".into(),
            "/usr/bin/osascript".into(),
        )
    }
    /// Injectable native programs let fixtures exercise lifetime/refusal without touching system power.
    pub fn with_programs(
        profile: PathBuf,
        caffeinate: PathBuf,
        ioreg: PathBuf,
        osascript: PathBuf,
    ) -> Self {
        Self {
            profile,
            caffeinate,
            ioreg,
            osascript,
            refused: Arc::new(AtomicBool::new(false)),
            prepared: false,
        }
    }
    fn has_lid(&self) -> bool {
        let Ok(mut child) = Command::new(&self.ioreg)
            .args(["-r", "-k", "AppleClamshellState", "-d", "1"])
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
        else {
            return false;
        };
        let Some(stdout) = child.stdout.take() else {
            let _ = child.kill();
            let _ = child.wait();
            return false;
        };
        let reader = std::thread::Builder::new()
            .name("scoria-lid-query".into())
            .spawn(move || {
                let mut bytes = Vec::new();
                stdout.take(65536).read_to_end(&mut bytes).map(|_| bytes)
            });
        let Ok(reader) = reader else {
            let _ = child.kill();
            let _ = child.wait();
            return false;
        };
        let deadline = Instant::now() + Duration::from_secs(3);
        let success = loop {
            match child.try_wait() {
                Ok(Some(status)) => break status.success(),
                Ok(None) if Instant::now() < deadline => {
                    std::thread::sleep(Duration::from_millis(20))
                }
                _ => {
                    let _ = child.kill();
                    let _ = child.wait();
                    break false;
                }
            }
        };
        success
            && reader
                .join()
                .ok()
                .and_then(Result::ok)
                .is_some_and(|bytes| {
                    String::from_utf8_lossy(&bytes).contains("AppleClamshellState")
                })
    }
}
struct Flag(PathBuf);
impl Drop for Flag {
    fn drop(&mut self) {
        let _ = fs::remove_file(&self.0);
    }
}
struct Idle(Child);
impl Drop for Idle {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}
struct Lease {
    idle: Mutex<Idle>,
    authorization: Mutex<Option<Child>>,
    flag: Mutex<Option<Flag>>,
    refused: Arc<AtomicBool>,
}
impl InhibitorLease for Lease {
    fn alive(&self) -> Result<bool> {
        let mut authorization = self
            .authorization
            .lock()
            .map_err(|_| anyhow::anyhow!("Lid authorization unavailable"))?;
        if let Some(process) = authorization.as_mut()
            && let Some(status) = process.try_wait()?
        {
            if !status.success() {
                // Source refusal leaves the idle assertion running, changes the in-memory lid choice,
                // and does not ask again until the user selects the lid switch or restarts the app.
                self.refused.store(true, Ordering::Release);
                self.flag
                    .lock()
                    .map_err(|_| anyhow::anyhow!("Lid watchdog unavailable"))?
                    .take();
            }
            authorization.take();
        }
        Ok(self
            .idle
            .lock()
            .map_err(|_| anyhow::anyhow!("Idle assertion unavailable"))?
            .0
            .try_wait()?
            .is_none())
    }
}
impl Drop for Lease {
    fn drop(&mut self) {
        if let Ok(flag) = self.flag.get_mut() {
            flag.take();
        }
        if let Ok(authorization) = self.authorization.get_mut()
            && let Some(mut child) = authorization.take()
        {
            // A prompt already in progress may finish later. Its privileged watcher sees the removed
            // flag/parent and restores pmset; killing it here could interrupt that restoration.
            let _ = std::thread::Builder::new()
                .name("scoria-lid-reaper".into())
                .spawn(move || {
                    let _ = child.wait();
                });
        }
    }
}
impl InhibitorBackend for MacOS {
    fn select_lid(&mut self, _: bool) {
        self.refused.store(false, Ordering::Release);
    }
    fn effective_lid(&self, requested: bool) -> bool {
        requested && !self.refused.load(Ordering::Acquire)
    }
    fn acquire(&mut self, lid: bool) -> Result<Box<dyn InhibitorLease>> {
        fs::create_dir_all(&self.profile)?;
        if !self.prepared {
            let flags = regex::Regex::new(r"^awake-[0-9]+-[0-9]+\.flag$")?;
            for entry in fs::read_dir(&self.profile)?.flatten() {
                if flags.is_match(&entry.file_name().to_string_lossy()) {
                    let _ = fs::remove_file(entry.path());
                }
            }
            self.prepared = true;
        }
        let idle = Idle(
            Command::new(&self.caffeinate)
                .args(["-i", "-w", &std::process::id().to_string()])
                .stdin(Stdio::null())
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .spawn()
                .context("Start macOS idle-sleep assertion")?,
        );
        let mut flag = None;
        let mut authorization = None;
        if lid && !self.refused.load(Ordering::Acquire) && self.has_lid() {
            let path = self.profile.join(format!(
                "awake-{}-{}.flag",
                std::process::id(),
                NEXT.fetch_add(1, Ordering::Relaxed)
            ));
            let mut file = OpenOptions::new()
                .write(true)
                .create_new(true)
                .open(&path)?;
            flag = Some(Flag(path));
            file.write_all(std::process::id().to_string().as_bytes())?;
            // The native platform, not Scoria, asks the user for administrator authorization.
            let script = authorization_script(
                std::process::id(),
                flag.as_ref()
                    .and_then(|f| f.0.to_str())
                    .context("Lid watchdog path is not Unicode")?,
            );
            authorization = Command::new(&self.osascript)
                .args(["-e", &script])
                .stdin(Stdio::null())
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .spawn()
                .ok();
        }
        Ok(Box::new(Lease {
            idle: Mutex::new(idle),
            authorization: Mutex::new(authorization),
            flag: Mutex::new(flag),
            refused: self.refused.clone(),
        }))
    }
}
