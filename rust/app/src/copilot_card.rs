//! Source Settings' Copilot account and token presentation policy.
use crate::js_value::{string, truthy};
use serde_json::{Value, json};
use std::collections::BTreeSet;
pub const CLI_URL: &str = "https://docs.github.com/copilot/how-tos/copilot-cli";
pub const TOKEN_URL: &str = "https://github.com/settings/personal-access-tokens/new";
pub const PLACEHOLDER: &str = "github_pat_…";
pub fn text(value: &Value) -> String {
    string(value)
}
pub fn load_enabled(store: &crate::store::Store, legacy: bool) -> anyhow::Result<bool> {
    let Some(value) = store.read("native-copilot")? else {
        return Ok(legacy);
    };
    anyhow::ensure!(
        value.is_object(),
        "Copilot account settings are not an object; the file was preserved."
    );
    Ok(value["enabled"] == true)
}
pub fn save_enabled(store: &crate::store::Store, enabled: bool) -> anyhow::Result<()> {
    store.update("native-copilot", |before| {
        let mut value = before.unwrap_or_else(|| json!({}));
        let map = value.as_object_mut().ok_or_else(|| {
            anyhow::anyhow!("Copilot account settings are not an object; the file was preserved.")
        })?;
        map.insert("enabled".into(), json!(enabled));
        Ok(value)
    })?;
    Ok(())
}
pub fn problem(info: &Value) -> Value {
    match info["code"].as_str() {
        Some("copilot_cli_missing") => json!({"key":"error.copilot.cli"}),
        Some("copilot_not_logged_in") => json!({"key":"error.copilot.login"}),
        _ => info
            .get("message")
            .filter(|message| truthy(message))
            .cloned()
            .unwrap_or_else(|| json!({"key":"error.copilot.login"})),
    }
}
pub fn model_problem(status: u16, code: &str, message: &str) -> Value {
    let code = code.trim().to_ascii_lowercase();
    if matches!(
        code.as_str(),
        "copilot_cli_missing" | "copilot_not_logged_in"
    ) {
        return problem(&json!({"code":code,"message":message}));
    }
    if let Some(key) = crate::provider_card::error_key("copilot", status, &code, false) {
        return json!({"key":key,"provider":"GitHub Copilot"});
    }
    if message.is_empty() {
        json!({"key":"error.statusOf","provider":"GitHub Copilot","status":status})
    } else {
        json!(message)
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
    json!({"connected":connected,"login":info.get("login").filter(|login|truthy(login)).cloned().unwrap_or_else(||json!("")),"status":if connected{json!("")}else if show_error||enabled{problem(info)}else{Value::Null},"refresh":connected&&catalog_empty,"changed":connected!=was})
}
pub fn presentation(account: &Value, has_token: bool, accepted: bool, models: &[Value]) -> Value {
    let connected = truthy(&account["connected"]);
    let waiting = truthy(&account["waiting"]);
    let working = connected || (has_token && accepted);
    let count = models
        .iter()
        .map(|model| {
            model
                .get("api")
                .map(|value| {
                    format!(
                        "{}:{}",
                        match value {
                            Value::String(_) => "s",
                            _ => "j",
                        },
                        string(value)
                    )
                })
                .unwrap_or_else(|| "undefined".into())
        })
        .collect::<BTreeSet<_>>()
        .len();
    let word = if working {
        if count > 0 {
            json!({"key":"settings.models","count":count})
        } else {
            json!({"key":"settings.connected"})
        }
    } else {
        json!({"key":"settings.off"})
    };
    let who = if waiting {
        json!({"key":"settings.copilot.waiting"})
    } else if truthy(&account["login"]) {
        json!(format!("@{}", string(&account["login"])))
    } else {
        json!({"key":"settings.copilot.connected"})
    };
    json!({"state":if waiting{"waiting"}else if connected{"connected"}else{"idle"},"who":who,"working":working,"word":word})
}
