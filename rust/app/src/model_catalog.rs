//! The original Settings.collect/resolve and ModelStage grouping contract.
use crate::js_value::{numeric, truthy};
use anyhow::{Context, Result};
use icu_collator::{
    Collator, CollatorPreferences,
    options::{CollatorOptions, Strength},
    preferences::CollationNumericOrdering,
};
use serde_json::{Value, json};
use std::collections::BTreeSet;
pub const MIN_CONTEXT: u64 = 107_000;
pub fn normalize(provider: &str, models: Vec<Value>) -> Vec<Value> {
    models
        .into_iter()
        .map(|mut model| {
            if let Some(api) = model["api"]
                .as_str()
                .or_else(|| model["id"].as_str())
                .map(str::to_owned)
            {
                model["api"] = json!(api);
                model["id"] = json!(format!("{provider}:{api}"));
                model["provider"] = json!(provider);
                if !truthy(&model["name"]) {
                    model["name"] = json!(api);
                }
            }
            model
        })
        .collect()
}
pub fn default_locale() -> String {
    sys_locale::get_locale()
        .filter(|locale| locale.parse::<icu_locale_core::Locale>().is_ok())
        .unwrap_or_else(|| "en-US".into())
}
pub const ORDER: [&str; 12] = [
    "chatgpt",
    "openai",
    "anthropic",
    "deepseek",
    "openrouter",
    "opencode-go",
    "opencode",
    "copilot",
    "antigravity",
    "basalt",
    "local",
    "custom",
];
pub fn window_offered(model: &Value) -> bool {
    !numeric(model.get("context"))
        .is_some_and(|context| context > 0. && context < MIN_CONTEXT as f64)
}
pub fn collect(catalog: &[Value], mut connected: impl FnMut(&str) -> bool) -> Vec<Value> {
    ORDER
        .into_iter()
        .filter(|provider| connected(provider))
        .flat_map(|provider| {
            catalog
                .iter()
                .filter(move |model| model["provider"] == provider)
        })
        .filter(|model| window_offered(model))
        .cloned()
        .collect()
}
pub fn resolve<'a>(models: &'a [Value], requested: &str, preferred: &str) -> Option<&'a Value> {
    models
        .iter()
        .find(|model| !requested.is_empty() && model["id"] == requested)
        .or_else(|| {
            models
                .iter()
                .find(|model| !requested.is_empty() && model["api"] == requested)
        })
        .or_else(|| models.iter().find(|model| model["id"] == preferred))
        .or_else(|| models.iter().find(|model| model["provider"] == "deepseek"))
        .or_else(|| models.first())
}
/// Native records predating canonical catalogue IDs saved a provider and API
/// name separately. Do not reinterpret those manual names under another
/// provider when their original provider is unavailable.
pub fn resolve_saved<'a>(
    models: &'a [Value],
    requested: &str,
    preferred: &str,
    explicit: Option<&str>,
) -> Option<&'a Value> {
    if let Some(provider) = explicit {
        if requested.is_empty() {
            return None;
        }
        let authoritative = models.iter().any(|model| {
            model["nativeLegacyManual"] != true
                && model["nativeManualModel"] != true
                && (model["id"] == requested || model["api"] == requested)
        });
        let canonical = requested
            .strip_prefix(provider)
            .is_some_and(|suffix| suffix.starts_with(':'))
            && ORDER.contains(&provider);
        if !authoritative && !canonical {
            return models.iter().find(|model| {
                model["provider"] == provider
                    && (model["api"] == requested || model["id"] == requested)
            });
        }
        if let Some(own) = models
            .iter()
            .find(|model| model["provider"] == provider && model["api"] == requested)
        {
            return Some(own);
        }
    }
    resolve(models, requested, preferred)
}
pub fn id(models: &[Value], requested: &str, preferred: &str) -> String {
    resolve(models, requested, preferred)
        .and_then(|model| model["id"].as_str())
        .unwrap_or("")
        .into()
}
pub fn window_of(models: &[Value], id: &str) -> Value {
    models
        .iter()
        .find(|model| model["id"] == id)
        .and_then(|model| model.get("context"))
        .filter(|value| truthy(value))
        .cloned()
        .unwrap_or(json!(1_000_000))
}
pub fn window_tokens(models: &[Value], id: &str) -> u64 {
    numeric(Some(&window_of(models, id)))
        .filter(|value| value.is_finite() && *value > 0.)
        .map(|value| value.floor() as u64)
        .unwrap_or(1_000_000)
}
pub fn summarizer(models: &[Value], current: &str, next: &str) -> String {
    if numeric(Some(&window_of(models, next)))
        .zip(numeric(Some(&window_of(models, current))))
        .is_some_and(|(next, current)| next >= current)
    {
        next.into()
    } else {
        current.into()
    }
}
pub fn has_history(messages: &[Value]) -> bool {
    let start = messages
        .iter()
        .rposition(|entry| entry["role"] == "compact" && !truthy(&entry["slot"]))
        .map_or(0, |at| at + 1);
    messages[start..]
        .iter()
        .any(|entry| matches!(entry["role"].as_str(), Some("user" | "assistant" | "multi")))
}
pub fn grouped(models: &[Value]) -> bool {
    models.len() > 12 && models.iter().all(|model| truthy(&model["group"]))
}
pub fn sort_names(mut names: Vec<String>, locale: &str) -> Result<Vec<String>> {
    let locale = locale
        .parse::<icu_locale_core::Locale>()
        .context("Invalid model sorting locale")?;
    let mut preferences = CollatorPreferences::from(locale);
    preferences.numeric_ordering = Some(CollationNumericOrdering::True);
    let mut options = CollatorOptions::default();
    options.strength = Some(Strength::Primary);
    let collator = Collator::try_new(preferences, options).context("Load model sorting locale")?;
    names.sort_by(|a, b| collator.compare(a, b));
    Ok(names)
}
pub fn provider_label(provider: &str) -> &str {
    match provider {
        "chatgpt" => "ChatGPT",
        "openai" => "OpenAI API",
        "anthropic" => "Anthropic",
        "deepseek" => "DeepSeek",
        "openrouter" => "OpenRouter",
        "opencode-go" => "OpenCode Go",
        "opencode" => "OpenCode",
        "copilot" => "GitHub Copilot",
        "antigravity" => "Antigravity",
        "local" => "Local",
        "custom" => "Custom API",
        other => other,
    }
}
pub fn groups(models: &[Value], chosen: &str, locale: &str) -> Result<Value> {
    let mut providers = Vec::<String>::new();
    for model in models {
        if let Some(provider) = model["provider"].as_str()
            && !providers.iter().any(|seen| seen == provider)
        {
            providers.push(provider.into());
        }
    }
    let picked = models.iter().find(|model| model["id"] == chosen);
    let labels = providers.len() > 1;
    let mut out = Vec::new();
    for provider in providers {
        let own = models
            .iter()
            .filter(|model| model["provider"] == provider)
            .cloned()
            .collect::<Vec<_>>();
        let companies = if grouped(&own) {
            let mut names = Vec::<String>::new();
            for model in &own {
                let name = model["group"]
                    .as_str()
                    .context("Model company name is not text")?;
                if !names.iter().any(|seen| seen == name) {
                    names.push(name.into());
                }
            }
            sort_names(names,locale)?.into_iter().map(|name|json!({"name":name,"key":format!("{provider}/{name}"),"open":picked.is_some_and(|picked|picked["provider"]==provider&&picked["group"]==name),"models":own.iter().filter(|model|model["group"]==name).cloned().collect::<Vec<_>>()})).collect::<Vec<_>>()
        } else {
            Vec::new()
        };
        out.push(json!({"provider":provider,"label":if labels{provider_label(&provider)}else{""},"companies":companies,"models":if grouped(&own){Vec::new()}else{own}}));
    }
    Ok(json!(out))
}
pub fn connected(
    provider: &str,
    keys: &BTreeSet<String>,
    account: bool,
    copilot: bool,
    antigravity: bool,
    custom_address: bool,
) -> bool {
    match provider {
        "chatgpt" => account,
        "copilot" => copilot || keys.contains(provider),
        "antigravity" => antigravity,
        "custom" => custom_address,
        _ => keys.contains(provider),
    }
}
pub fn size(tokens: f64) -> String {
    if tokens < 950_000. {
        format!("{}K", (tokens / 1000.).round())
    } else {
        let million = tokens / 1e6;
        let whole = million.round();
        if (million - whole).abs() < 0.06 {
            format!("{whole}M")
        } else {
            format!("{million:.1}M")
        }
    }
}
pub fn hand(names: &str, context: &str) -> Value {
    let mut own = Vec::new();
    for name in names
        .split(',')
        .map(crate::js_value::trim)
        .filter(|name| !name.is_empty())
    {
        if !own.iter().any(|seen| seen == name) {
            own.push(name.to_owned());
        }
    }
    let clean = context
        .chars()
        .filter(|ch| {
            !matches!(ch, ',' | '.' | '_')
                && !((ch.is_whitespace() && *ch != '\u{85}') || *ch == '\u{feff}')
        })
        .collect::<String>();
    let value = numeric(Some(&json!(clean))).unwrap_or(0.);
    let rounded = (value + 0.5).floor();
    json!({"names":own,"context":if rounded>=MIN_CONTEXT as f64{crate::js_value::number(rounded)}else{json!(0)}})
}
pub fn by_hand(provider: &str, models: &[Value], hand: &Value, basalt_context: u64) -> Vec<Value> {
    let mut result = models.to_vec();
    for name in hand["names"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(Value::as_str)
    {
        if result.iter().any(|model| model["api"] == name) {
            continue;
        }
        let think = if provider == "custom" {
            json!({"efforts":["none","auto","low","medium","high"],"defaultEffort":"auto","thinking":"levels"})
        } else {
            json!({"efforts":["auto"],"defaultEffort":"auto","thinking":"none"})
        };
        let mut model = json!({"id":format!("{provider}:{name}"),"provider":provider,"api":name,"name":name,"context":0,"output":0,"vision":provider=="custom","tools":true});
        model
            .as_object_mut()
            .unwrap()
            .extend(think.as_object().unwrap().clone());
        result.push(model);
    }
    let fallback = if provider == "basalt" && basalt_context > 0 {
        basalt_context
    } else {
        32768
    };
    for model in &mut result {
        let limit = numeric(model.get("limit"));
        let cap = |value: f64| {
            if truthy(&model["limit"]) {
                limit.map(|limit| value.min(limit)).unwrap_or(f64::NAN)
            } else {
                value
            }
        };
        let context = if truthy(&hand["context"]) {
            crate::js_value::number(cap(numeric(hand.get("context")).unwrap_or(f64::NAN)))
        } else if truthy(&model["context"]) {
            model["context"].clone()
        } else {
            crate::js_value::number(cap(fallback as f64))
        };
        model["context"] = context;
    }
    result
}
