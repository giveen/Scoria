//! Bounded stdio JSON-RPC and owned-process cleanup shared by official CLI adapters.
use anyhow::{Context, Result, bail};
use serde_json::{Value, json};
use std::{
    collections::BTreeMap,
    io::{BufRead, BufReader, Read, Write},
    path::{Path, PathBuf},
    process::{Child, Command, Stdio},
    sync::{
        Arc, LazyLock, Mutex, Weak,
        atomic::{AtomicBool, Ordering},
        mpsc,
    },
    time::{Duration, Instant},
};
const RPC_TIMEOUT: Duration = Duration::from_secs(30);
const MAX_FRAME: usize = 32 * 1024 * 1024;
/// Physical capture fixtures opt into strict admission. Never fall back to a
/// user's installed provider CLI when fixture configuration is malformed.
pub(crate) fn fixture_cli_only() -> bool {
    std::env::var_os("SCORIA_OWNED_CLI_ROOT").is_some()
}
pub(crate) fn fixture_cli_path(path: &Path) -> Result<PathBuf> {
    let Some(root) = std::env::var_os("SCORIA_OWNED_CLI_ROOT") else {
        return Ok(path.into());
    };
    let root = PathBuf::from(root);
    if !root.is_absolute()
        || !path.is_absolute()
        || !path.starts_with(&root)
        || path
            .components()
            .any(|part| matches!(part, std::path::Component::ParentDir))
    {
        bail!("Fixture CLI must be an explicit executable inside the owned root");
    }
    let root = root
        .canonicalize()
        .context("Owned CLI fixture root is unavailable")?;
    let path = path
        .canonicalize()
        .context("Owned CLI fixture is unavailable")?;
    if !root.is_dir() || !path.starts_with(&root) || !path.is_file() {
        bail!("Fixture CLI is outside the owned root");
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        if path.metadata()?.permissions().mode() & 0o111 == 0 {
            bail!("Owned CLI fixture is not executable");
        }
    }
    Ok(path)
}
#[derive(Clone, Copy, Debug)]
pub enum Framing {
    ContentLength,
    Lines,
    Text,
}
impl Framing {
    fn maximum(self) -> usize {
        match self {
            Self::ContentLength => MAX_FRAME,
            Self::Lines => 256 * 1024 * 1024,
            Self::Text => 8 * 1024 * 1024,
        }
    }
    fn queue(self) -> usize {
        match self {
            Self::ContentLength => 16,
            Self::Lines | Self::Text => 4,
        }
    }
}
type OwnedChild = Arc<Mutex<Child>>;
static CHILDREN: LazyLock<Mutex<BTreeMap<u32, Weak<Mutex<Child>>>>> =
    LazyLock::new(|| Mutex::new(BTreeMap::new()));
static SHUTTING_DOWN: AtomicBool = AtomicBool::new(false);
/// Called by the application quit hook: workers may still be awaiting a reply or
/// a native approval, so reaping cannot depend on a later provider callback.
pub fn shutdown() {
    SHUTTING_DOWN.store(true, Ordering::Release);
    let children = {
        let mut children = CHILDREN
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        std::mem::take(&mut *children)
            .into_values()
            .filter_map(|child| child.upgrade())
            .collect::<Vec<_>>()
    };
    for child in children {
        let mut child = child
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let _ = child.kill();
        let _ = child.wait();
    }
}

#[derive(Debug)]
pub struct RpcError {
    pub code: i64,
    pub message: String,
}
impl std::fmt::Display for RpcError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.message)
    }
}
impl std::error::Error for RpcError {}

