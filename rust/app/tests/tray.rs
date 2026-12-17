#![cfg(target_os = "linux")]
use scoria::tray::{Event, Labels, Tray};
use std::{
    collections::HashMap,
    io::{BufRead, BufReader},
    process::{Child, Command, Stdio},
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering},
    },
    time::Duration,
};
use zbus::{
    blocking::{Connection, Proxy, connection::Builder},
    zvariant::{OwnedObjectPath, OwnedValue},
};

struct Bus {
    child: Child,
    address: String,
}
impl Bus {
    fn new() -> Self {
        let mut child = Command::new("dbus-daemon")
            .args(["--session", "--nofork", "--print-address=1"])
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .unwrap();
        let mut address = String::new();
        BufReader::new(child.stdout.take().unwrap())
            .read_line(&mut address)
            .unwrap();
        Self {
            child,
            address: address.trim().into(),
        }
    }
    fn connect(&self) -> Connection {
        Builder::address(self.address.as_str())
            .unwrap()
            .method_timeout(Duration::from_secs(2))
            .build()
            .unwrap()
    }
}
impl Drop for Bus {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}
#[derive(Default)]
struct Probe {
    names: Mutex<Vec<String>>,
    host: AtomicBool,
    refuse: AtomicBool,
}
struct Watcher(Arc<Probe>);
#[zbus::interface(name = "org.kde.StatusNotifierWatcher")]
impl Watcher {
    fn register_status_notifier_item(&self, name: String) -> zbus::fdo::Result<()> {
        if self.0.refuse.load(Ordering::SeqCst) {
            return Err(zbus::fdo::Error::Failed("registration refused".into()));
        }
        self.0.names.lock().unwrap().push(name);
        Ok(())
    }
    #[zbus(property)]
    fn is_status_notifier_host_registered(&self) -> bool {
        self.0.host.load(Ordering::SeqCst)
    }
}
fn watch(bus: &Bus, probe: &Arc<Probe>) -> Connection {
    Builder::address(bus.address.as_str())
        .unwrap()
        .name("org.kde.StatusNotifierWatcher")
        .unwrap()
        .serve_at("/StatusNotifierWatcher", Watcher(probe.clone()))
        .unwrap()
        .build()
        .unwrap()
}
type Properties = HashMap<String, OwnedValue>;
type Layout = (i32, Properties, Vec<OwnedValue>);

#[test]
fn tray_labels_match_all_original_desktop_dictionaries() {
    let source = include_str!("../../../desktop/lang.js");
    let pattern = regex::Regex::new(r"(?s)\n\s*(en|it|fr|pt|ru|uk|zh): \{\s*'tray.open': '([^']*)', 'tray.quick': '([^']*)', 'tray.quit': '([^']*)'").unwrap();
    let mut count = 0;
    for matched in pattern.captures_iter(source) {
        let labels = Labels::for_locale(&matched[1]);
        assert_eq!(
            (
                labels.open.as_str(),
                labels.quick.as_str(),
                labels.quit.as_str()
            ),
            (&matched[2], &matched[3], &matched[4])
        );
        count += 1;
    }
    assert_eq!(count, 7);
    assert_eq!(Labels::for_locale("unknown"), Labels::default());
}

