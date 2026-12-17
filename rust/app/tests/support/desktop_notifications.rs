//! Freedesktop notification server and launcher badge observer on a private session bus.
use serde_json::{Value, json};
use std::{
    collections::HashMap,
    sync::{Arc, Mutex},
};
use zbus::{
    blocking::{Connection, MessageIterator, connection::Builder},
    zvariant::OwnedValue,
};

#[derive(Default)]
pub struct Probe {
    notes: Mutex<Vec<Value>>,
    badges: Mutex<Vec<Value>>,
}
impl Probe {
    pub fn snapshot(&self) -> Value {
        json!({"notes":*self.notes.lock().unwrap(),"badges":*self.badges.lock().unwrap()})
    }
}
struct Desktop(Arc<Probe>);
#[zbus::interface(name = "org.freedesktop.Notifications")]
impl Desktop {
    fn get_capabilities(&self) -> Vec<&str> {
        vec!["actions", "body", "body-markup"]
    }
    fn get_server_information(&self) -> (&str, &str, &str, &str) {
        ("Scoria private fixture", "Scoria", "1", "1.2")
    }
    #[allow(clippy::too_many_arguments)]
    fn notify(
        &self,
        app_name: &str,
        replaces_id: u32,
        app_icon: &str,
        summary: &str,
        body: &str,
        actions: Vec<String>,
        hints: HashMap<String, OwnedValue>,
        expire_timeout: i32,
    ) -> u32 {
        let mut notes = self.0.notes.lock().unwrap();
        let id = notes.len() as u32 + 1;
        let silent = hints
            .get("suppress-sound")
            .and_then(|value| bool::try_from(value).ok())
            .unwrap_or(false);
        notes.push(json!({"id":id,"app_name":app_name,"replaces_id":replaces_id,"app_icon":app_icon,"summary":summary,"body":body,"actions":actions,"suppress_sound":silent,"timeout":expire_timeout}));
        id
    }
    fn close_notification(&self, _id: u32) {}
}
pub fn serve(address: &str) -> anyhow::Result<(Connection, Arc<Probe>)> {
    let probe = Arc::new(Probe::default());
    let connection = Builder::address(address)?
        .name("org.freedesktop.Notifications")?
        .serve_at("/org/freedesktop/Notifications", Desktop(probe.clone()))?
        .build()?;
    let rule = zbus::MatchRule::builder()
        .msg_type(zbus::message::Type::Signal)
        .interface("com.canonical.Unity.LauncherEntry")?
        .member("Update")?
        .build();
    let messages = MessageIterator::for_match_rule(rule, &connection, Some(32))?;
    let badges = probe.clone();
    std::thread::spawn(move || {
        for message in messages.flatten() {
            if let Ok((uri, values)) = message
                .body()
                .deserialize::<(String, HashMap<String, OwnedValue>)>()
            {
                badges.badges.lock().unwrap().push(json!({"uri":uri,"count":values.get("count").and_then(|value|i64::try_from(value).ok()),"visible":values.get("count-visible").and_then(|value|bool::try_from(value).ok())}));
            }
        }
    });
    Ok((connection, probe))
}
