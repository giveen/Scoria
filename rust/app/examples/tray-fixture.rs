//! Private StatusNotifierWatcher for the physical native tray smoke. Never attach this to the host bus.
#[cfg(target_os = "linux")]
mod linux {
    use serde_json::{Value, json};
    use std::{
        collections::HashMap,
        sync::{
            Arc, Mutex,
            atomic::{AtomicBool, Ordering},
        },
        time::Duration,
    };
    use zbus::{
        blocking::{Connection, Proxy, connection::Builder},
        zvariant::OwnedValue,
    };

    #[derive(Default)]
    struct Probe {
        names: Mutex<Vec<String>>,
        host: AtomicBool,
    }
    struct Watcher(Arc<Probe>);
    #[zbus::interface(name = "org.kde.StatusNotifierWatcher")]
    impl Watcher {
        fn register_status_notifier_item(&self, name: String) {
            self.0.names.lock().unwrap().push(name);
        }
        #[zbus(property)]
        fn is_status_notifier_host_registered(&self) -> bool {
            self.0.host.load(Ordering::SeqCst)
        }
    }
    pub fn run() -> anyhow::Result<()> {
        let args: Vec<_> = std::env::args().collect();
        anyhow::ensure!(
            args.len() == 4,
            "usage: tray-fixture PRIVATE_BUS_ADDRESS STATE_FILE CONTROL_FILE"
        );
        let probe = Arc::new(Probe::default());
        probe.host.store(true, Ordering::SeqCst);
        let _host = Builder::address(args[1].as_str())?
            .name("org.kde.StatusNotifierWatcher")?
            .serve_at("/StatusNotifierWatcher", Watcher(probe.clone()))?
            .build()?;
        let client = Builder::address(args[1].as_str())?
            .method_timeout(Duration::from_secs(2))
            .build()?;
        let daemon = Proxy::new(
            &client,
            "org.freedesktop.DBus",
            "/org/freedesktop/DBus",
            "org.freedesktop.DBus",
        )?;
        let mut handled = 0_u64;
        let mut actions = Vec::new();
        loop {
            let names = probe.names.lock().unwrap().clone();
            let current = names
                .iter()
                .rev()
                .find(|name| {
                    daemon
                        .call::<_, _, bool>("NameHasOwner", &(name.as_str(),))
                        .unwrap_or(false)
                })
                .cloned();
            let mut menu = Value::Null;
            if let Some(name) = &current {
                let proxy =
                    Proxy::new(&client, name.as_str(), "/MenuBar", "com.canonical.dbusmenu")?;
                let values: Vec<(i32, HashMap<String, OwnedValue>)> = proxy.call(
                    "GetGroupProperties",
                    &(vec![1_i32, 2, 3, 4], Vec::<String>::new()),
                )?;
                menu = json!(values.into_iter().map(|(id, props)| json!({"id":id,"label":props.get("label").and_then(|p|<&str>::try_from(p).ok()),"visible":props.get("visible").and_then(|p|bool::try_from(p).ok())})).collect::<Vec<_>>());
            }
            if let Ok(control) = std::fs::read(&args[3]).and_then(|bytes| {
                serde_json::from_slice::<Value>(&bytes).map_err(std::io::Error::other)
            }) {
                let sequence = control["sequence"].as_u64().unwrap_or(0);
                if sequence > handled {
                    handled = sequence;
                    if let Some(host) = control["host"].as_bool() {
                        probe.host.store(host, Ordering::SeqCst);
                    }
                    let action = control["action"].as_str().unwrap_or("");
                    let result = if action.is_empty() {
                        Ok(())
                    } else if let Some(name) = &current {
                        invoke(&client, name, action)
                    } else {
                        Err(anyhow::anyhow!("No item is registered"))
                    };
                    actions.push(json!({"sequence":sequence,"action":action,"error":result.err().map(|error|error.to_string())}));
                }
            }
            let body = json!({"names":names,"current":current,"menu":menu,"host":probe.host.load(Ordering::SeqCst),"actions":actions});
            let temporary = format!("{}.next", args[2]);
            std::fs::write(&temporary, serde_json::to_vec_pretty(&body)?)?;
            std::fs::rename(&temporary, &args[2])?;
            std::thread::sleep(Duration::from_millis(100));
        }
    }
    fn invoke(client: &Connection, name: &str, action: &str) -> anyhow::Result<()> {
        match action {
            "open" => {
                Proxy::new(
                    client,
                    name,
                    "/StatusNotifierItem",
                    "org.kde.StatusNotifierItem",
                )?
                .call::<_, _, ()>("Activate", &(0_i32, 0_i32))?;
            }
            "quit" | "quick" => {
                Proxy::new(client, name, "/MenuBar", "com.canonical.dbusmenu")?.call::<_, _, ()>(
                    "Event",
                    &(
                        if action == "quit" { 4_i32 } else { 2 },
                        "clicked",
                        OwnedValue::from(0_i32),
                        0_u32,
                    ),
                )?;
            }
            _ => anyhow::bail!("Unknown fixture action"),
        }
        Ok(())
    }
}
#[cfg(target_os = "linux")]
fn main() -> anyhow::Result<()> {
    linux::run()
}
#[cfg(not(target_os = "linux"))]
fn main() {
    eprintln!("The isolated StatusNotifierWatcher fixture is only available on Linux");
}
