//! Approved, non-interactive shell/Git execution. A cwd check is not an OS sandbox.
pub mod servers;
use anyhow::{Context, Result, bail, ensure};
use serde_json::{Value, json};
use std::{
    collections::{BTreeMap, VecDeque},
    ffi::OsString,
    fs,
    path::{Path, PathBuf},
    process::Stdio,
    sync::{
        Arc, LazyLock, Mutex,
        atomic::{AtomicBool, Ordering},
    },
    time::{Duration, Instant},
};
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    process::{Child, Command},
};

#[cfg(windows)]
mod windows;
const HEAD: usize = 12_000;
const TAIL: usize = 18_000;
const GRACE: Duration = Duration::from_millis(800);
const PRIVATE: &str = "Application data is private and cannot be opened from a folder.";

/// Source output limits count UTF-16 code units, including omitted characters.
#[derive(Default)]
pub struct Output {
    head: Vec<u16>,
    tail: VecDeque<u16>,
    total: u64,
    ansi: Ansi,
}
impl Output {
    pub fn add(&mut self, text: &str) {
        let clean = self.ansi.clean(text);
        self.add_clean(&clean);
    }
    fn add_clean(&mut self, text: &str) {
        for unit in text.encode_utf16() {
            self.total += 1;
            if self.head.len() < HEAD {
                self.head.push(unit)
            } else {
                if self.tail.len() == TAIL {
                    self.tail.pop_front();
                }
                self.tail.push_back(unit);
            }
        }
    }
    pub fn text(&self) -> String {
        let tail: Vec<_> = self.tail.iter().copied().collect();
        let omitted = self.total - self.head.len() as u64 - tail.len() as u64;
        let mut raw = String::from_utf16_lossy(&self.head);
        if omitted > 0 {
            raw.push_str(&format!("\n\n[… {omitted} characters omitted …]\n\n"));
        }
        raw.push_str(&String::from_utf16_lossy(&tail));
        raw.replace("\r\n", "\n")
            .split('\n')
            .map(|line| {
                line.split('\r')
                    .rev()
                    .find(|part| !part.is_empty())
                    .unwrap_or("")
            })
            .collect::<Vec<_>>()
            .join("\n")
            .trim_end_matches(js_space)
            .to_owned()
    }
}
fn js_space(c: char) -> bool {
    matches!(c,'\u{9}'..='\u{d}'|' '|'\u{a0}'|'\u{1680}'|'\u{2000}'..='\u{200a}'|'\u{2028}'|'\u{2029}'|'\u{202f}'|'\u{205f}'|'\u{3000}'|'\u{feff}')
}
#[derive(Default)]
enum Ansi {
    #[default]
    Text,
    Escape,
    Csi,
    Osc,
    OscEscape,
}
impl Ansi {
    fn clean(&mut self, text: &str) -> String {
        let mut clean = String::with_capacity(text.len());
        for c in text.chars() {
            match self {
                Self::Text => {
                    if c == '\u{1b}' {
                        *self = Self::Escape;
                    } else {
                        clean.push(c)
                    }
                }
                Self::Escape => {
                    *self = match c {
                        '[' => Self::Csi,
                        ']' => Self::Osc,
                        _ => {
                            clean.push('\u{1b}');
                            clean.push(c);
                            Self::Text
                        }
                    }
                }
                Self::Csi => {
                    if ('@'..='~').contains(&c) {
                        *self = Self::Text;
                    }
                }
                Self::Osc => {
                    if c == '\u{7}' {
                        *self = Self::Text;
                    } else if c == '\u{1b}' {
                        *self = Self::OscEscape;
                    }
                }
                Self::OscEscape => {
                    *self = if c == '\\' || c == '\u{7}' {
                        Self::Text
                    } else {
                        Self::Osc
                    }
                }
            }
        }
        clean
    }
}
#[derive(Default)]
struct Decoder {
    pending: Vec<u8>,
    ansi: Ansi,
}
impl Decoder {
    fn add(&mut self, bytes: &[u8], eof: bool, output: &mut Output) {
        let text = self.text(bytes, eof);
        output.add_clean(&self.ansi.clean(&text));
    }
    fn text(&mut self, bytes: &[u8], eof: bool) -> String {
        self.pending.extend_from_slice(bytes);
        let mut output = String::new();
        let mut at = 0;
        while at < self.pending.len() {
            match std::str::from_utf8(&self.pending[at..]) {
                Ok(text) => {
                    output.push_str(text);
                    at = self.pending.len();
                }
                Err(error) => {
                    let end = at + error.valid_up_to();
                    output.push_str(
                        std::str::from_utf8(&self.pending[at..end]).expect("valid UTF-8 prefix"),
                    );
                    at = end;
                    if let Some(len) = error.error_len() {
                        output.push('\u{fffd}');
                        at += len;
                    } else if eof {
                        output.push('\u{fffd}');
                        at = self.pending.len();
                    } else {
                        break;
                    }
                }
            }
        }
        self.pending.drain(..at);
        output
    }
}
pub(crate) const FIRST_KEEP: usize = 64 * 1024;
#[derive(Default)]
pub(crate) struct FirstCapture {
    decoder: Decoder,
    text: String,
    units: usize,
    strip_bom: bool,
    started: bool,
}
impl FirstCapture {
    pub(crate) fn without_bom() -> Self {
        Self {
            strip_bom: true,
            ..Self::default()
        }
    }
    pub(crate) fn add(&mut self, bytes: &[u8], eof: bool) {
        if self.full() {
            return;
        }
        // No UTF-8 character needs more than three bytes per UTF-16 unit.
        // A transport chunk may be much larger than the retained prefix.
        let most = (FIRST_KEEP - self.units) * 3 + 7;
        let bytes = &bytes[..bytes.len().min(most)];
        let text = self.decoder.text(bytes, eof);
        for ch in text.chars() {
            if !self.started {
                self.started = true;
                if self.strip_bom && ch == '\u{feff}' {
                    continue;
                }
            }
            let units = ch.len_utf16();
            if self.units + units > FIRST_KEEP {
                self.units = FIRST_KEEP;
                break;
            }
            self.units += units;
            self.text.push(ch);
        }
    }
    pub(crate) fn full(&self) -> bool {
        self.units >= FIRST_KEEP
    }
    pub(crate) fn text(&self) -> &str {
        &self.text
    }
}
/// A trusted native handler request; JSON handler arguments cannot approve execution.
pub struct RawProcess {
    pub executable: OsString,
    pub args: Vec<OsString>,
    pub cwd: PathBuf,
    pub environment: BTreeMap<OsString, OsString>,
    pub input: Vec<u8>,
    pub seconds: f64,
}
struct RawConfig {
    environment: BTreeMap<OsString, OsString>,
    input: Vec<u8>,
}
pub fn timeout_seconds(value: &Value) -> f64 {
    fn number(value: &Value) -> Option<f64> {
        match value {
            Value::Null => Some(0.),
            Value::Bool(b) => Some(u8::from(*b).into()),
            Value::Number(n) => n.as_f64(),
            Value::String(s) => {
                let s = s.trim_matches(js_space);
                if s.is_empty() {
                    Some(0.)
                } else if let Some((radix, digits)) = [
                    ("0x", 16),
                    ("0X", 16),
                    ("0o", 8),
                    ("0O", 8),
                    ("0b", 2),
                    ("0B", 2),
                ]
                .into_iter()
                .find_map(|(prefix, radix)| s.strip_prefix(prefix).map(|digits| (radix, digits)))
                {
                    if digits.is_empty() {
                        None
                    } else {
                        digits.chars().try_fold(0., |total, c| {
                            c.to_digit(radix)
                                .map(|digit| total * f64::from(radix) + f64::from(digit))
                        })
                    }
                } else if s.to_ascii_lowercase().contains("inf")
                    && !matches!(s, "Infinity" | "+Infinity" | "-Infinity")
                {
                    None
                } else {
                    s.parse().ok()
                }
            }
            Value::Array(items) if items.is_empty() => Some(0.),
            Value::Array(items) if items.len() == 1 => match &items[0] {
                Value::Bool(_) | Value::Object(_) => None,
                value => number(value),
            },
            _ => None,
        }
    }
    let seconds = number(value)
        .filter(|n| !n.is_nan() && *n != 0.)
        .unwrap_or(120.);
    seconds.clamp(1., 900.)
}
pub fn git_args(value: &Value) -> Result<Vec<String>> {
    let mut args = if let Some(text) = value.as_str() {
        static PARTS: LazyLock<regex::Regex> = LazyLock::new(|| {
            regex::Regex::new(r#""[^"]*"|'[^']*'|\S+"#)
                .expect("constant source Git argument splitter")
        });
        PARTS
            .find_iter(text)
            .map(|part| {
                let part = part.as_str();
                if part.len() >= 2
                    && ((part.starts_with('"') && part.ends_with('"'))
                        || (part.starts_with('\'') && part.ends_with('\'')))
                {
                    part[1..part.len() - 1].to_owned()
                } else {
                    part.to_owned()
                }
            })
            .collect()
    } else if let Some(items) = value.as_array() {
        items
            .iter()
            .map(|v| {
                v.as_str()
                    .map(str::to_owned)
                    .context("args must be a list of strings, for example [\"status\"]")
            })
            .collect::<Result<Vec<_>>>()?
    } else {
        bail!("args must be a list of strings, for example [\"status\"]")
    };
    ensure!(
        !args.is_empty(),
        "args must be a list of strings, for example [\"status\"]"
    );
    if args[0] == "git" {
        args.remove(0);
    }
    ensure!(!args.is_empty(), "A Git command is required");
    Ok(args)
}
fn git_flags(identity: bool) -> Vec<String> {
    let mut flags = vec![
        "-c",
        "core.quotepath=off",
        "-c",
        "color.ui=never",
        "-c",
        "core.pager=cat",
    ]
    .into_iter()
    .map(str::to_owned)
    .collect::<Vec<_>>();
    if identity {
        flags.extend(
            [
                "-c",
                "user.name=Scoria",
                "-c",
                "user.email=scoria@localhost",
            ]
            .into_iter()
            .map(str::to_owned),
        );
    }
    flags
}
fn git_private_guard(args: &[String], cwd: &Path, private: &Path) -> Result<()> {
    let literal = |s: &str| s.replace('/', "\\").to_lowercase();
    let canonical = crate::tools::physical(private)?;
    let within = |path: &Path| {
        if cfg!(any(windows, target_os = "macos")) {
            let key = |path: &Path| path.to_string_lossy().replace('\\', "/").to_lowercase();
            let path = key(path);
            let root = key(&canonical);
            path == root || path.starts_with(&format!("{root}/"))
        } else {
            path.starts_with(&canonical)
        }
    };
    for arg in args {
        ensure!(
            !literal(arg).contains(&literal(&private.to_string_lossy())),
            "{PRIVATE}"
        );
        for candidate in
            std::iter::once(arg.as_str()).chain(arg.split_once('=').map(|(_, path)| path))
        {
            let path = Path::new(candidate);
            let joined = if path.is_absolute() {
                path.to_path_buf()
            } else {
                cwd.join(path)
            };
            if let Ok(path) = crate::tools::physical(&crate::tools::lexical(&joined)) {
                ensure!(!within(&path), "{PRIVATE}");
            }
        }
    }
    Ok(())
}
pub fn shell_name() -> &'static str {
    if cfg!(windows) {
        "run_powershell"
    } else if cfg!(target_os = "macos") {
        "run_zsh"
    } else {
        "run_bash"
    }
}
pub fn schemas_for(platform: &str) -> Vec<Value> {
    static SCHEMAS: LazyLock<Value> = LazyLock::new(|| {
        serde_json::from_str(include_str!("commands/schemas.json"))
            .expect("recorded source command schemas")
    });
    SCHEMAS
        .get(platform)
        .unwrap_or(&SCHEMAS["win32"])
        .as_array()
        .expect("recorded schema list")
        .clone()
}
pub fn schemas() -> Vec<Value> {
    schemas_for(if cfg!(windows) {
        "win32"
    } else if cfg!(target_os = "macos") {
        "darwin"
    } else {
        "linux"
    })
}
fn executable() -> PathBuf {
    #[cfg(windows)]
    {
        let candidate = std::env::var_os("ProgramFiles")
            .map(PathBuf::from)
            .unwrap_or_else(|| PathBuf::from(r"C:\Program Files"))
            .join(r"PowerShell\7\pwsh.exe");
        if candidate.is_file() {
            candidate
        } else {
            PathBuf::from("powershell.exe")
        }
    }
    #[cfg(not(windows))]
    {
        PathBuf::from(if cfg!(target_os = "macos") {
            "/bin/zsh"
        } else {
            "/bin/bash"
        })
    }
}

