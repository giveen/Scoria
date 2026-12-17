use anyhow::{Context, Result, ensure};
use std::{
    collections::BTreeSet,
    fs::{self, File},
    io::Read,
    os::unix::{fs::MetadataExt, io::AsRawFd},
    path::{Path, PathBuf},
    sync::atomic::{AtomicBool, Ordering},
    time::Instant,
};
const STAT_BYTES: u64 = 8192;
#[derive(Clone, Debug, PartialEq, Eq)]
struct Identity {
    pid: u32,
    parent: u32,
    group: u32,
    session: u32,
    start: u64,
    state: u8,
}
fn identity(bytes: &[u8]) -> Result<Identity> {
    // Linux comm is arbitrary bytes, including spaces, ')' and invalid UTF-8.
    // Only parse the ASCII identity fields outside that ignored name.
    let end = bytes
        .iter()
        .rposition(|byte| *byte == b')')
        .context("Process identity has no command boundary")?;
    let start = bytes
        .iter()
        .position(|byte| *byte == b' ')
        .context("Process ID is absent")?;
    let pid = std::str::from_utf8(&bytes[..start])?.parse()?;
    let fields = std::str::from_utf8(&bytes[end + 1..])?
        .split_whitespace()
        .collect::<Vec<_>>();
    ensure!(fields.len() >= 20, "Process identity is truncated");
    Ok(Identity {
        pid,
        parent: fields[1].parse()?,
        group: fields[2].parse()?,
        session: fields[3].parse()?,
        start: fields[19].parse()?,
        state: fields[0].as_bytes().first().copied().unwrap_or_default(),
    })
}
fn bytes(path: &Path, max: u64) -> Result<Vec<u8>> {
    let mut file = File::open(path)?;
    let mut bytes = vec![];
    Read::take(&mut file, max + 1).read_to_end(&mut bytes)?;
    ensure!(
        bytes.len() as u64 <= max,
        "Process metadata exceeds its read budget"
    );
    Ok(bytes)
}
fn text(path: &Path, max: u64) -> Result<String> {
    Ok(String::from_utf8(bytes(path, max)?)?)
}
pub struct Process {
    directory: File,
    id: Identity,
    uid: u32,
}
impl Process {
    fn pin(pid: u32) -> Result<Option<Self>> {
        let directory = match File::open(format!("/proc/{pid}")) {
            Ok(file) => file,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(None),
            Err(error) => return Err(error.into()),
        };
        let uid = directory.metadata()?.uid();
        let path = PathBuf::from(format!("/proc/self/fd/{}", directory.as_raw_fd()));
        let id = match bytes(&path.join("stat"), STAT_BYTES) {
            Ok(value) => identity(&value)?,
            Err(error)
                if error.downcast_ref::<std::io::Error>().is_some_and(|e| {
                    matches!(
                        e.kind(),
                        std::io::ErrorKind::NotFound | std::io::ErrorKind::NotADirectory
                    )
                }) =>
            {
                return Ok(None);
            }
            Err(error) => return Err(error),
        };
        ensure!(id.pid == pid, "Process ID changed during adoption");
        Ok(Some(Self { directory, id, uid }))
    }
    fn path(&self) -> PathBuf {
        PathBuf::from(format!("/proc/self/fd/{}", self.directory.as_raw_fd()))
    }
    fn current(&self) -> Result<Option<Identity>> {
        match bytes(&self.path().join("stat"), STAT_BYTES) {
            Ok(value) => Ok(Some(identity(&value)?)),
            Err(error)
                if error.downcast_ref::<std::io::Error>().is_some_and(|e| {
                    matches!(
                        e.kind(),
                        std::io::ErrorKind::NotFound | std::io::ErrorKind::NotADirectory
                    ) || e.raw_os_error() == Some(nix::libc::ESRCH)
                }) =>
            {
                Ok(None)
            }
            Err(error) => Err(error),
        }
    }
    pub fn identity(&self) -> (u32, u64) {
        (self.id.pid, self.id.start)
    }
    pub fn child(&self, pid: u32) -> Result<Option<Self>> {
        ensure!(
            self.live()?,
            "Owned process exited before child observation"
        );
        let Some(child) = Self::pin(pid)? else {
            return Ok(None);
        };
        ensure!(
            child.uid == self.uid
                && child.id.parent == self.id.pid
                && child.id.group == self.id.group
                && child.id.session == self.id.session
                && child.id.start >= self.id.start,
            "Process is not an owned listener descendant"
        );
        if matches!(child.id.state, b'Z' | b'X') {
            return Ok(None);
        }
        ensure!(
            self.live()?,
            "Owned process exited during child observation"
        );
        Ok(Some(child))
    }
    pub fn children(&self) -> Result<Vec<u32>> {
        let path = self
            .path()
            .join("task")
            .join(self.id.pid.to_string())
            .join("children");
        match text(&path, 8192) {
            Ok(value) => {
                let children = value
                    .split_whitespace()
                    .map(str::parse)
                    .collect::<std::result::Result<Vec<u32>, _>>()?;
                ensure!(children.len() <= 256, "Owned process child budget exceeded");
                Ok(children)
            }
            Err(error)
                if error.downcast_ref::<std::io::Error>().is_some_and(|e| {
                    e.kind() == std::io::ErrorKind::NotFound
                        || e.raw_os_error() == Some(nix::libc::ESRCH)
                }) =>
            {
                Ok(vec![])
            }
            Err(error) => Err(error),
        }
    }
    pub fn live(&self) -> Result<bool> {
        Ok(self.current()?.is_some_and(|id| {
            id.pid == self.id.pid
                && id.start == self.id.start
                && id.group == self.id.group
                && id.session == self.id.session
                && !matches!(id.state, b'Z' | b'X')
        }))
    }
    pub fn ports(&self, cancel: &AtomicBool, deadline: Instant) -> Result<BTreeSet<u16>> {
        ensure!(self.live()?, "Adopted listener process exited");
        let mut sockets = BTreeSet::new();
        let directory = self.path().join("fd");
        for (n, entry) in fs::read_dir(directory)?.enumerate() {
            ensure!(n < 4096, "Owned process file descriptor budget exceeded");
            ensure!(
                !cancel.load(Ordering::Acquire) && Instant::now() < deadline,
                "Listener observation cancelled or timed out"
            );
            let entry = entry?;
            let target = match fs::read_link(entry.path()) {
                Ok(target) => target,
                Err(error) if error.kind() == std::io::ErrorKind::NotFound => continue,
                Err(error) => return Err(error.into()),
            };
            if let Some(inode) = target
                .to_str()
                .and_then(|s| s.strip_prefix("socket:["))
                .and_then(|s| s.strip_suffix(']'))
                .and_then(|s| s.parse::<u64>().ok())
            {
                sockets.insert(inode);
            }
        }
        let mut ports = BTreeSet::new();
        if sockets.is_empty() {
            return Ok(ports);
        }
        // The namespace table may contain other processes. Resolve only the
        // inodes already proven to be held by this pinned owned process; never
        // retain or expose any other row, and never probe a TCP endpoint.
        for table in ["tcp", "tcp6"] {
            let file = match File::open(self.path().join("net").join(table)) {
                Ok(file) => file,
                Err(error) if error.kind() == std::io::ErrorKind::NotFound => continue,
                Err(error) => return Err(error.into()),
            };
            use std::io::BufRead;
            let mut reader = std::io::BufReader::new(file);
            let mut consumed = 0usize;
            let mut line = String::new();
            loop {
                ensure!(
                    !cancel.load(Ordering::Acquire) && Instant::now() < deadline,
                    "Listener observation cancelled or timed out"
                );
                line.clear();
                let count = reader.by_ref().take(8193).read_line(&mut line)?;
                if count == 0 {
                    break;
                }
                ensure!(count <= 8192, "TCP metadata row exceeds its read budget");
                consumed += count;
                ensure!(
                    consumed <= 4 * 1024 * 1024,
                    "TCP metadata exceeds its read budget"
                );
                if let Some(port) = listener(&line, &sockets) {
                    ports.insert(port);
                }
            }
        }
        ensure!(self.live()?, "Adopted listener process exited");
        Ok(ports)
    }
}
pub struct Anchor {
    leader: Process,
}
impl Anchor {
    pub fn new(pid: u32) -> Result<Self> {
        let leader = Process::pin(pid)?.context("Owned command leader exited before anchoring")?;
        ensure!(
            leader.id.parent == std::process::id()
                && leader.id.group == pid
                && leader.id.session == pid,
            "Command is not the app's private process group"
        );
        Ok(Self { leader })
    }
    pub fn adopt(&self, pid: u32) -> Result<Option<Process>> {
        let current = self
            .leader
            .current()?
            .context("Command leader was reaped before listener adoption")?;
        ensure!(
            current.pid == self.leader.id.pid
                && current.start == self.leader.id.start
                && current.group == self.leader.id.group
                && current.session == self.leader.id.session,
            "Command anchor identity changed"
        );
        let Some(process) = Process::pin(pid)? else {
            return Ok(None);
        };
        ensure!(
            process.uid == self.leader.uid
                && process.id.start >= self.leader.id.start
                && process.id.group == self.leader.id.pid
                && process.id.session == self.leader.id.pid,
            "Reported process is not in the anchored owned command group"
        );
        if matches!(process.id.state, b'Z' | b'X') {
            return Ok(None);
        }
        Ok(Some(process))
    }
}
fn listener(line: &str, owned: &BTreeSet<u64>) -> Option<u16> {
    let fields = line.split_whitespace().collect::<Vec<_>>();
    if fields.get(3) != Some(&"0A") {
        return None;
    }
    let inode = fields.get(9)?.parse::<u64>().ok()?;
    if !owned.contains(&inode) {
        return None;
    }
    let port = u16::from_str_radix(fields.get(1)?.rsplit_once(':')?.1, 16).ok()?;
    (port > 0).then_some(port)
}

