//! The original Settings Antigravity account-card policy. Credentials stay in agy.
use crate::js_value::{string, truthy};
use serde_json::{Value, json};

pub const CLI_URL: &str = "https://antigravity.google/download";
pub fn text(value: &Value) -> String {
    string(value)
}
pub fn problem(info: &Value) -> Value {
    match info["code"].as_str() {
        Some("antigravity_cli_missing") => json!({"key":"error.antigravity.cli"}),
        Some("antigravity_not_logged_in") => json!({"key":"error.antigravity.login"}),
        _ => info
            .get("message")
            .filter(|value| truthy(value))
            .cloned()
            .unwrap_or_else(|| json!({"key":"error.antigravity.login"})),
    }
}
pub fn apply(
    info: &Value,
    was: bool,
    enabled: bool,
    show_error: bool,
    catalog_empty: bool,
) -> Value {
    let connected = truthy(&info["connected"]);
    json!({"connected":connected,
        "tier":info.get("tier").filter(|value|truthy(value)).cloned().unwrap_or(Value::Null),
        "status":if connected{json!("")}else if show_error||enabled{problem(info)}else{Value::Null},
        "refresh":connected&&catalog_empty,"changed":connected!=was})
}
pub fn presentation(account: &Value) -> Value {
    let connected = truthy(&account["connected"]);
    let waiting = truthy(&account["waiting"]);
    let who = if waiting {
        json!({"key":"settings.antigravity.waiting"})
    } else if connected {
        json!({"key":"settings.antigravity.connected","suffix":
            if truthy(&account["tier"]["name"]){format!(" · {}",string(&account["tier"]["name"]))}else{String::new()}})
    } else {
        json!("")
    };
    json!({"state":if waiting{"waiting"}else if connected{"connected"}else{"idle"},"who":who})
}
pub fn load_enabled(store: &crate::store::Store, legacy: bool) -> anyhow::Result<bool> {
    let Some(value) = store.read("native-antigravity")? else {
        return Ok(legacy);
    };
    anyhow::ensure!(
        value.is_object(),
        "Antigravity account settings are not an object; the file was preserved."
    );
    Ok(value["enabled"] == true)
}
pub fn save_enabled(store: &crate::store::Store, enabled: bool) -> anyhow::Result<()> {
    store.update("native-antigravity", |before| {
        let mut value = before.unwrap_or_else(|| json!({}));
        let map = value.as_object_mut().ok_or_else(|| {
            anyhow::anyhow!(
                "Antigravity account settings are not an object; the file was preserved."
            )
        })?;
        map.insert("enabled".into(), json!(enabled));
        Ok(value)
    })?;
    Ok(())
}
