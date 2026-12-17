//! Private D-Bus logind fixture; never calls the real system service.
use serde_json::{Value, json};
use std::{
    io::Read,
    os::unix::net::UnixStream,
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering},
    },
};
use zbus::{
    blocking::{Connection, connection::Builder},
    zvariant::OwnedFd,
};

#[derive(Default)]
pub struct Probe {
    events: Mutex<Vec<Value>>,
    peers: Mutex<Vec<UnixStream>>,
    pub refused: AtomicBool,
}
impl Probe {
    pub fn snapshot(&self) -> Value {
        let mut peers = self.peers.lock().unwrap();
        peers.retain_mut(|peer| match peer.read(&mut [0u8; 1]) {
            Ok(0) => false,
            Err(error) if error.kind() == std::io::ErrorKind::WouldBlock => true,
            _ => false,
        });
        json!({"events":*self.events.lock().unwrap(),"active":peers.len()})
    }
    #[allow(dead_code)]
    pub fn revoke(&self) {
        self.peers.lock().unwrap().clear();
    }
}
struct Login(Arc<Probe>);
#[zbus::interface(name = "org.freedesktop.login1.Manager")]
impl Login {
    fn inhibit(&self, what: &str, who: &str, why: &str, mode: &str) -> zbus::fdo::Result<OwnedFd> {
        self.0
            .events
            .lock()
            .unwrap()
            .push(json!({"what":what,"who":who,"why":why,"mode":mode}));
        if self.0.refused.load(Ordering::SeqCst) {
            return Err(zbus::fdo::Error::AccessDenied(
                "Fixture authorization refused".into(),
            ));
        }
        let (peer, lease) =
            UnixStream::pair().map_err(|error| zbus::fdo::Error::Failed(error.to_string()))?;
        peer.set_nonblocking(true)
            .map_err(|error| zbus::fdo::Error::Failed(error.to_string()))?;
        self.0.peers.lock().unwrap().push(peer);
        Ok(OwnedFd::from(std::os::fd::OwnedFd::from(lease)))
    }
}
pub fn serve(address: &str) -> anyhow::Result<(Connection, Arc<Probe>)> {
    let probe = Arc::new(Probe::default());
    let connection = Builder::address(address)?
        .name("org.freedesktop.login1")?
        .serve_at("/org/freedesktop/login1", Login(probe.clone()))?
        .build()?;
    Ok((connection, probe))
}