struct Scripts {
    dir: PathBuf,
}
impl Scripts {
    fn new() -> Result<Self> {
        let dir = std::env::temp_dir().join(format!("scoria-command-{}", uuid::Uuid::new_v4()));
        let builder = fs::DirBuilder::new();
        #[cfg(unix)]
        let builder = {
            use std::os::unix::fs::DirBuilderExt;
            let mut builder = builder;
            builder.mode(0o700);
            builder
        };
        builder
            .create(&dir)
            .context("Create private command directory")?;
        Ok(Self { dir })
    }
    fn write(&self, text: &str) -> Result<PathBuf> {
        use std::io::Write;
        let path = self.dir.join(if cfg!(windows) {
            "command.ps1"
        } else {
            "command.sh"
        });
        let mut options = fs::OpenOptions::new();
        options.write(true).create_new(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            options.mode(0o700);
        }
        options.open(&path)?.write_all(text.as_bytes())?;
        Ok(path)
    }
}
impl Drop for Scripts {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.dir);
    }
}

#[derive(Default)]
struct State {
    jobs: Mutex<BTreeMap<uuid::Uuid, Arc<Group>>>,
    stopping: AtomicBool,
    environment: Option<BTreeMap<OsString, OsString>>,
    servers: servers::Registry,
    #[cfg(windows)]
    shell: std::sync::OnceLock<PathBuf>,
}
#[derive(Clone, Default)]
pub struct Commands {
    state: Arc<State>,
}
struct Lease {
    id: uuid::Uuid,
    group: Arc<Group>,
    state: Arc<State>,
}
impl Drop for Lease {
    fn drop(&mut self) {
        let _ = self.group.kill();
        self.state
            .jobs
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .remove(&self.id);
    }
}
#[cfg(unix)]
struct Group {
    pid: u32,
    active: Mutex<bool>,
    contained: bool,
    anchored: bool,
}
#[cfg(unix)]
impl Group {
    fn new(child: &Child, contained: bool, anchored: bool) -> Result<Self> {
        Ok(Self {
            pid: child.id().context("Command has no process id")?,
            active: Mutex::new(true),
            contained,
            anchored,
        })
    }
    fn kill(&self) -> std::io::Result<()> {
        if *self
            .active
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
        {
            match nix::sys::signal::killpg(
                nix::unistd::Pid::from_raw(self.pid as i32),
                nix::sys::signal::Signal::SIGKILL,
            ) {
                Ok(()) | Err(nix::errno::Errno::ESRCH) => {}
                Err(error) => return Err(std::io::Error::from_raw_os_error(error as i32)),
            }
        }
        Ok(())
    }
    fn poll(&self, child: &mut Child) -> std::io::Result<Option<std::process::ExitStatus>> {
        if self.contained || self.anchored {
            let mut active = self
                .active
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            let status = {
                #[cfg(not(target_vendor = "apple"))]
                {
                    use nix::sys::wait::{Id, WaitPidFlag, WaitStatus, waitid};
                    use std::os::unix::process::ExitStatusExt;
                    match waitid(
                        Id::Pid(nix::unistd::Pid::from_raw(self.pid as i32)),
                        WaitPidFlag::WEXITED | WaitPidFlag::WNOHANG | WaitPidFlag::WNOWAIT,
                    )
                    .map_err(std::io::Error::from)
                    {
                        Ok(WaitStatus::Exited(_, code)) => {
                            Ok(Some(std::process::ExitStatus::from_raw(code << 8)))
                        }
                        Ok(WaitStatus::Signaled(_, signal, core)) => {
                            Ok(Some(std::process::ExitStatus::from_raw(
                                signal as i32 | if core { 0x80 } else { 0 },
                            )))
                        }
                        Ok(_) => Ok(None),
                        Err(error) => Err(error),
                    }
                }
                #[cfg(target_vendor = "apple")]
                {
                    use std::os::unix::process::ExitStatusExt;
                    let mut info: nix::libc::siginfo_t = unsafe { std::mem::zeroed() };
                    // Darwin exposes POSIX waitid, but nix does not wrap it on Apple targets.
                    if unsafe {
                        nix::libc::waitid(
                            nix::libc::P_PID,
                            self.pid,
                            &mut info,
                            nix::libc::WEXITED | nix::libc::WNOHANG | nix::libc::WNOWAIT,
                        )
                    } != 0
                    {
                        return Err(std::io::Error::last_os_error());
                    }
                    Ok(if info.si_pid == 0 {
                        None
                    } else {
                        match info.si_code {
                            nix::libc::CLD_EXITED => {
                                Some(std::process::ExitStatus::from_raw(info.si_status << 8))
                            }
                            nix::libc::CLD_KILLED | nix::libc::CLD_DUMPED => {
                                Some(std::process::ExitStatus::from_raw(
                                    info.si_status
                                        | if info.si_code == nix::libc::CLD_DUMPED {
                                            0x80
                                        } else {
                                            0
                                        },
                                ))
                            }
                            _ => None,
                        }
                    })
                }
            };
            if !self.contained && status.as_ref().is_ok_and(|status| status.is_some()) {
                *active = false;
            }
            return status;
        }
        let mut active = self
            .active
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let status = child.try_wait()?;
        if status.is_some() {
            *active = false;
        }
        Ok(status)
    }
    fn reap(&self, child: &mut Child) -> std::io::Result<std::process::ExitStatus> {
        // WNOWAIT keeps this owned PID reserved until descendants have been stopped.
        // Reap and revoke kill authority together so shutdown cannot target a reused PID.
        let mut active = self
            .active
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let status = child
            .try_wait()?
            .ok_or_else(|| std::io::Error::other("Contained command has not exited"))?;
        *active = false;
        Ok(status)
    }
}
#[cfg(windows)]
type Group = windows::Group;

