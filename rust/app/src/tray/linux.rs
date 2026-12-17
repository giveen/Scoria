//! StatusNotifierItem and DBusMenu wire implementation, compatible with KDE/AppIndicator hosts.
use super::{Shared, State};
use anyhow::{Context, Result};
use std::{
    collections::HashMap,
    sync::{
        Arc, Mutex,
        atomic::{AtomicU64, Ordering},
    },
    time::Duration,
};
use zbus::{
    blocking::{Connection, Proxy, connection::Builder},
    zvariant::{OwnedObjectPath, OwnedValue, Value},
};

const ITEM_PATH: &str = "/StatusNotifierItem";
const MENU_PATH: &str = "/MenuBar";
type Pixmap = (i32, i32, Vec<u8>);
type Properties = HashMap<String, OwnedValue>;
type Layout = (i32, Properties, Vec<OwnedValue>);
static SERIAL: AtomicU64 = AtomicU64::new(1);

#[derive(Clone)]
struct Item {
    shared: Arc<Mutex<Shared>>,
    pixmap: Vec<Pixmap>,
}
macro_rules! item_interface {
    ($name:ident, $interface:literal) => {
        struct $name(Item);
        #[zbus::interface(name = $interface)]
        impl $name {
            fn activate(&self, _x: i32, _y: i32) {
                self.0.shared.lock().unwrap().event(1);
            }
            fn secondary_activate(&self, _x: i32, _y: i32) {
                self.0.shared.lock().unwrap().event(2);
            }
            fn context_menu(&self, _x: i32, _y: i32) {}
            fn scroll(&self, _delta: i32, _orientation: &str) {}
            #[zbus(property)]
            fn category(&self) -> &str {
                "ApplicationStatus"
            }
            #[zbus(property)]
            fn id(&self) -> &str {
                "scoria"
            }
            #[zbus(property)]
            fn title(&self) -> &str {
                "Scoria"
            }
            #[zbus(property)]
            fn status(&self) -> &str {
                "Active"
            }
            #[zbus(property)]
            fn window_id(&self) -> u32 {
                0
            }
            #[zbus(property)]
            fn icon_name(&self) -> &str {
                "scoria"
            }
            #[zbus(property)]
            fn icon_pixmap(&self) -> Vec<Pixmap> {
                self.0.pixmap.clone()
            }
            #[zbus(property)]
            fn overlay_icon_name(&self) -> &str {
                ""
            }
            #[zbus(property)]
            fn overlay_icon_pixmap(&self) -> Vec<Pixmap> {
                Vec::new()
            }
            #[zbus(property)]
            fn attention_icon_name(&self) -> &str {
                ""
            }
            #[zbus(property)]
            fn attention_icon_pixmap(&self) -> Vec<Pixmap> {
                Vec::new()
            }
            #[zbus(property)]
            fn attention_movie_name(&self) -> &str {
                ""
            }
            #[zbus(property)]
            fn tool_tip(&self) -> (String, Vec<Pixmap>, String, String) {
                (
                    "scoria".into(),
                    self.0.pixmap.clone(),
                    "Scoria".into(),
                    String::new(),
                )
            }
            #[zbus(property)]
            fn item_is_menu(&self) -> bool {
                false
            }
            #[zbus(property)]
            fn menu(&self) -> OwnedObjectPath {
                OwnedObjectPath::try_from(MENU_PATH).unwrap()
            }
        }
    };
}
item_interface!(KdeItem, "org.kde.StatusNotifierItem");
item_interface!(FreedesktopItem, "org.freedesktop.StatusNotifierItem");

struct Menu(Arc<Mutex<Shared>>);
fn string(value: &str) -> OwnedValue {
    Value::from(value).try_to_owned().unwrap()
}
fn properties(shared: &Shared, id: i32, requested: &[String]) -> Properties {
    let mut props = Properties::new();
    if id == 3 {
        props.insert("type".into(), string("separator"));
    } else if (1..=4).contains(&id) {
        let label = match id {
            1 => &shared.labels.open,
            2 => &shared.labels.quick,
            _ => &shared.labels.quit,
        };
        props.insert("label".into(), string(label));
        props.insert(
            "enabled".into(),
            OwnedValue::from(id != 2 || shared.quick_available),
        );
        props.insert(
            "visible".into(),
            OwnedValue::from(id != 2 || shared.quick_available),
        );
    } else if id == 0 {
        props.insert("children-display".into(), string("submenu"));
    }
    if !requested.is_empty() {
        props.retain(|key, _| requested.contains(key));
    }
    props
}
#[zbus::interface(name = "com.canonical.dbusmenu")]
impl Menu {
    fn get_layout(
        &self,
        parent_id: i32,
        recursion_depth: i32,
        property_names: Vec<String>,
    ) -> (u32, Layout) {
        let shared = self.0.lock().unwrap();
        let children = if parent_id == 0 && recursion_depth != 0 {
            (1..=4)
                .map(|id| {
                    Value::new((
                        id,
                        properties(&shared, id, &property_names),
                        Vec::<OwnedValue>::new(),
                    ))
                    .try_to_owned()
                    .unwrap()
                })
                .collect()
        } else {
            Vec::new()
        };
        (
            shared.revision,
            (
                parent_id,
                properties(&shared, parent_id, &property_names),
                children,
            ),
        )
    }
    fn get_group_properties(
        &self,
        ids: Vec<i32>,
        property_names: Vec<String>,
    ) -> Vec<(i32, Properties)> {
        let shared = self.0.lock().unwrap();
        ids.into_iter()
            .filter(|id| (0..=4).contains(id))
            .map(|id| (id, properties(&shared, id, &property_names)))
            .collect()
    }
    fn get_property(&self, id: i32, name: &str) -> zbus::fdo::Result<OwnedValue> {
        properties(&self.0.lock().unwrap(), id, &[])
            .remove(name)
            .ok_or_else(|| {
                zbus::fdo::Error::InvalidArgs(format!("Unknown menu property {id}/{name}"))
            })
    }
    fn event(&self, id: i32, event_id: &str, _data: OwnedValue, _timestamp: u32) {
        if event_id == "clicked" {
            self.0.lock().unwrap().event(id);
        }
    }
    fn event_group(&self, events: Vec<(i32, String, OwnedValue, u32)>) -> Vec<i32> {
        let shared = self.0.lock().unwrap();
        events
            .into_iter()
            .filter_map(|(id, event, _, _)| {
                if !(1..=4).contains(&id) || id == 3 {
                    Some(id)
                } else {
                    if event == "clicked" {
                        shared.event(id);
                    }
                    None
                }
            })
            .collect()
    }
    fn about_to_show(&self, _id: i32) -> bool {
        false
    }
    fn about_to_show_group(&self, ids: Vec<i32>) -> (Vec<i32>, Vec<i32>) {
        (
            Vec::new(),
            ids.into_iter().filter(|id| !(0..=4).contains(id)).collect(),
        )
    }
    #[zbus(property)]
    fn version(&self) -> u32 {
        4
    }
    #[zbus(property)]
    fn text_direction(&self) -> &str {
        "ltr"
    }
    #[zbus(property)]
    fn status(&self) -> &str {
        "normal"
    }
    #[zbus(property)]
    fn icon_theme_path(&self) -> Vec<String> {
        Vec::new()
    }
}

