use anyhow::Result;
use scoria::{
    awake::{Awake, InhibitorBackend, InhibitorLease},
    store::Store,
};
use std::{
    fs,
    path::PathBuf,
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering},
    },
};

#[derive(Default)]
struct Probe {
    calls: Mutex<Vec<bool>>,
    drops: Mutex<usize>,
    fail: AtomicBool,
    alive: AtomicBool,
}
struct Backend(Arc<Probe>);
struct Lease(Arc<Probe>);
impl Drop for Lease {
    fn drop(&mut self) {
        *self.0.drops.lock().unwrap() += 1;
    }
}
impl InhibitorLease for Lease {
    fn alive(&self) -> Result<bool> {
        Ok(self.0.alive.load(Ordering::SeqCst))
    }
}
impl InhibitorBackend for Backend {
    fn acquire(&mut self, lid: bool) -> Result<Box<dyn InhibitorLease>> {
        self.0.calls.lock().unwrap().push(lid);
        if self.0.fail.load(Ordering::SeqCst) {
            anyhow::bail!("permission refused");
        }
        self.0.alive.store(true, Ordering::SeqCst);
        Ok(Box::new(Lease(self.0.clone())))
    }
}
struct Fixture {
    root: PathBuf,
    store: Store,
    probe: Arc<Probe>,
    service: Awake,
}
impl Fixture {
    fn new() -> Self {
        let root = std::env::temp_dir().join(format!("scoria-awake-{}", uuid::Uuid::new_v4()));
        fs::create_dir_all(&root).unwrap();
        let store = Store::new(root.clone());
        let probe = Arc::new(Probe::default());
        let service = Awake::with_backend(store.clone(), Box::new(Backend(probe.clone()))).unwrap();
        Self {
            root,
            store,
            probe,
            service,
        }
    }
}
impl Drop for Fixture {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.root);
    }
}

#[test]
fn holds_one_lease_only_while_routines_are_live_and_settings_allow_it() {
    let f = Fixture::new();
    assert!(!f.service.reconcile(false).unwrap().active);
    assert!(f.service.reconcile(true).unwrap().active);
    assert!(f.service.reconcile(true).unwrap().active);
    assert_eq!(f.probe.calls.lock().unwrap().len(), 1);
    f.service.set(Some(false), None).unwrap();
    let state = f.service.reconcile(true).unwrap();
    assert!(state.held && !state.active);
    assert_eq!(*f.probe.drops.lock().unwrap(), 1);
    f.service.set(Some(true), None).unwrap();
    assert!(f.service.reconcile(true).unwrap().active);
    assert!(!f.service.reconcile(false).unwrap().active);
    assert_eq!(*f.probe.drops.lock().unwrap(), 2);
}

#[test]
fn lid_changes_release_before_reacquiring_and_configuration_preserves_original_extra_fields() {
    let f = Fixture::new();
    f.store
        .write(
            "awake",
            &serde_json::json!({"on":true,"lid":true,"future":"retained"}),
        )
        .unwrap();
    f.service.reconcile(true).unwrap();
    f.service.set(None, Some(false)).unwrap();
    f.service.reconcile(true).unwrap();
    assert_eq!(*f.probe.calls.lock().unwrap(), vec![true, false]);
    assert_eq!(*f.probe.drops.lock().unwrap(), 1);
    let saved = f.store.read("awake").unwrap().unwrap();
    assert_eq!(saved["future"], "retained");
    assert_eq!(saved["lid"], false);
    assert!(f.root.join("awake.json").is_file());
}

#[test]
fn refused_or_revoked_leases_do_not_busy_retry_and_recover_when_routines_toggle() {
    let f = Fixture::new();
    f.probe.fail.store(true, Ordering::SeqCst);
    let state = f.service.reconcile(true).unwrap();
    assert!(!state.active);
    assert!(state.error.contains("permission refused"));
    f.service.reconcile(true).unwrap();
    assert_eq!(f.probe.calls.lock().unwrap().len(), 1);
    f.probe.fail.store(false, Ordering::SeqCst);
    f.service.reconcile(false).unwrap();
    assert!(f.service.reconcile(true).unwrap().active);
    f.probe.alive.store(false, Ordering::SeqCst);
    assert!(!f.service.reconcile(true).unwrap().active);
    f.service.reconcile(true).unwrap();
    assert_eq!(f.probe.calls.lock().unwrap().len(), 2);
    f.service.set(None, Some(false)).unwrap();
    assert!(f.service.reconcile(true).unwrap().active);
}

#[test]
fn a_lid_reselection_cycle_is_not_lost_when_background_reconciliation_is_coalesced() {
    let f = Fixture::new();
    f.service.reconcile(true).unwrap();
    f.service.set(None, Some(false)).unwrap();
    f.service.set(None, Some(true)).unwrap();
    assert!(f.service.reconcile(true).unwrap().active);
    assert_eq!(*f.probe.calls.lock().unwrap(), vec![true, true]);
    assert_eq!(*f.probe.drops.lock().unwrap(), 1);
}

#[test]
fn owner_drop_releases_lease_and_corrupt_settings_do_not_get_overwritten() {
    let f = Fixture::new();
    let second = Awake::with_backend(f.store.clone(), Box::new(Backend(f.probe.clone()))).unwrap();
    second.reconcile(true).unwrap();
    drop(second);
    assert_eq!(*f.probe.drops.lock().unwrap(), 1);
    fs::write(f.root.join("awake.json"), b"{broken").unwrap();
    assert!(f.service.set(Some(false), None).is_err());
    assert_eq!(fs::read(f.root.join("awake.json")).unwrap(), b"{broken");
}
