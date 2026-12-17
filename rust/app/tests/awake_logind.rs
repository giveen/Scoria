#![cfg(target_os = "linux")]
#[path = "support/logind.rs"]
mod logind;
use scoria::{
    awake::{Awake, linux::Logind},
    store::Store,
};
use std::{
    io::{BufRead, BufReader},
    process::{Child, Command, Stdio},
    sync::atomic::Ordering,
    time::{Duration, Instant},
};
use zbus::blocking::connection::Builder;

struct Bus(Child);
impl Drop for Bus {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}
fn wait(mut check: impl FnMut() -> bool) {
    let until = Instant::now() + Duration::from_secs(3);
    while !check() {
        assert!(
            Instant::now() < until,
            "Private D-Bus descriptor state did not settle"
        );
        std::thread::sleep(Duration::from_millis(20));
    }
}

#[test]
fn actual_logind_wire_contract_and_descriptor_release_refusal_and_revocation() {
    let mut bus = Bus(Command::new("dbus-daemon")
        .args(["--session", "--nofork", "--print-address=1"])
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .unwrap());
    let mut address = String::new();
    BufReader::new(bus.0.stdout.take().unwrap())
        .read_line(&mut address)
        .unwrap();
    let address = address.trim();
    let (_server, probe) = logind::serve(address).unwrap();
    let client = Builder::address(address)
        .unwrap()
        .method_timeout(Duration::from_secs(2))
        .build()
        .unwrap();
    let root = std::env::temp_dir().join(format!("scoria-logind-{}", uuid::Uuid::new_v4()));
    let service = Awake::with_backend(
        Store::new(root.clone()),
        Box::new(Logind::with_connection(client)),
    )
    .unwrap();
    assert!(service.reconcile(true).unwrap().active);
    assert_eq!(
        probe.snapshot()["events"][0],
        serde_json::json!({"what":"sleep:idle:handle-lid-switch","who":"Scoria","why":"Routines are on","mode":"block"})
    );
    assert_eq!(probe.snapshot()["active"], 1);
    service.set(None, Some(false)).unwrap();
    assert!(service.reconcile(true).unwrap().active);
    wait(|| probe.snapshot()["active"] == 1);
    assert_eq!(probe.snapshot()["events"][1]["what"], "sleep:idle");
    service.reconcile(false).unwrap();
    wait(|| probe.snapshot()["active"] == 0);
    probe.refused.store(true, Ordering::SeqCst);
    let state = service.reconcile(true).unwrap();
    assert!(!state.active);
    assert!(state.error.contains("refused"));
    let calls = probe.snapshot()["events"].as_array().unwrap().len();
    service.reconcile(true).unwrap();
    assert_eq!(probe.snapshot()["events"].as_array().unwrap().len(), calls);
    probe.refused.store(false, Ordering::SeqCst);
    service.reconcile(false).unwrap();
    assert!(service.reconcile(true).unwrap().active);
    probe.revoke();
    assert!(!service.reconcile(true).unwrap().active);
    service.reconcile(false).unwrap();
    assert!(service.reconcile(true).unwrap().active);
    drop(service);
    wait(|| probe.snapshot()["active"] == 0);
    let _ = std::fs::remove_dir_all(root);
}