pub(crate) struct Driver {
    connection: Connection,
    shared: Arc<Mutex<Shared>>,
    name: String,
    watcher: Mutex<Option<String>>,
}
impl Drop for Driver {
    fn drop(&mut self) {
        // Close the shared transport explicitly; object-server dispatch may still hold connection clones.
        let _ = self.connection.clone().close();
    }
}
impl Driver {
    pub fn new(address: Option<&str>, shared: Arc<Mutex<Shared>>) -> Result<Self> {
        let name = format!(
            "org.kde.StatusNotifierItem-{}-{}",
            std::process::id(),
            SERIAL.fetch_add(1, Ordering::Relaxed)
        );
        let rgba = image::load_from_memory(include_bytes!("../../../../desktop/icon.png"))?
            .resize_exact(18, 18, image::imageops::FilterType::Lanczos3)
            .to_rgba8();
        let argb = rgba
            .pixels()
            .flat_map(|pixel| [pixel[3], pixel[0], pixel[1], pixel[2]])
            .collect();
        let item = Item {
            shared: shared.clone(),
            pixmap: vec![(18, 18, argb)],
        };
        let builder = match address {
            Some(address) => Builder::address(address)?,
            None => Builder::session()?,
        };
        let connection = builder
            .method_timeout(Duration::from_secs(2))
            .name(name.as_str())?
            .serve_at(ITEM_PATH, KdeItem(item.clone()))?
            .serve_at(ITEM_PATH, FreedesktopItem(item))?
            .serve_at(MENU_PATH, Menu(shared.clone()))?
            .build()?;
        let driver = Self {
            connection,
            shared,
            name,
            watcher: Mutex::new(None),
        };
        driver.reconcile();
        Ok(driver)
    }
    pub fn service_name(&self) -> &str {
        &self.name
    }
    pub fn menu_changed(&self, revision: u32) -> Result<()> {
        self.connection.emit_signal(
            None::<&str>,
            MENU_PATH,
            "com.canonical.dbusmenu",
            "LayoutUpdated",
            &(revision, 0_i32),
        )?;
        Ok(())
    }
    pub fn reconcile(&self) {
        let result = self.register();
        if result.is_err() {
            *self.watcher.lock().unwrap() = None;
        }
        let mut shared = self.shared.lock().unwrap();
        shared.state = match result {
            Ok(host_available) => State {
                registered: true,
                host_available,
                error: if host_available {
                    String::new()
                } else {
                    "No desktop tray host is available".into()
                },
            },
            Err(error) => State {
                error: format!("{error:#}"),
                ..State::default()
            },
        };
    }
    fn register(&self) -> Result<bool> {
        let bus = Proxy::new(
            &self.connection,
            "org.freedesktop.DBus",
            "/org/freedesktop/DBus",
            "org.freedesktop.DBus",
        )?;
        let mut selected = None;
        for name in [
            "org.kde.StatusNotifierWatcher",
            "org.freedesktop.StatusNotifierWatcher",
        ] {
            if let Ok(owner) = bus.call::<_, _, String>("GetNameOwner", &(name,)) {
                selected = Some((name, owner));
                break;
            }
        }
        let (name, owner) = selected.context("Desktop StatusNotifierWatcher is unavailable")?;
        let watcher = Proxy::new(&self.connection, name, "/StatusNotifierWatcher", name)?;
        let registered = self.watcher.lock().unwrap().clone();
        if registered.as_deref() != Some(owner.as_str()) {
            watcher.call::<_, _, ()>("RegisterStatusNotifierItem", &(self.name.as_str(),))?;
            *self.watcher.lock().unwrap() = Some(owner);
        }
        watcher
            .get_property("IsStatusNotifierHostRegistered")
            .context("Read desktop tray host availability")
    }
}