/// One owned CLI. Dropping a cancelled, failed or finished probe always reaps it.
#[derive(Clone)]
pub(crate) struct StopHandle(Weak<Mutex<Child>>);
impl StopHandle {
    pub(crate) fn live(&self) -> bool {
        self.0.strong_count() > 0
    }
    /// Called only by a provider-owned background disconnect/shutdown worker.
    pub(crate) fn stop(&self) {
        if let Some(child) = self.0.upgrade() {
            let mut child = child
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            let _ = child.kill();
            let _ = child.wait();
        }
    }
}
pub struct Connection {
    child: OwnedChild,
    pid: u32,
    input: mpsc::SyncSender<Vec<u8>>,
    pub(crate) replies: mpsc::Receiver<Result<Value, String>>,
    pub(crate) next: u64,
    pub cli_path: PathBuf,
    pub(crate) secret: String,
    framing: Framing,
}
impl Connection {
    pub(crate) fn stop_handle(&self) -> StopHandle {
        StopHandle(Arc::downgrade(&self.child))
    }
    pub fn spawn(
        path: &Path,
        args: &[&str],
        environment: &[(&str, &str)],
        key: &str,
        framing: Framing,
        cancel: &AtomicBool,
    ) -> Result<Self> {
        let path = fixture_cli_path(path)?;
        if cancel.load(Ordering::Acquire) || SHUTTING_DOWN.load(Ordering::Acquire) {
            bail!("Request cancelled");
        }
        // Serialize process creation with the quit observer so a child cannot be
        // spawned in the gap between its shutdown snapshot and application exit.
        let mut children = CHILDREN
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if SHUTTING_DOWN.load(Ordering::Acquire) {
            bail!("Request cancelled");
        }
        let mut command = Command::new(&path);
        command
            .args(args)
            .env_remove("NODE_DEBUG")
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        for (name, value) in environment {
            command.env(name, value);
        }
        let mut child = command.spawn().context("Start the official provider CLI")?;
        let Some(mut input) = child.stdin.take() else {
            let _ = child.kill();
            let _ = child.wait();
            bail!("CLI has no input");
        };
        let Some(output) = child.stdout.take() else {
            let _ = child.kill();
            let _ = child.wait();
            bail!("CLI has no output");
        };
        if let Some(mut stderr) = child.stderr.take() {
            // Drain without retaining credential-bearing diagnostics or blocking the child.
            std::thread::spawn(move || {
                let _ = std::io::copy(&mut stderr, &mut std::io::sink());
            });
        }
        let pid = child.id();
        let child = Arc::new(Mutex::new(child));
        if SHUTTING_DOWN.load(Ordering::Acquire) {
            let mut child = child
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            let _ = child.kill();
            let _ = child.wait();
            bail!("Request cancelled");
        }
        children.insert(pid, Arc::downgrade(&child));
        drop(children);
        let (tx, replies) = mpsc::sync_channel(framing.queue());
        let (outbound, writes) = mpsc::sync_channel::<Vec<u8>>(framing.queue());
        let failures = tx.clone();
        std::thread::spawn(move || {
            while let Ok(bytes) = writes.recv() {
                if input.write_all(&bytes).and_then(|_| input.flush()).is_err() {
                    let _ = failures.send(Err("CLI input disconnected".into()));
                    break;
                }
            }
        });
        std::thread::spawn(move || {
            let mut output = BufReader::new(output);
            loop {
                let frame = match framing {
                    Framing::ContentLength => read_frame(&mut output),
                    Framing::Lines => read_line(&mut output),
                    Framing::Text => read_text(&mut output),
                }
                .map_err(|error| error.to_string());
                let done = frame.is_err();
                if tx.send(frame).is_err() || done {
                    break;
                }
            }
        });
        let runtime = Self {
            child,
            pid,
            input: outbound,
            replies,
            next: 1,
            cli_path: path,
            secret: key.into(),
            framing,
        };
        Ok(runtime)
    }
    pub(crate) fn write(&mut self, message: &Value) -> Result<()> {
        let bytes = serde_json::to_vec(message)?;
        if bytes.len() > self.framing.maximum() {
            bail!("CLI request exceeds the size limit");
        }
        let mut frame = match self.framing {
            Framing::ContentLength => {
                format!("Content-Length: {}\r\n\r\n", bytes.len()).into_bytes()
            }
            Framing::Lines => Vec::new(),
            Framing::Text => bail!("Plain CLI output does not accept JSON-RPC requests"),
        };
        frame.extend(bytes);
        if matches!(self.framing, Framing::Lines) {
            frame.push(b'\n');
        }
        self.input
            .try_send(frame)
            .map_err(|_| anyhow::anyhow!("CLI input queue is blocked or closed"))?;
        Ok(())
    }
    pub fn request(&mut self, method: &str, params: Value, cancel: &AtomicBool) -> Result<Value> {
        self.request_timeout(method, params, cancel, RPC_TIMEOUT)
    }
    pub(crate) fn notify(&mut self, method: &str, params: Value) -> Result<()> {
        self.write(&json!({"jsonrpc":"2.0","method":method,"params":params}))
    }
    pub(crate) fn answer(&mut self, id: Value, result: Value) -> Result<()> {
        self.write(&json!({"jsonrpc":"2.0","id":id,"result":result}))
    }
    pub(crate) fn next_message(&self, wait: Duration) -> Result<Option<Value>> {
        match self.replies.recv_timeout(wait) {
            Ok(Ok(value)) => Ok(Some(value)),
            Ok(Err(error)) => bail!("CLI disconnected: {error}"),
            Err(mpsc::RecvTimeoutError::Disconnected) => bail!("CLI disconnected"),
            Err(mpsc::RecvTimeoutError::Timeout) => Ok(None),
        }
    }
    pub(crate) fn result(&self, message: &Value) -> Result<Value> {
        if let Some(error) = message.get("error") {
            let text = error["message"].as_str().unwrap_or("CLI RPC error");
            let message = if self.secret.is_empty() {
                text.to_owned()
            } else {
                text.replace(&self.secret, "[redacted]")
            };
            return Err(RpcError {
                code: error["code"].as_i64().unwrap_or_default(),
                message,
            }
            .into());
        }
        Ok(message["result"].clone())
    }
    pub fn capture(
        path: &Path,
        args: &[&str],
        cancel: &AtomicBool,
        timeout: Duration,
        most: usize,
        tail: bool,
    ) -> Result<String> {
        let mut process = Self::spawn(path, args, &[], "", Framing::Text, cancel)?;
        let (closed, _) = mpsc::sync_channel(1);
        drop(std::mem::replace(&mut process.input, closed));
        let until = Instant::now() + timeout;
        let mut text = String::new();
        loop {
            if cancel.load(Ordering::Acquire) {
                bail!("Request cancelled");
            }
            if Instant::now() >= until {
                bail!("CLI command timed out");
            }
            match process.replies.recv_timeout(Duration::from_millis(25)) {
                Ok(Ok(Value::String(line))) => {
                    text.push_str(&line);
                    if text.encode_utf16().count() > most {
                        if !tail {
                            bail!("CLI output exceeds the size limit");
                        }
                        let units = text.encode_utf16().collect::<Vec<_>>();
                        text = String::from_utf16_lossy(&units[units.len().saturating_sub(most)..]);
                    }
                }
                Ok(Ok(_)) | Err(mpsc::RecvTimeoutError::Timeout) => {}
                Ok(Err(error)) if error == "End of stream" => break,
                Ok(Err(error)) => bail!("CLI disconnected: {error}"),
                Err(mpsc::RecvTimeoutError::Disconnected) => break,
            }
        }
        Ok(text)
    }
    pub fn request_timeout(
        &mut self,
        method: &str,
        params: Value,
        cancel: &AtomicBool,
        timeout: Duration,
    ) -> Result<Value> {
        let id = self.next;
        self.next = self
            .next
            .checked_add(1)
            .context("CLI request identifier limit reached")?;
        if cancel.load(Ordering::Acquire) {
            bail!("Request cancelled");
        }
        self.write(&json!({"jsonrpc":"2.0","id":id,"method":method,"params":params}))?;
        let deadline = Instant::now() + timeout;
        loop {
            if cancel.load(Ordering::Acquire) {
                bail!("Request cancelled");
            }
            if Instant::now() >= deadline {
                bail!("CLI request timed out ({method})");
            }
            match self.replies.recv_timeout(Duration::from_millis(25)) {
                Ok(Ok(reply)) if reply["id"] == id && reply.get("method").is_none() => {
                    if let Some(error) = reply.get("error") {
                        let message = error["message"].as_str().unwrap_or("CLI RPC error");
                        let message = if self.secret.is_empty() {
                            message.into()
                        } else {
                            message.replace(&self.secret, "[redacted]")
                        };
                        return Err(RpcError {
                            code: error["code"].as_i64().unwrap_or_default(),
                            message,
                        }
                        .into());
                    }
                    return Ok(reply["result"].clone());
                }
                Ok(Ok(reply)) if reply.get("method").is_some() && reply.get("id").is_some() => {
                    self.write(&json!({"jsonrpc":"2.0","id":reply["id"],"error":{"code":-32601,"message":format!("Method not found: {}",reply["method"].as_str().unwrap_or(""))}}))?;
                }
                Ok(Ok(_)) | Err(mpsc::RecvTimeoutError::Timeout) => {}
                Ok(Err(message)) => bail!("CLI disconnected: {message}"),
                Err(mpsc::RecvTimeoutError::Disconnected) => bail!("CLI disconnected"),
            }
        }
    }
}
impl Drop for Connection {
    fn drop(&mut self) {
        let mut child = self
            .child
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let (closed, _) = mpsc::sync_channel(1);
        drop(std::mem::replace(&mut self.input, closed));
        // Let queued cancellation/detach messages flush and EOF end the owned CLI.
        // This transport lives on provider workers, never the GPUI event thread.
        let until = Instant::now() + Duration::from_millis(200);
        let mut exited = false;
        while Instant::now() < until {
            if matches!(child.try_wait(), Ok(Some(_))) {
                exited = true;
                break;
            }
            std::thread::sleep(Duration::from_millis(5));
        }
        // Only this child is owned; never kill by executable name or touch an interactive CLI.
        if !exited {
            let _ = child.kill();
            let _ = child.wait();
        }
        CHILDREN
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .remove(&self.pid);
    }
}