impl Commands {
    pub fn server_owner(&self, chat: impl Into<String>) -> Result<servers::Owner> {
        self.state.servers.owner(chat)
    }
    pub fn server_owner_with_pin(
        &self,
        chat: impl Into<String>,
        pin: std::sync::Weak<dyn servers::KeepAlive>,
    ) -> Result<servers::Owner> {
        self.state.servers.owner_with_pin(chat, Some(pin))
    }
    pub async fn capture(
        &self,
        request: RawProcess,
        approved: bool,
        cancel: &AtomicBool,
    ) -> Result<Value> {
        ensure!(
            approved,
            "Handler execution requires an approved rules scope"
        );
        let RawProcess {
            executable,
            args,
            cwd,
            environment,
            input,
            seconds,
        } = request;
        ensure!(
            seconds.is_finite() && (1. ..=3600.).contains(&seconds),
            "Handler timeout is invalid"
        );
        self.process_mode(
            &executable,
            &args,
            &cwd,
            seconds,
            cancel,
            None,
            Some(RawConfig { environment, input }),
            None,
        )
        .await
    }
    async fn shell_executable(&self, _cwd: &Path, _cancel: &AtomicBool) -> Result<PathBuf> {
        #[cfg(windows)]
        {
            if let Some(shell) = self.state.shell.get() {
                return Ok(shell.clone());
            }
            let candidate = executable();
            let chosen = if candidate == Path::new("powershell.exe") {
                candidate
            } else {
                let args = [
                    "-NoLogo",
                    "-NoProfile",
                    "-NonInteractive",
                    "-Command",
                    "$PSVersionTable.PSVersion.ToString()",
                ]
                .into_iter()
                .map(OsString::from)
                .collect::<Vec<_>>();
                let result = self
                    .process(candidate.as_os_str(), &args, _cwd, 10., _cancel, None)
                    .await?;
                ensure!(result["cancelled"] != true, "Request cancelled");
                if result["code"] == 0
                    && result["output"]
                        .as_str()
                        .and_then(|s| s.as_bytes().first())
                        .is_some_and(u8::is_ascii_digit)
                {
                    candidate
                } else {
                    PathBuf::from("powershell.exe")
                }
            };
            let _ = self.state.shell.set(chosen.clone());
            Ok(chosen)
        }
        #[cfg(not(windows))]
        {
            Ok(executable())
        }
    }
    /// An app-owned complete environment snapshot, never read from tool arguments.
    pub fn with_environment(environment: impl IntoIterator<Item = (OsString, OsString)>) -> Self {
        Self {
            state: Arc::new(State {
                environment: Some(environment.into_iter().collect()),
                ..State::default()
            }),
        }
    }
    /// Approval must come from the agent's permission path, never model arguments.
    pub async fn execute(
        &self,
        name: &str,
        args: &Value,
        cwd: &Path,
        private: &Path,
        approved: bool,
        cancel: &AtomicBool,
    ) -> Result<Value> {
        self.execute_inner(name, args, cwd, private, approved, cancel, None)
            .await
    }
    #[allow(clippy::too_many_arguments)]
    pub async fn execute_owned(
        &self,
        owner: &servers::Owner,
        name: &str,
        args: &Value,
        cwd: &Path,
        private: &Path,
        approved: bool,
        cancel: &AtomicBool,
    ) -> Result<Value> {
        ensure!(
            self.state.servers.owns(owner) && owner.active(),
            "Command listener owner is stale or belongs to another manager"
        );
        self.execute_inner(name, args, cwd, private, approved, cancel, Some(owner))
            .await
    }
    #[allow(clippy::too_many_arguments)]
    async fn execute_inner(
        &self,
        name: &str,
        args: &Value,
        cwd: &Path,
        private: &Path,
        approved: bool,
        cancel: &AtomicBool,
        owner: Option<&servers::Owner>,
    ) -> Result<Value> {
        ensure!(approved, "This command requires explicit approval");
        ensure!(
            !self.state.stopping.load(Ordering::Acquire),
            "Application is shutting down"
        );
        ensure!(!cancel.load(Ordering::Acquire), "Request cancelled");
        ensure!(cwd.is_absolute(), "This chat has no project folder");
        let cwd = crate::tools::resolve(cwd, private, ".")?;
        match name {
            name if name == shell_name() => {
                let command = args["command"]
                    .as_str()
                    .filter(|s| !s.trim().is_empty())
                    .context("command is empty")?;
                let key = |s: &str| s.replace('/', "\\").to_lowercase();
                ensure!(
                    !key(command).contains(&key(&private.to_string_lossy())),
                    "{PRIVATE}"
                );
                let seconds = timeout_seconds(&args["timeout"]);
                let exe = self.shell_executable(&cwd, cancel).await?;
                let scripts = Scripts::new()?;
                #[cfg(windows)]
                let body = windows::shell_script(command, &scripts.dir);
                #[cfg(not(windows))]
                let body = format!(
                    "#!{}\nexport LANG={}\n{command}\n",
                    executable().display(),
                    if cfg!(target_os = "macos") {
                        "en_US.UTF-8"
                    } else {
                        "C.UTF-8"
                    }
                );
                let observes_server = owner.is_some()
                    && servers::server_command(
                        name,
                        args,
                        cancel,
                        Instant::now() + Duration::from_secs(1),
                    )?;
                #[cfg(target_os = "linux")]
                let capture = if observes_server {
                    Some(servers::Capture::new(
                        owner.expect("validated command owner").clone(),
                        cancel,
                        Instant::now() + Duration::from_secs(1),
                    )?)
                } else {
                    None
                };
                #[cfg(target_os = "linux")]
                let body = if let Some(capture) = &capture {
                    capture.script(&body)
                } else {
                    body
                };
                let file = scripts.write(&body)?;
                #[cfg(windows)]
                let argv = vec![
                    "-NoLogo".into(),
                    "-NoProfile".into(),
                    "-NonInteractive".into(),
                    "-ExecutionPolicy".into(),
                    "Bypass".into(),
                    "-File".into(),
                    file.into_os_string(),
                ];
                #[cfg(not(windows))]
                let argv = vec![file.into_os_string()];
                #[cfg(target_os = "linux")]
                let mut result = self
                    .process_mode(
                        exe.as_os_str(),
                        &argv,
                        &cwd,
                        seconds,
                        cancel,
                        Some(&scripts),
                        None,
                        capture,
                    )
                    .await?;
                #[cfg(not(target_os = "linux"))]
                let mut result = self
                    .process(
                        exe.as_os_str(),
                        &argv,
                        &cwd,
                        seconds,
                        cancel,
                        Some(&scripts),
                    )
                    .await?;
                #[cfg(not(target_os = "linux"))]
                if observes_server {
                    result["nativeServerObservationError"] =
                        json!("Owned listener observation is not implemented on this platform");
                }
                if result["error"].is_string() && result["code"].is_null() {
                    return Ok(json!({"error":result["error"]}));
                }
                result["timeout"] = json!(seconds);
                Ok(result)
            }
            "git" => {
                let args = git_args(&args["args"])?;
                git_private_guard(&args, &cwd, private)?;
                let probe = self
                    .git_process(&["--version".into()], &cwd, 10., cancel)
                    .await?;
                if probe["cancelled"] == true || probe["timedOut"] == true {
                    return Ok(probe);
                }
                if probe["code"] != 0 {
                    return Ok(json!({"missing":true}));
                }
                let identity = if [
                    "commit",
                    "merge",
                    "rebase",
                    "cherry-pick",
                    "revert",
                    "tag",
                    "stash",
                    "am",
                    "pull",
                ]
                .contains(&args[0].as_str())
                {
                    let found = self
                        .git_process(&["config".into(), "user.email".into()], &cwd, 10., cancel)
                        .await?;
                    found["code"] != 0
                        || found["output"].as_str().is_none_or(|s| s.trim().is_empty())
                } else {
                    false
                };
                let mut flags = git_flags(identity);
                flags.extend(args);
                let mut result = self.git_process(&flags, &cwd, 120., cancel).await?;
                if result["missing"] == true {
                    return Ok(json!({"missing":true}));
                }
                if result["error"].is_string() && result["code"].is_null() {
                    return Ok(json!({"error":result["error"]}));
                }
                result
                    .as_object_mut()
                    .expect("command result")
                    .remove("seconds");
                Ok(result)
            }
            _ => bail!("Unknown command tool {name}"),
        }
    }
    async fn git_process(
        &self,
        args: &[String],
        cwd: &Path,
        seconds: f64,
        cancel: &AtomicBool,
    ) -> Result<Value> {
        #[cfg(windows)]
        {
            let exe = self.shell_executable(cwd, cancel).await?;
            let scripts = Scripts::new()?;
            let file = scripts.write(&windows::git_script(args, &scripts.dir))?;
            let argv = vec![
                "-NoLogo".into(),
                "-NoProfile".into(),
                "-NonInteractive".into(),
                "-ExecutionPolicy".into(),
                "Bypass".into(),
                "-File".into(),
                file.into_os_string(),
            ];
            self.process(exe.as_os_str(), &argv, cwd, seconds, cancel, Some(&scripts))
                .await
        }
        #[cfg(not(windows))]
        {
            self.process(
                std::ffi::OsStr::new("git"),
                &args.iter().map(OsString::from).collect::<Vec<_>>(),
                cwd,
                seconds,
                cancel,
                None,
            )
            .await
        }
    }
    async fn process(
        &self,
        exe: &std::ffi::OsStr,
        args: &[OsString],
        cwd: &Path,
        seconds: f64,
        cancel: &AtomicBool,
        _scripts: Option<&Scripts>,
    ) -> Result<Value> {
        self.process_mode(exe, args, cwd, seconds, cancel, _scripts, None, None)
            .await
    }
    #[allow(clippy::too_many_arguments)]
    async fn process_mode(
        &self,
        exe: &std::ffi::OsStr,
        args: &[OsString],
        cwd: &Path,
        seconds: f64,
        cancel: &AtomicBool,
        _scripts: Option<&Scripts>,
        mut raw: Option<RawConfig>,
        mut observation: Option<servers::Capture>,
    ) -> Result<Value> {
        let contained = raw.is_some();
        let anchored = observation.is_some();
        let _ = &mut observation;
        ensure!(
            !cancel.load(Ordering::Acquire) && !self.state.stopping.load(Ordering::Acquire),
            "Request cancelled"
        );
        let mut command = Command::new(exe);
        command
            .args(args)
            .current_dir(cwd)
            .stdin(if contained {
                Stdio::piped()
            } else {
                Stdio::null()
            })
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .kill_on_drop(true);
        command.env_clear();
        if let Some(config) = &raw {
            command.envs(&config.environment);
        } else if let Some(environment) = &self.state.environment {
            command.envs(environment);
        } else {
            command.envs(std::env::vars_os().filter(|(key, _)| {
                let key = key.to_string_lossy().to_lowercase();
                !key.starts_with("electron_") && !key.starts_with("npm_")
            }));
        }
        if !contained {
            command.envs([
                ("NO_COLOR", "1"),
                ("FORCE_COLOR", "0"),
                ("GIT_TERMINAL_PROMPT", "0"),
                ("GIT_PAGER", "cat"),
                ("PAGER", "cat"),
                ("PYTHONIOENCODING", "utf-8"),
                ("PYTHONUTF8", "1"),
            ]);
        }
        #[cfg(unix)]
        {
            use std::os::unix::process::CommandExt;
            #[cfg(target_os = "linux")]
            let ownership_fd = observation.as_ref().map(servers::Capture::fd);
            // Match detached source commands: no controlling terminal, with an
            // owned process group for cancellation while the parent is alive.
            // SAFETY: setsid is async-signal-safe; this hook calls no allocator.
            unsafe {
                command.as_std_mut().pre_exec(move || {
                    nix::unistd::setsid().map_err(std::io::Error::from)?;
                    #[cfg(target_os = "linux")]
                    if let Some(fd) = ownership_fd
                        && nix::libc::fcntl(fd, nix::libc::F_SETFD, 0) == -1
                    {
                        return Err(std::io::Error::last_os_error());
                    }
                    Ok(())
                });
            }
        }
        #[cfg(windows)]
        {
            command.creation_flags(0x08000000 | if contained { 0x00000004 } else { 0 });
        }
        let started = Instant::now();
        #[cfg(target_os = "linux")]
        let mut anchor = None;
        let (mut child, group, id) = {
            #[cfg(target_os = "linux")]
            let _admission = observation
                .as_ref()
                .map(|capture| capture.owner.admit())
                .transpose()?;
            let mut jobs = self
                .state
                .jobs
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            ensure!(
                !self.state.stopping.load(Ordering::Acquire),
                "Application is shutting down"
            );
            let mut child = match command.spawn() {
                Ok(child) => child,
                Err(error) => {
                    if contained {
                        let message = if error.kind() == std::io::ErrorKind::NotFound {
                            format!("{} was not found", exe.to_string_lossy())
                        } else {
                            error.to_string()
                        };
                        return Ok(
                            json!({"missing":error.kind()==std::io::ErrorKind::NotFound,"error":message,"code":null,"stdout":"","stderr":"","timedOut":false,"cancelled":false,"ms":started.elapsed().as_millis()}),
                        );
                    }
                    return Ok(
                        json!({"missing":error.kind()==std::io::ErrorKind::NotFound,"error":error.to_string(),"code":null,"output":"","timedOut":false,"cancelled":false,"seconds":started.elapsed().as_secs_f64()}),
                    );
                }
            };
            let group = match Group::new(&child, contained, anchored) {
                Ok(group) => Arc::new(group),
                Err(error) => {
                    let _ = child.start_kill();
                    return Err(error);
                }
            };
            #[cfg(target_os = "linux")]
            if anchored {
                anchor = Some(servers::linux::Anchor::new(
                    child.id().context("Owned command has no process ID")?,
                )?);
            }
            let id = uuid::Uuid::new_v4();
            jobs.insert(id, group.clone());
            (child, group, id)
        };
        let _lease = Lease {
            id,
            group: group.clone(),
            state: self.state.clone(),
        };
        #[cfg(target_os = "linux")]
        let mut ownership_reader: Option<servers::Reader> = observation
            .as_mut()
            .map(servers::Capture::spawned)
            .transpose()?;
        #[cfg(not(target_os = "linux"))]
        let mut ownership_reader: Option<servers::Reader> = None;
        let mut ownership_buffer = [0; 1024];
        let mut ownership_done = false;
        let input = if let Some(config) = raw.take() {
            let mut stdin = child.stdin.take().context("Handler stdin unavailable")?;
            Some(tokio::spawn(async move {
                let _ = stdin.write_all(&config.input).await;
                let _ = stdin.shutdown().await;
            }))
        } else {
            None
        };
        #[cfg(windows)]
        {
            if let Some(scripts) = _scripts {
                fs::write(scripts.dir.join("go"), [])?;
            }
        }
        let mut stdout = child.stdout.take().context("Command stdout unavailable")?;
        let mut stderr = child.stderr.take().context("Command stderr unavailable")?;
        let mut out = Decoder::default();
        let mut err = Decoder::default();
        let mut output = Output::default();
        let mut first_out = FirstCapture::default();
        let mut first_err = FirstCapture::default();
        let mut a = [0; 8192];
        let mut b = [0; 8192];
        let (mut stdout_done, mut stderr_done, mut timed_out, mut cancelled) =
            (false, false, false, false);
        let deadline = tokio::time::Instant::now() + Duration::from_secs_f64(seconds);
        let mut exit = None;
        let mut exited = None;
        let mut tick = tokio::time::interval(Duration::from_millis(20));
        loop {
            if exit.is_some()
                && stdout_done
                && stderr_done
                && (observation.is_none() || ownership_done)
            {
                break;
            }
            tokio::select! {
                read=async{ownership_reader.as_mut().expect("owned metadata reader").read(&mut ownership_buffer).await},if ownership_reader.is_some()&&!ownership_done=>{let n=read.context("Read owned command metadata")?;if let Some(capture)=&mut observation{capture.add(&ownership_buffer[..n]);ownership_done=n==0||capture.pids().is_ok();}},
                read=stdout.read(&mut a),if !stdout_done=>{let n=read.context("Read command stdout")?;stdout_done=n==0;if contained{first_out.add(&a[..n],stdout_done);}else{out.add(&a[..n],stdout_done,&mut output);}},
                read=stderr.read(&mut b),if !stderr_done=>{let n=read.context("Read command stderr")?;stderr_done=n==0;if contained{first_err.add(&b[..n],stderr_done);}else{err.add(&b[..n],stderr_done,&mut output);}},
                _=tick.tick()=>{
                    if exit.is_none() && let Some(status)=group.poll(&mut child).context("Wait for command")? {
                        exit=Some(status);exited=Some(tokio::time::Instant::now());
                        // Reaping and revoking kill authority share the same lock, so app
                        // shutdown cannot race a reused process/group id after normal exit.
                        if !contained{self.state.jobs.lock().unwrap_or_else(std::sync::PoisonError::into_inner).remove(&id);}
                    }
                    cancelled|=cancel.load(Ordering::Acquire)||self.state.stopping.load(Ordering::Acquire);
                    timed_out|=tokio::time::Instant::now()>=deadline;
                    if cancelled||timed_out {group.kill().context("Stop owned command process tree")?;}
                    if !contained&&exited.is_some_and(|at|at.elapsed()>=GRACE) {break;}
                }
            }
        }
        group
            .kill()
            .context("Clean up owned command process tree")?;
        #[cfg(target_os = "linux")]
        let observed = if let Some(capture) = &observation {
            let mut result = (|| -> Result<Vec<u16>> {
                ensure!(
                    !cancelled && !timed_out,
                    "Command was cancelled or timed out before listener adoption"
                );
                let pids = capture.pids()?;
                self.state.servers.adopt(
                    &capture.owner,
                    anchor.as_ref().context("Owned command anchor is absent")?,
                    &pids,
                    cancel,
                    Instant::now() + Duration::from_secs(1),
                )?;
                capture
                    .owner
                    .ports(cancel, Instant::now() + Duration::from_secs(1))
                    .map(|ports| {
                        ports
                            .into_iter()
                            .filter(|port| !capture.before.contains(port))
                            .collect()
                    })
            })();
            group
                .reap(&mut child)
                .context("Reap observed command leader")?;
            if result.as_ref().is_ok_and(Vec::is_empty)
                && capture.pids().is_ok_and(|pids| !pids.is_empty())
            {
                result = async {
                    let until = Instant::now() + servers::settle();
                    while Instant::now() < until {
                        tokio::time::sleep(Duration::from_millis(500)).await;
                        ensure!(
                            !cancel.load(Ordering::Acquire),
                            "Listener observation cancelled"
                        );
                        let ports = capture
                            .owner
                            .ports(cancel, Instant::now() + Duration::from_secs(1))?
                            .into_iter()
                            .filter(|port| !capture.before.contains(port))
                            .collect::<Vec<_>>();
                        if !ports.is_empty() {
                            return Ok(ports);
                        }
                    }
                    Ok(vec![])
                }
                .await;
            }
            Some(result)
        } else {
            None
        };
        if contained {
            #[cfg(unix)]
            let status = group.reap(&mut child).context("Reap contained handler")?;
            #[cfg(windows)]
            let status = {
                group.finish();
                exit.context("Handler did not exit")?
            };
            if let Some(input) = input {
                input.abort();
                let _ = input.await;
            }
            first_out.add(&[], true);
            first_err.add(&[], true);
            return Ok(
                json!({"code":if timed_out{None}else{status.code()},"stdout":first_out.text(),"stderr":first_err.text(),"timedOut":timed_out,"cancelled":cancelled,"ms":started.elapsed().as_millis()}),
            );
        }
        let status = exit.context("Command did not exit")?;
        out.add(&[], true, &mut output);
        err.add(&[], true, &mut output);
        let result = json!({"code":status.code(),"output":output.text(),"timedOut":timed_out,"cancelled":cancelled,"seconds":started.elapsed().as_secs_f64()});
        #[cfg(target_os = "linux")]
        let result = {
            let mut result = result;
            if let Some(observed) = observed {
                match observed {
                    Ok(ports) => result["nativeServerPorts"] = json!(ports),
                    Err(error) => result["nativeServerObservationError"] = json!(error.to_string()),
                }
            }
            result
        };
        Ok(result)
    }
    pub async fn shutdown(&self) {
        self.state.stopping.store(true, Ordering::Release);
        self.state.servers.close();
        for group in self
            .state
            .jobs
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .values()
        {
            if let Err(error) = group.kill() {
                eprintln!("Stop owned command process tree: {error}");
            }
        }
        while !self
            .state
            .jobs
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .is_empty()
        {
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    }
}
static SHARED: LazyLock<Commands> = LazyLock::new(Commands::default);
/// Shared ownership registry for trusted rule handlers and ordinary tool commands.
pub fn shared() -> Commands {
    SHARED.clone()
}
static RUNTIME: LazyLock<tokio::runtime::Runtime> = LazyLock::new(|| {
    tokio::runtime::Builder::new_multi_thread()
        .worker_threads(2)
        .enable_all()
        .build()
        .expect("command executor")
});
pub(crate) fn runtime() -> &'static tokio::runtime::Runtime {
    &RUNTIME
}
pub fn run(
    name: &str,
    args: &Value,
    cwd: &Path,
    private: &Path,
    approved: bool,
    cancel: &AtomicBool,
) -> Result<Value> {
    RUNTIME.block_on(SHARED.execute(name, args, cwd, private, approved, cancel))
}
#[allow(clippy::too_many_arguments)]
pub fn run_owned(
    owner: &servers::Owner,
    name: &str,
    args: &Value,
    cwd: &Path,
    private: &Path,
    approved: bool,
    cancel: &AtomicBool,
) -> Result<Value> {
    RUNTIME.block_on(SHARED.execute_owned(owner, name, args, cwd, private, approved, cancel))
}
pub fn shutdown() {
    RUNTIME.block_on(SHARED.shutdown());
}