#[cfg(test)]
mod tests {
    use super::*;
    struct Leader(std::process::Child);
    impl Leader {
        fn new() -> Self {
            use std::os::unix::process::CommandExt;
            let mut command = std::process::Command::new("bash");
            command
                .args(["-c", "sleep 10"])
                .stdin(std::process::Stdio::null())
                .stdout(std::process::Stdio::null())
                .stderr(std::process::Stdio::null());
            unsafe {
                command.pre_exec(|| {
                    nix::unistd::setsid()
                        .map(|_| ())
                        .map_err(std::io::Error::from)
                });
            }
            Self(command.spawn().unwrap())
        }
    }
    impl Drop for Leader {
        fn drop(&mut self) {
            let _ = self.0.kill();
            let _ = self.0.wait();
        }
    }
    #[test]
    fn revoke_during_validated_process_pause_is_prompt_and_cannot_reinsert_or_pin() {
        let mut leader = Leader::new();
        let anchor = Anchor::new(leader.0.id()).unwrap();
        let pid = leader.0.id();
        let registry = crate::commands::servers::Registry::default();
        let pin = std::sync::Arc::new(());
        let erased: std::sync::Arc<dyn crate::commands::servers::KeepAlive> = pin.clone();
        let owner = registry
            .owner_with_pin("validation-race", Some(std::sync::Arc::downgrade(&erased)))
            .unwrap();
        drop(erased);
        let (ready_tx, ready_rx) = std::sync::mpsc::channel();
        let (resume_tx, resume_rx) = std::sync::mpsc::channel();
        let stale = owner.clone();
        let worker_registry = registry.clone();
        let worker = std::thread::spawn(move || {
            let processes = worker_registry
                .validate(
                    &stale,
                    &anchor,
                    &[pid],
                    &AtomicBool::new(false),
                    Instant::now() + std::time::Duration::from_secs(2),
                )
                .unwrap();
            assert_eq!(processes.len(), 1);
            ready_tx.send(()).unwrap();
            resume_rx
                .recv_timeout(std::time::Duration::from_secs(2))
                .unwrap();
            worker_registry.insert(
                &stale,
                processes,
                &AtomicBool::new(false),
                Instant::now() + std::time::Duration::from_secs(1),
            )
        });
        ready_rx
            .recv_timeout(std::time::Duration::from_secs(2))
            .unwrap();
        let (revoked_tx, revoked_rx) = std::sync::mpsc::channel();
        let revoke = owner.clone();
        let revoker = std::thread::spawn(move || {
            revoke.revoke();
            revoked_tx.send(()).unwrap();
        });
        // Validation is deliberately still suspended. Revocation must finish
        // before we allow that stage to progress, not after a validation timeout.
        let prompt = revoked_rx.recv_timeout(std::time::Duration::from_millis(250));
        resume_tx.send(()).unwrap();
        revoker.join().unwrap();
        assert!(
            prompt.is_ok(),
            "Revocation waited behind process validation"
        );
        assert!(
            worker.join().unwrap().is_err(),
            "A stale validation inserted after revocation"
        );
        assert_eq!(std::sync::Arc::strong_count(&pin), 1);
        assert!(
            registry
                .state
                .records
                .lock()
                .unwrap()
                .get(&owner.id)
                .is_none()
        );
        assert!(!owner.active());
        assert!(
            leader.0.try_wait().unwrap().is_none(),
            "Observation revocation killed an owned process"
        );
    }
    #[test]
    fn forged_unrelated_pid_is_rejected_despite_a_real_unrelated_listener() {
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let leader = Leader::new();
        let anchor = Anchor::new(leader.0.id()).unwrap();
        let registry = crate::commands::servers::Registry::default();
        let owner = registry.owner("owned").unwrap();
        let cancel = AtomicBool::new(false);
        assert!(
            registry
                .adopt(
                    &owner,
                    &anchor,
                    &[std::process::id()],
                    &cancel,
                    Instant::now() + std::time::Duration::from_secs(1)
                )
                .is_err()
        );
        assert!(
            owner
                .ports(&cancel, Instant::now() + std::time::Duration::from_secs(1))
                .unwrap()
                .is_empty()
        );
        assert!(listener.local_addr().unwrap().port() > 0);
    }
    #[test]
    fn wrong_start_identity_and_reaped_proc_pin_cannot_follow_a_new_pid() {
        let mut own = Process::pin(std::process::id()).unwrap().unwrap();
        assert!(own.live().unwrap());
        own.id.start += 1;
        assert!(!own.live().unwrap());
        assert!(
            own.ports(
                &AtomicBool::new(false),
                Instant::now() + std::time::Duration::from_secs(1)
            )
            .is_err()
        );
        let mut leader = Leader::new();
        let process = Process::pin(leader.0.id()).unwrap().unwrap();
        leader.0.kill().unwrap();
        leader.0.wait().unwrap();
        assert!(!process.live().unwrap());
        assert!(
            process
                .ports(
                    &AtomicBool::new(false),
                    Instant::now() + std::time::Duration::from_secs(1)
                )
                .is_err()
        );
    }
    #[test]
    fn namespace_rows_are_resolved_only_for_verified_owned_socket_inodes() {
        let owned = BTreeSet::from([77]);
        let row = |inode, state, port| {
            format!("0: 0100007F:{port} 00000000:0000 {state} 0:0 0:0 0 1000 0 {inode} 1")
        };
        assert_eq!(listener(&row(77, "0A", "ABCD"), &owned), Some(0xABCD));
        assert_eq!(listener(&row(78, "0A", "ABCD"), &owned), None);
        assert_eq!(listener(&row(77, "01", "ABCD"), &owned), None);
        assert_eq!(listener(&row(77, "0A", "0000"), &owned), None);
        assert_eq!(listener("broken", &owned), None);
    }
    #[test]
    fn stat_identity_ignores_arbitrary_process_name_bytes_and_rejects_truncation() {
        let tail = " S 1 42 42 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 999";
        let mut stat = b"42 (name )\xff\ninside)".to_vec();
        stat.extend_from_slice(tail.as_bytes());
        let got = identity(&stat).unwrap();
        assert_eq!(
            (got.pid, got.parent, got.group, got.session, got.start),
            (42, 1, 42, 42, 999)
        );
        assert!(identity(b"42 (broken) S 1").is_err());
    }
}
