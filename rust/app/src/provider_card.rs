//! Ordinary provider-card contract from the original Settings implementation.
use serde_json::{Value, json};

pub const IDS: [&str; 5] = ["anthropic", "deepseek", "openrouter", "local", "custom"];
pub const PRESETS: [(&str, &str); 2] = [
    ("Ollama", "http://localhost:11434"),
    ("LM Studio", "http://localhost:1234"),
];
pub fn supported(id: &str) -> bool {
    IDS.contains(&id)
}
pub fn managed(id: &str) -> bool {
    supported(id) || id == "basalt"
}
pub fn spec(id: &str) -> Option<Value> {
    let (name, mark, color, placeholder, link, models, context, address) = match id {
        "anthropic" => (
            "Anthropic",
            "brand-anthropic.svg",
            Some(0xD97757),
            "sk-ant-…",
            Some((
                "https://console.anthropic.com/settings/keys",
                "console.anthropic.com",
            )),
            Some("claude-…"),
            false,
            false,
        ),
        "deepseek" => (
            "DeepSeek",
            "brand-deepseek.svg",
            Some(0x5786FE),
            "sk-…",
            Some((
                "https://platform.deepseek.com/api_keys",
                "platform.deepseek.com",
            )),
            None,
            false,
            false,
        ),
        "openrouter" => (
            "OpenRouter",
            "brand-openrouter.svg",
            Some(0x94A3B8),
            "sk-or-…",
            Some(("https://openrouter.ai/keys", "openrouter.ai")),
            None,
            false,
            false,
        ),
        "basalt" => (
            "Basalt",
            "brand-basalt.svg",
            Some(0xF2662B),
            "http://127.0.0.1:8080",
            None,
            Some("Qwen4-35B-A3B"),
            true,
            true,
        ),
        "local" => (
            "settings.local.name",
            "approval-terminal.svg",
            None,
            "http://localhost:11434",
            None,
            Some("my-model"),
            true,
            true,
        ),
        "custom" => (
            "settings.custom.short",
            "approval-globe.svg",
            None,
            "sk-…",
            None,
            Some("model-id"),
            true,
            true,
        ),
        _ => return None,
    };
    Some(
        json!({"id":id,"name":name,"mark":mark,"color":color,"placeholder":placeholder,"link":link.map(|(url,host)|json!({"url":url,"host":host})),"models":models,"context":context,"address":address,"secret":!matches!(id,"local"|"basalt")}),
    )
}
/// The localized branch chosen by Providers.explain, plus custom's keyless hint.
/// The caller formats the returned key with provider/status, or displays message.
pub fn error_key(provider: &str, status: u16, code: &str, keyless: bool) -> Option<&'static str> {
    let network = code.trim().eq_ignore_ascii_case("network");
    if provider == "local" {
        return network.then_some("error.local");
    }
    if provider == "custom" && status != 401 {
        return network.then_some("error.custom");
    }
    if provider == "custom" && status == 401 && keyless {
        return Some("settings.custom.needsKey");
    }
    if network {
        return Some("error.connect");
    }
    if status == 401 {
        return Some("error.key");
    }
    const QUOTA: [&str; 6] = [
        "insufficient_quota",
        "billing_error",
        "credit_balance_exhausted",
        "organization_spend_limit_exceeded",
        "project_spend_limit_exceeded",
        "organization_usage_limit_exceeded",
    ];
    if status == 402 || QUOTA.contains(&code.trim().to_ascii_lowercase().as_str()) {
        return Some("error.quota");
    }
    if status == 429 {
        return Some("error.rate");
    }
    if status >= 500 {
        return Some("error.server");
    }
    None
}
pub fn card_error_key(provider: &str, status: u16, code: &str, keyless: bool) -> Option<String> {
    if provider == "deepseek" {
        return if code == "network" {
            Some("error.network".into())
        } else if matches!(status, 401 | 402 | 429 | 500 | 503) {
            Some(format!("error.{status}"))
        } else {
            None
        };
    }
    error_key(provider, status, code, keyless).map(str::to_owned)
}
pub fn context_warning(raw: &str) -> bool {
    let stripped = raw
        .chars()
        .filter(|c| !c.is_whitespace() && !",._".contains(*c))
        .collect::<String>();
    crate::js_value::numeric(Some(&json!(stripped))).is_some_and(|n| {
        let n = n.round();
        n > 0. && n < crate::model_catalog::MIN_CONTEXT as f64
    })
}
pub fn cramped(models: &[Value]) -> Option<String> {
    let small = models
        .iter()
        .filter(|model| {
            crate::js_value::numeric(model.get("context"))
                .is_some_and(|n| n < crate::model_catalog::MIN_CONTEXT as f64)
        })
        .take(3)
        .map(|model| {
            let raw: String = if let Some(text) = model["context"].as_str() {
                text.into()
            } else {
                let text = model["context"].as_u64().unwrap_or(0).to_string();
                text.chars()
                    .enumerate()
                    .flat_map(|(i, c)| {
                        if i > 0 && (text.len() - i).is_multiple_of(3) {
                            vec![',', c]
                        } else {
                            vec![c]
                        }
                    })
                    .collect()
            };
            format!("{} ({raw})", model["name"].as_str().unwrap_or(""))
        })
        .collect::<Vec<_>>();
    if small.is_empty() {
        None
    } else {
        Some(small.join(", "))
    }
}
pub fn has(provider: &str, key: &str, address: &str) -> bool {
    if matches!(provider, "local" | "custom" | "basalt") {
        !address.is_empty()
    } else {
        !key.is_empty()
    }
}
pub fn served_fallback(provider: &str, names: &[String], status: u16) -> bool {
    matches!(provider, "local" | "custom" | "basalt")
        && !names.is_empty()
        && !matches!(status, 401 | 403)
}
/// Pre-catalogue native profiles stored their handwritten API names in config.model.
/// Keep those explicit names until the user replaces the manual-settings record.
pub fn retain_legacy_models(
    provider: &str,
    names: &[String],
    previous: &[Value],
    mut models: Vec<Value>,
) -> Vec<Value> {
    for name in names {
        if models
            .iter()
            .any(|model| model["api"] == *name || model["id"] == *name)
        {
            continue;
        }
        let row=previous.iter().find(|model|model["provider"]==provider&&model["api"]==*name).cloned().unwrap_or_else(||json!({"id":format!("{provider}:{name}"),"provider":provider,"api":name,"name":name,"context":0,"tools":true,"vision":true,"nativeLegacyManual":true}));
        models.push(row);
    }
    models
}
#[derive(Default)]
pub struct Probe {
    pub revision: u64,
    pub accepted: bool,
    pub checking: bool,
    pub status: String,
    pub unsaved: bool,
}
impl Probe {
    pub fn edit(&mut self, has: bool) {
        self.revision = self.revision.wrapping_add(1);
        self.accepted = false;
        self.checking = has;
        self.status.clear();
    }
    pub fn finish(&mut self, revision: u64, result: Result<(), String>) -> bool {
        if revision != self.revision {
            return false;
        }
        self.checking = false;
        match result {
            Ok(()) => {
                self.accepted = true;
                self.status.clear();
            }
            Err(error) => {
                self.accepted = false;
                self.status = error;
            }
        }
        true
    }
}
