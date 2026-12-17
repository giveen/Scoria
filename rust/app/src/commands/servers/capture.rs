//! Private inherited Unix socket metadata channel; stdout/stderr stay untouched.
use super::*;
use std::os::fd::AsRawFd;
pub(in crate::commands) struct Capture {
    pub owner: Owner,
    pub before: std::collections::BTreeSet<u16>,
    reader: Option<std::os::unix::net::UnixStream>,
    writer: Option<std::os::unix::net::UnixStream>,
    ending: String,
    bytes: Vec<u8>,
    exceeded: bool,
}
impl Capture {
    pub fn new(owner: Owner, cancel: &AtomicBool, deadline: Instant) -> Result<Self> {
        let before = owner.ports(cancel, deadline)?.into_iter().collect();
        let (reader, writer) = std::os::unix::net::UnixStream::pair()?;
        reader.set_nonblocking(true)?;
        Ok(Self {
            owner,
            before,
            reader: Some(reader),
            writer: Some(writer),
            ending: format!("SCORIA_CHILDREN_END_{}", uuid::Uuid::new_v4().simple()),
            bytes: vec![],
            exceeded: false,
        })
    }
    pub fn fd(&self) -> i32 {
        self.writer
            .as_ref()
            .expect("owned command channel")
            .as_raw_fd()
    }
    pub fn script(&self, body: &str) -> String {
        let status = format!("__scoria_status_{}", uuid::Uuid::new_v4().simple());
        format!(
            "{body}\n{status}=$?\nbuiltin jobs -p >&{}\nbuiltin printf '\\n{}\\n' >&{}\nexit \"${{{status}}}\"\n",
            self.fd(),
            self.ending,
            self.fd()
        )
    }
    pub fn spawned(&mut self) -> Result<tokio::net::UnixStream> {
        self.writer.take();
        Ok(tokio::net::UnixStream::from_std(
            self.reader.take().expect("owned command reader"),
        )?)
    }
    pub fn add(&mut self, bytes: &[u8]) {
        let left = 4096usize.saturating_sub(self.bytes.len());
        self.bytes
            .extend_from_slice(&bytes[..bytes.len().min(left)]);
        self.exceeded |= bytes.len() > left;
    }
    pub fn pids(&self) -> Result<Vec<u32>> {
        ensure!(
            !self.exceeded,
            "Background process metadata exceeds its budget"
        );
        let text = std::str::from_utf8(&self.bytes)?;
        let mut lines = text
            .lines()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .collect::<Vec<_>>();
        ensure!(
            lines.pop() == Some(self.ending.as_str()),
            "Background ownership channel has no final frame"
        );
        ensure!(
            lines.len() <= 256,
            "Command reported too many background processes"
        );
        let mut pids = std::collections::BTreeSet::new();
        for line in lines {
            ensure!(
                line.bytes().all(|c| c.is_ascii_digit()),
                "Background process metadata is malformed"
            );
            let pid = line.parse::<u32>()?;
            ensure!(pid > 1, "Background process ID is invalid");
            pids.insert(pid);
        }
        Ok(pids.into_iter().collect())
    }
}
