//! One native writer per profile. The OS lock survives crashes without stale PID guesses.
use anyhow::{Context, Result, bail};
use serde::{Deserialize, Serialize};
use std::{
    fs::{self, File, OpenOptions, TryLockError},
    io::{Read, Write},
    net::{Ipv4Addr, SocketAddr, TcpListener, TcpStream},
    path::{Path, PathBuf},
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    thread::{self, JoinHandle},
    time::{Duration, Instant},
};

const IO_TIMEOUT: Duration = Duration::from_millis(300);
#[derive(Serialize, Deserialize)]
struct Endpoint {
    port: u16,
    token: String,
}
pub enum Launch {
    Primary(Instance),
    Activated,
}
pub struct Instance {
    // Never unlink this file: another launcher may already hold its inode open.
    _lock: File,
    endpoint: PathBuf,
    address: SocketAddr,
    stop: Arc<AtomicBool>,
    activation: Arc<AtomicBool>,
    worker: Option<JoinHandle<()>>,
}
impl Instance {
    pub fn acquire(profile: &Path) -> Result<Launch> {
        fs::create_dir_all(profile)?;
        let lock_path = profile.join(".native-instance.lock");
        if fs::symlink_metadata(&lock_path).is_ok_and(|m| !m.file_type().is_file()) {
            bail!("Native instance lock is not a regular file");
        }
        let mut options = OpenOptions::new();
        options.read(true).write(true).create(true).truncate(false);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            options.mode(0o600).custom_flags(nix::libc::O_NOFOLLOW);
        }
        let lock = options
            .open(lock_path)
            .context("Open native profile lock")?;
        let endpoint = profile.join(".native-instance.json");
        let until = Instant::now() + Duration::from_secs(5);
        loop {
            match lock.try_lock() {
                Ok(()) => return Self::start(lock, endpoint).map(Launch::Primary),
                Err(TryLockError::WouldBlock) => {}
                Err(TryLockError::Error(error)) => {
                    return Err(error).context("Lock native profile");
                }
            }
            if activate(&endpoint).is_ok() {
                return Ok(Launch::Activated);
            }
            if Instant::now() >= until {
                bail!("Scoria already owns this profile but did not respond to activation");
            }
            thread::sleep(Duration::from_millis(25));
        }
    }
    fn start(lock: File, endpoint: PathBuf) -> Result<Self> {
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0))
            .context("Listen for native app activation")?;
        let address = listener.local_addr()?;
        let token = uuid::Uuid::new_v4().simple().to_string();
        let stop = Arc::new(AtomicBool::new(false));
        let activation = Arc::new(AtomicBool::new(false));
        let mut instance = Self {
            _lock: lock,
            endpoint,
            address,
            stop: stop.clone(),
            activation: activation.clone(),
            worker: None,
        };
        let expected = token.clone();
        instance.worker = Some(
            thread::Builder::new()
                .name("scoria-activation".into())
                .spawn(move || {
                    for connection in listener.incoming() {
                        if stop.load(Ordering::Acquire) {
                            break;
                        }
                        let Ok(mut stream) = connection else {
                            break;
                        };
                        if stream.set_read_timeout(Some(IO_TIMEOUT)).is_err()
                            || stream.set_write_timeout(Some(IO_TIMEOUT)).is_err()
                        {
                            continue;
                        }
                        let mut supplied = [0; 32];
                        if stream.read_exact(&mut supplied).is_ok()
                            && supplied == expected.as_bytes()
                        {
                            activation.store(true, Ordering::Release);
                            let _ = stream.write_all(b"OK");
                        }
                    }
                })
                .context("Start native activation listener")?,
        );
        // The lock belongs to us; discard only its stale endpoint, never follow a link.
        match fs::remove_file(&instance.endpoint) {
            Ok(()) => {}
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
            Err(error) => return Err(error).context("Remove stale native activation endpoint"),
        }
        let mut options = OpenOptions::new();
        options.write(true).create_new(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            options.mode(0o600);
        }
        let mut file = options
            .open(&instance.endpoint)
            .context("Publish native activation endpoint")?;
        file.write_all(&serde_json::to_vec(&Endpoint {
            port: address.port(),
            token,
        })?)?;
        file.sync_all()?;
        Ok(instance)
    }
    pub fn activation(&self) -> Arc<AtomicBool> {
        self.activation.clone()
    }
}
impl Drop for Instance {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Release);
        let _ = TcpStream::connect_timeout(&self.address, IO_TIMEOUT);
        if let Some(worker) = self.worker.take() {
            let _ = worker.join();
        }
        let _ = fs::remove_file(&self.endpoint);
    }
}
fn activate(path: &Path) -> Result<()> {
    let mut bytes = Vec::new();
    File::open(path)?.take(1025).read_to_end(&mut bytes)?;
    if bytes.len() > 1024 {
        bail!("Invalid native activation endpoint");
    }
    let endpoint: Endpoint = serde_json::from_slice(&bytes)?;
    if endpoint.token.len() != 32 || !endpoint.token.bytes().all(|c| c.is_ascii_hexdigit()) {
        bail!("Invalid native activation token");
    }
    let address = SocketAddr::from((Ipv4Addr::LOCALHOST, endpoint.port));
    let mut stream = TcpStream::connect_timeout(&address, IO_TIMEOUT)?;
    stream.set_read_timeout(Some(IO_TIMEOUT))?;
    stream.set_write_timeout(Some(IO_TIMEOUT))?;
    stream.write_all(endpoint.token.as_bytes())?;
    let mut ack = [0; 2];
    stream.read_exact(&mut ack)?;
    if &ack != b"OK" {
        bail!("Native activation was not acknowledged");
    }
    Ok(())
}
