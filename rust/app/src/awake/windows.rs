//! Windows' original power-plan watchdog, with a native Rust keeper instead of Electron/Node.
use super::{InhibitorBackend, InhibitorLease};
use anyhow::{Context, Result, bail};
use base64::{Engine, engine::general_purpose::STANDARD};
use std::{
    fs::{self, OpenOptions},
    io::Write,
    path::PathBuf,
    process::{Child, Command, Stdio},
    sync::{
        Arc, Mutex,
        atomic::{AtomicU64, Ordering},
    },
    time::{Duration, Instant},
};

static NEXT: AtomicU64 = AtomicU64::new(1);
const PAYLOAD: &str = "SCORIA_AWAKE_SCRIPT";

mod recovery;
pub use recovery::restoration_commands;

pub fn script(parent: u32, lid: bool, flag: &str, state: &str, dry: &str) -> String {
    let quote = |text: &str| format!("'{}'", text.replace('\'', "''"));
    // Interpolate only original template tokens; filenames containing tokens cannot alter later substitutions.
    let template = include_str!("windows.ps1").replace("\r\n", "\n");
    template
        .split("@@")
        .enumerate()
        .map(|(at, part)| {
            if at.is_multiple_of(2) {
                return part.to_owned();
            }
            match part {
                "PARENT" => parent.to_string(),
                "LID" => if lid { "$true" } else { "$false" }.into(),
                "FLAG" => quote(flag),
                "STATE" => quote(state),
                "DRY" => quote(dry),
                _ => part.to_owned(),
            }
        })
        .collect()
}

pub struct Windows {
    profile: PathBuf,
    keeper: PathBuf,
    pending: Option<Arc<Mutex<Child>>>,
    prepared: bool,
}
impl Windows {
    pub fn new(profile: PathBuf) -> Result<Self> {
        Ok(Self::with_keeper(profile, std::env::current_exe()?))
    }
    /// Injectable launcher for isolated lifecycle tests; the application uses its own executable.
    pub fn with_keeper(profile: PathBuf, keeper: PathBuf) -> Self {
        Self {
            profile,
            keeper,
            pending: None,
            prepared: false,
        }
    }
    fn prepare(&mut self) -> Result<()> {
        if self.prepared {
            return Ok(());
        }
        fs::create_dir_all(&self.profile)?;
        let flags = regex::Regex::new(r"^awake-[0-9]+-[0-9]+\.flag$")?;
        for entry in fs::read_dir(&self.profile)?.flatten() {
            if flags.is_match(&entry.file_name().to_string_lossy()) {
                let _ = fs::remove_file(entry.path());
            }
        }
        let state = self.profile.join("awake-restore.json");
        if state.exists() {
            std::thread::sleep(Duration::from_secs(8));
            if state.exists() {
                recovery::restore_left(&state)?;
            }
        }
        self.prepared = true;
        Ok(())
    }
    fn wait_previous(&mut self) -> Result<()> {
        let Some(process) = &self.pending else {
            return Ok(());
        };
        let until = Instant::now() + Duration::from_secs(12);
        loop {
            if process
                .lock()
                .map_err(|_| anyhow::anyhow!("Power helper unavailable"))?
                .try_wait()?
                .is_some()
            {
                self.pending = None;
                return Ok(());
            }
            if Instant::now() >= until {
                bail!(
                    "The previous power helper is still restoring settings; no new helper was started"
                );
            }
            std::thread::sleep(Duration::from_millis(50));
        }
    }
}
struct Flag(PathBuf);
impl Drop for Flag {
    fn drop(&mut self) {
        let _ = fs::remove_file(&self.0);
    }
}
struct Lease {
    process: Arc<Mutex<Child>>,
    _flag: Flag,
}
impl InhibitorLease for Lease {
    fn alive(&self) -> Result<bool> {
        Ok(self
            .process
            .lock()
            .map_err(|_| anyhow::anyhow!("Power helper unavailable"))?
            .try_wait()?
            .is_none())
    }
}
impl InhibitorBackend for Windows {
    fn acquire(&mut self, lid: bool) -> Result<Box<dyn InhibitorLease>> {
        self.prepare()?;
        self.wait_previous()?;
        fs::create_dir_all(&self.profile)?;
        let state = self.profile.join("awake-restore.json");
        if state.exists() {
            recovery::restore_left(&state)?;
        }
        let flag_path = self.profile.join(format!(
            "awake-{}-{}.flag",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        let mut file = OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&flag_path)?;
        let flag = Flag(flag_path);
        file.write_all(std::process::id().to_string().as_bytes())?;
        let payload = script(
            std::process::id(),
            lid,
            flag.0.to_str().context("Power flag path is not Unicode")?,
            state
                .to_str()
                .context("Power restore path is not Unicode")?,
            "",
        );
        let encoded = STANDARD.encode(
            payload
                .encode_utf16()
                .flat_map(u16::to_le_bytes)
                .collect::<Vec<_>>(),
        );
        let mut command = Command::new(&self.keeper);
        command
            .arg("--scoria-awake-helper")
            .env(PAYLOAD, encoded)
            .current_dir(&self.profile)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null());
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            command.creation_flags(0x00000008 | 0x00000200); // DETACHED_PROCESS | CREATE_NEW_PROCESS_GROUP
        }
        let process = Arc::new(Mutex::new(
            command.spawn().context("Start Windows power watchdog")?,
        ));
        self.pending = Some(process.clone());
        Ok(Box::new(Lease {
            process,
            _flag: flag,
        }))
    }
}

impl Drop for Windows {
    fn drop(&mut self) {
        if let Some(process) = self.pending.take() {
            // Never kill a watchdog that still has to restore the power plan.
            let _ = std::thread::Builder::new()
                .name("scoria-power-reaper".into())
                .spawn(move || {
                    if let Ok(mut process) = process.lock() {
                        let _ = process.wait();
                    }
                });
        }
    }
}

/// Handle the keeper mode before creating any GPUI windows. The detached keeper waits for PowerShell,
/// so the original flag/parent watcher can restore settings even after the main process crashes.
pub fn helper_entry() -> Result<bool> {
    if std::env::args_os().nth(1).as_deref() != Some(std::ffi::OsStr::new("--scoria-awake-helper"))
    {
        return Ok(false);
    }
    let payload = std::env::var(PAYLOAD).context("Missing Windows power watchdog payload")?;
    if payload.len() > 256 * 1024 {
        bail!("Power watchdog payload exceeds its limit");
    }
    STANDARD
        .decode(&payload)
        .context("Invalid Windows power watchdog payload")?;
    let mut command = Command::new("powershell.exe");
    command
        .args([
            "-NoProfile",
            "-NonInteractive",
            "-ExecutionPolicy",
            "Bypass",
            "-WindowStyle",
            "Hidden",
            "-EncodedCommand",
            &payload,
        ])
        .env_remove(PAYLOAD)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        command.creation_flags(0x08000000); // CREATE_NO_WINDOW
    }
    let status = command.status().context("Run Windows power watchdog")?;
    if !status.success() {
        bail!("Windows power watchdog ended with {status}");
    }
    Ok(true)
}