fn read_frame(reader: &mut impl BufRead) -> Result<Value> {
    let mut length = None;
    let mut header_size = 0;
    loop {
        let mut line = Vec::new();
        // Bound before allocating a line: a malicious or broken CLI cannot stream an unbounded header.
        let count = reader.take(8193).read_until(b'\n', &mut line)?;
        if count == 0 {
            bail!("End of stream");
        }
        header_size += count;
        if header_size > 8192 {
            bail!("CLI frame header is too large");
        }
        if line == b"\r\n" || line == b"\n" {
            break;
        }
        let line = std::str::from_utf8(&line).context("CLI frame header is not text")?;
        if let Some((name, value)) = line.split_once(':')
            && name.eq_ignore_ascii_case("content-length")
        {
            let parsed: usize = value.trim().parse().context("Invalid CLI Content-Length")?;
            if length.replace(parsed).is_some() {
                bail!("Duplicate CLI Content-Length");
            }
        }
    }
    let length = length.context("CLI frame has no Content-Length")?;
    if length > MAX_FRAME {
        bail!("CLI frame exceeds the size limit");
    }
    let mut body = vec![0; length];
    reader.read_exact(&mut body)?;
    serde_json::from_slice(&body).context("Invalid CLI frame JSON")
}

fn read_line(reader: &mut impl BufRead) -> Result<Value> {
    loop {
        let mut bytes = Vec::new();
        let count = reader
            .take(256 * 1024 * 1024 + 1)
            .read_until(b'\n', &mut bytes)?;
        if count == 0 {
            bail!("End of stream");
        }
        if count > 256 * 1024 * 1024 {
            bail!("CLI frame exceeds the size limit");
        }
        if let Ok(value) = serde_json::from_slice(&bytes) {
            return Ok(value);
        }
    }
}
fn read_text(reader: &mut impl BufRead) -> Result<Value> {
    let mut bytes = Vec::new();
    let count = reader
        .take(8 * 1024 * 1024 + 1)
        .read_until(b'\n', &mut bytes)?;
    if count == 0 {
        bail!("End of stream");
    }
    if count > 8 * 1024 * 1024 {
        bail!("CLI output line exceeds the size limit");
    }
    Ok(Value::String(String::from_utf8_lossy(&bytes).into_owned()))
}