#[test]
fn native_tray_wire_contract_actions_localization_and_safe_quick_visibility() {
    let bus = Bus::new();
    let probe = Arc::new(Probe::default());
    probe.host.store(true, Ordering::SeqCst);
    let _host = watch(&bus, &probe);
    let tray = Tray::with_address(&bus.address, Labels::default(), false).unwrap();
    assert!(tray.state().registered && tray.state().host_available);
    assert_eq!(*probe.names.lock().unwrap(), [tray.service_name()]);
    let client = bus.connect();
    let item = Proxy::new(
        &client,
        tray.service_name(),
        "/StatusNotifierItem",
        "org.kde.StatusNotifierItem",
    )
    .unwrap();
    let standard = Proxy::new(
        &client,
        tray.service_name(),
        "/StatusNotifierItem",
        "org.freedesktop.StatusNotifierItem",
    )
    .unwrap();
    assert_eq!(item.get_property::<String>("Id").unwrap(), "scoria");
    assert_eq!(standard.get_property::<String>("Title").unwrap(), "Scoria");
    assert_eq!(item.get_property::<String>("Status").unwrap(), "Active");
    let path: OwnedObjectPath = item.get_property("Menu").unwrap();
    assert_eq!(path.as_str(), "/MenuBar");
    let icon: Vec<(i32, i32, Vec<u8>)> = item.get_property("IconPixmap").unwrap();
    assert_eq!(
        (icon[0].0, icon[0].1, icon[0].2.len()),
        (18, 18, 18 * 18 * 4)
    );
    assert!(icon[0].2.as_chunks::<4>().0.iter().any(|argb| argb[0] > 0));
    let menu = Proxy::new(
        &client,
        tray.service_name(),
        "/MenuBar",
        "com.canonical.dbusmenu",
    )
    .unwrap();
    let message = menu
        .call_method("GetLayout", &(0_i32, -1_i32, Vec::<String>::new()))
        .unwrap();
    assert_eq!(message.body().signature().to_string(), "(u(ia{sv}av))");
    let (revision, root): (u32, Layout) = message.body().deserialize().unwrap();
    assert_eq!(revision, 1);
    assert_eq!(root.0, 0);
    assert_eq!(root.2.len(), 4);
    let groups: Vec<(i32, Properties)> = menu
        .call(
            "GetGroupProperties",
            &(vec![-1_i32, 1, 2, 3, 4, 99], Vec::<String>::new()),
        )
        .unwrap();
    assert_eq!(groups.len(), 4);
    assert!(!bool::try_from(&groups[1].1["visible"]).unwrap());
    assert!(!bool::try_from(&groups[1].1["enabled"]).unwrap());
    assert_eq!(<&str>::try_from(&groups[2].1["type"]).unwrap(), "separator");
    menu.call::<_, _, ()>("Event", &(2_i32, "clicked", OwnedValue::from(0_i32), 0_u32))
        .unwrap();
    assert_eq!(tray.next_event(), None);
    item.call::<_, _, ()>("Activate", &(10_i32, 20_i32))
        .unwrap();
    assert_eq!(tray.next_event(), Some(Event::OpenMain));
    tray.update(
        Labels {
            open: "Apri Scoria".into(),
            quick: "Chat rapida".into(),
            quit: "Esci".into(),
        },
        true,
    )
    .unwrap();
    let label: OwnedValue = menu.call("GetProperty", &(2_i32, "label")).unwrap();
    assert_eq!(<&str>::try_from(&label).unwrap(), "Chat rapida");
    let _: (u32, Layout) = menu
        .call("GetLayout", &(0_i32, 0_i32, vec!["label"]))
        .unwrap();
    menu.call::<_, _, ()>("Event", &(2_i32, "clicked", OwnedValue::from(0_i32), 0_u32))
        .unwrap();
    assert_eq!(tray.next_event(), Some(Event::OpenQuick));
    menu.call::<_, _, ()>("Event", &(1_i32, "hovered", OwnedValue::from(0_i32), 0_u32))
        .unwrap();
    assert_eq!(tray.next_event(), None);
    let invalid: Vec<i32> = menu
        .call(
            "EventGroup",
            &(vec![
                (4_i32, "clicked", OwnedValue::from(0_i32), 0_u32),
                (99, "clicked", OwnedValue::from(0_i32), 0),
            ],),
        )
        .unwrap();
    assert_eq!(invalid, vec![99]);
    assert_eq!(tray.next_event(), Some(Event::Quit));
    assert!(
        menu.call::<_, _, OwnedValue>("GetProperty", &(99_i32, "label"))
            .is_err()
    );
    let name = tray.service_name().to_owned();
    drop(item);
    drop(standard);
    drop(menu);
    drop(tray);
    let daemon = Proxy::new(
        &client,
        "org.freedesktop.DBus",
        "/org/freedesktop/DBus",
        "org.freedesktop.DBus",
    )
    .unwrap();
    let until = std::time::Instant::now() + Duration::from_secs(3);
    loop {
        let owned: bool = daemon.call("NameHasOwner", &(name.as_str(),)).unwrap();
        if !owned {
            break;
        }
        assert!(
            std::time::Instant::now() < until,
            "Dropping the tray must remove its item from the bus"
        );
        std::thread::sleep(Duration::from_millis(20));
    }
}

#[test]
fn tray_readiness_tracks_host_absence_refusal_and_watcher_restart() {
    let bus = Bus::new();
    let tray = Tray::with_address(&bus.address, Labels::default(), false).unwrap();
    assert!(!tray.state().registered);
    assert!(!tray.state().host_available);
    assert!(!tray.state().error.is_empty());
    let probe = Arc::new(Probe::default());
    probe.refuse.store(true, Ordering::SeqCst);
    let host = watch(&bus, &probe);
    assert!(tray.reconcile().error.contains("registration refused"));
    probe.refuse.store(false, Ordering::SeqCst);
    assert!(tray.reconcile().registered);
    assert!(!tray.state().host_available);
    probe.host.store(true, Ordering::SeqCst);
    assert!(tray.reconcile().host_available);
    assert_eq!(
        probe.names.lock().unwrap().len(),
        1,
        "Reconciliation must not duplicate a registration to the same watcher"
    );
    host.close().unwrap();
    assert!(!tray.reconcile().registered);
    let replacement = Arc::new(Probe::default());
    replacement.host.store(true, Ordering::SeqCst);
    let _host = watch(&bus, &replacement);
    assert!(tray.reconcile().host_available);
    assert_eq!(
        replacement.names.lock().unwrap().as_slice(),
        [tray.service_name()]
    );
}
