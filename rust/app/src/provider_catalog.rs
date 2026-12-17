//! Source-described ordinary API catalogues, with bounded cancellable reads.
use crate::{
    js_value::{number, numeric, string, truthy},
    providers::ProviderConfig,
};
use anyhow::{Context, Result, bail};
use serde_json::{Value, json};
use std::{
    collections::BTreeMap,
    sync::atomic::{AtomicBool, Ordering},
    time::Duration,
};

const LEVELS: [&str; 7] = ["none", "minimal", "low", "medium", "high", "xhigh", "max"];
pub fn deepseek_models(body: &Value) -> Vec<Value> {
    body["data"].as_array().into_iter().flatten().filter(|model|truthy(&model["id"])).map(|model|{
        let raw=[model.pointer("/effort/supported_levels"),model.get("reasoning_efforts"),model.get("supported_reasoning_efforts"),model.get("efforts")].into_iter().flatten().find(|value|truthy(value));
        let listed=raw.and_then(Value::as_array).map(|items|items.iter().filter_map(|item|item.as_str().map(str::to_owned).or_else(||item["id"].as_str().or_else(||item["name"].as_str()).map(str::to_owned))).filter(|value|!value.is_empty()).collect::<Vec<_>>()).unwrap_or_default();
        let defaults=["none","low","high","max"];
        let levels=if listed.is_empty(){defaults.map(str::to_owned).to_vec()}else{defaults.into_iter().filter(|level|*level=="none"||listed.iter().any(|item|item==level)).map(str::to_owned).chain(listed.iter().filter(|item|!defaults.contains(&item.as_str())).cloned()).collect()};
        json!({"id":model["id"],"name":model.get("name").filter(|value|truthy(value)).cloned().unwrap_or(json!("")),"context":numeric(model.get("context_window")).filter(|n|*n!=0.).map(number).unwrap_or(json!(0)),"output":numeric(model.get("max_output_tokens")).filter(|n|*n!=0.).or_else(||numeric(model.get("max_completion_tokens"))).map(number).unwrap_or(json!(0)),"efforts":levels,"defaultEffort":model.pointer("/effort/default_level").filter(|value|truthy(value)).cloned().unwrap_or(json!("")),"vision":model["input_modalities"].as_array().is_none_or(|items|items.contains(&json!("image")))})
    }).collect()
}
fn price_number(value: Option<&Value>) -> Option<Value> {
    numeric(value)
        .filter(|n| n.is_finite() && *n >= 0.)
        .map(number)
}
fn tier(raw: &Value) -> Value {
    let mut out = json!({});
    for (a, b) in [
        ("in", "prompt"),
        ("hit", "input_cache_read"),
        ("write", "input_cache_write"),
        ("out", "completion"),
    ] {
        if let Some(value) = price_number(raw.get(b)) {
            out[a] = value;
        }
    }
    out
}
fn router_price(raw: &Value) -> Value {
    let mut base = tier(raw);
    if base.get("in").is_none() {
        return Value::Null;
    }
    let mut over = raw["overrides"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|item| {
            let at = numeric(item.get("min_prompt_tokens"))?;
            if at <= 0. {
                return None;
            }
            let mut row = tier(item);
            row["at"] = number(at.round());
            Some(row)
        })
        .collect::<Vec<_>>();
    over.sort_by(|a, b| {
        a["at"]
            .as_f64()
            .unwrap_or(0.)
            .total_cmp(&b["at"].as_f64().unwrap_or(0.))
    });
    base["over"] = json!(over);
    base
}
fn router_steps(raw: &Value) -> Value {
    let base = numeric(raw.get("prompt")).unwrap_or(0.);
    let mut steps = Vec::new();
    for item in raw["overrides"].as_array().into_iter().flatten() {
        let Some(at) =
            numeric(item.get("min_prompt_tokens")).filter(|at| at.is_finite() && *at > 0.)
        else {
            continue;
        };
        let price = numeric(item.get("prompt"));
        if !price.is_some_and(|price| price >= 0.) || price.is_some_and(|price| price > base) {
            let at = number(at.round());
            if !steps.contains(&at) {
                steps.push(at);
            }
        }
    }
    steps.sort_by(|a, b| {
        a.as_f64()
            .unwrap_or(0.)
            .total_cmp(&b.as_f64().unwrap_or(0.))
    });
    json!(steps)
}
fn modalities(model: &Value, input: bool) -> Vec<String> {
    let key = if input {
        "input_modalities"
    } else {
        "output_modalities"
    };
    if let Some(items) = model["architecture"][key].as_array() {
        return items.iter().map(string).collect();
    }
    let modality = model["architecture"]["modality"].as_str().unwrap_or("");
    let side = modality
        .split("->")
        .nth(if input { 0 } else { 1 })
        .filter(|side| !side.is_empty())
        .unwrap_or("text");
    side.split('+').map(str::to_owned).collect()
}
fn router_efforts(model: &Value) -> Value {
    let reasoning = &model["reasoning"];
    let params = model["supported_parameters"].as_array();
    if !truthy(reasoning) && !params.is_some_and(|params| params.contains(&json!("reasoning"))) {
        return json!({"efforts":["none"],"defaultEffort":"none","thinking":"none"});
    }
    let listed = reasoning["supported_efforts"]
        .as_array()
        .map(|items| {
            items
                .iter()
                .filter_map(Value::as_str)
                .filter(|value| !value.is_empty())
                .map(str::to_owned)
                .collect::<Vec<_>>()
        })
        .filter(|items| !items.is_empty())
        .unwrap_or_else(|| vec!["low".into(), "medium".into(), "high".into()]);
    let mut efforts = LEVELS
        .into_iter()
        .filter(|level| listed.iter().any(|item| item == level))
        .map(str::to_owned)
        .chain(
            listed
                .iter()
                .filter(|item| !LEVELS.contains(&item.as_str()))
                .cloned(),
        )
        .collect::<Vec<_>>();
    let own = !truthy(&reasoning["mandatory"]) && !efforts.iter().any(|item| item == "none");
    if own {
        efforts.insert(0, "none".into());
    }
    let wanted = if reasoning["default_enabled"] == false {
        "none"
    } else {
        reasoning["default_effort"].as_str().unwrap_or("")
    };
    let default = if efforts.iter().any(|item| item == wanted) {
        wanted
    } else if efforts.iter().any(|item| item == "medium") {
        "medium"
    } else {
        efforts.last().map(String::as_str).unwrap_or("")
    };
    json!({"efforts":efforts,"defaultEffort":default,"thinking":if own{"switch"}else{"levels"}})
}
pub fn openrouter_models(body: &Value) -> Result<Vec<Value>> {
    let list = body["data"]
        .as_array()
        .context("OpenRouter sent no list of models")?;
    let usable = list
        .iter()
        .filter(|model| {
            let input = modalities(model, true);
            let output = modalities(model, false);
            truthy(&model["id"])
                && input.iter().any(|value| value == "text")
                && output.iter().any(|value| value == "text")
                && (output.len() == 1 || model["architecture"]["tokenizer"] == "Router")
        })
        .collect::<Vec<_>>();
    let author = |model: &Value| {
        string(&model["id"])
            .trim_start_matches('~')
            .split('/')
            .next()
            .unwrap_or("")
            .to_owned()
    };
    let mut known = BTreeMap::new();
    for model in &usable {
        if let Some((group, _)) = model["name"]
            .as_str()
            .and_then(|name| name.split_once(": "))
            .filter(|(group, _)| !group.is_empty())
        {
            known
                .entry(author(model))
                .or_insert_with(|| group.trim().to_owned());
        }
    }
    Ok(usable.into_iter().map(|model|{
        let full=model.get("name").filter(|value|truthy(value)).map(string).unwrap_or_else(||string(&model["id"]));let (group,name)=if let Some((group,name))=full.split_once(": ").filter(|(group,_)|!group.is_empty()){(group.trim().to_owned(),if name.trim().is_empty(){full.clone()}else{name.trim().into()})}else{let who=author(model);let group=known.get(&who).cloned().unwrap_or_else(||who.split(['-','_']).filter(|part|!part.is_empty()).map(|part|{let mut chars=part.chars();chars.next().map(|c|c.to_uppercase().collect::<String>()+chars.as_str()).unwrap_or_default()}).collect::<Vec<_>>().join(" "));(group,full)};
        let api=string(&model["id"]);let params=model["supported_parameters"].as_array();let mut out=json!({"id":format!("openrouter:{api}"),"provider":"openrouter","api":model["id"],"name":name,"group":group,"context":numeric(model.get("context_length")).filter(|n|*n!=0.).or_else(||numeric(model.pointer("/top_provider/context_length"))).map(number).unwrap_or(json!(0)),"output":numeric(model.pointer("/top_provider/max_completion_tokens")).map(number).unwrap_or(json!(0)),"vision":modalities(model,true).iter().any(|value|value=="image"),"tools":params.is_none_or(|params|params.contains(&json!("tools"))),"fastLookup":true,"steps":router_steps(&model["pricing"]),"price":router_price(&model["pricing"])});out.as_object_mut().unwrap().extend(router_efforts(model).as_object().unwrap().clone());out
    }).collect())
}

#[derive(Debug, Clone)]
pub struct CatalogueError {
    pub status: u16,
    pub code: String,
    pub message: String,
}
impl std::fmt::Display for CatalogueError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.message)
    }
}
impl std::error::Error for CatalogueError {}
impl CatalogueError {
    pub fn from_error(error: &anyhow::Error) -> Self {
        if let Some(error) = error.downcast_ref::<Self>() {
            return error.clone();
        }
        if let Some(error) = error.downcast_ref::<crate::anthropic::AnthropicError>() {
            return Self {
                status: error.status,
                code: error.code.clone(),
                message: error.message.clone(),
            };
        }
        Self {
            status: 0,
            code: if error.downcast_ref::<reqwest::Error>().is_some() {
                "network".into()
            } else {
                String::new()
            },
            message: error.to_string(),
        }
    }
}
pub fn models(
    config: &ProviderConfig,
    names: &[String],
    cancel: &AtomicBool,
) -> Result<Vec<Value>> {
    if cancel.load(Ordering::Acquire) {
        bail!("Request cancelled");
    }
    if config.id == "anthropic" {
        return crate::anthropic::models(config, names, cancel);
    }
    if !matches!(config.id.as_str(), "deepseek" | "openrouter") {
        bail!("Provider catalogue requires its dedicated adapter");
    }
    if config.id == "deepseek"
        && (config.api_key.is_empty()
            || !config.api_key.bytes().all(|b| (0x21..=0x7e).contains(&b)))
    {
        return Err(CatalogueError {
            status: 401,
            code: String::new(),
            message: "The provider did not accept this API key".into(),
        }
        .into());
    }
    let mut base = reqwest::Url::parse(config.base_url.trim())
        .context("Provider address is not a valid URL")?;
    validate_url(&base)?;
    if config.id == "deepseek"
        && base.host_str() == Some("api.deepseek.com")
        && base.path().eq_ignore_ascii_case("/v1")
    {
        base.set_path("");
    }
    let suffix = if config.id == "openrouter" {
        "models/user"
    } else {
        "models"
    };
    let url = format!("{}/{suffix}", base.as_str().trim_end_matches('/'));
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()?;
    runtime.block_on(async {
        let client = reqwest::Client::builder()
            .no_proxy()
            .connect_timeout(Duration::from_secs(15))
            .timeout(Duration::from_secs(30))
            .redirect(reqwest::redirect::Policy::none())
            .build()?;
        let mut request = client.get(url).bearer_auth(&config.api_key);
        if config.id == "openrouter" {
            request = request
                .header("HTTP-Referer", "https://github.com/giveen/Scoria")
                .header("X-Title", "Scoria");
        }
        let response = crate::providers::cancellable(request.send(), cancel)
            .await?
            .map_err(|_| CatalogueError {
                status: 0,
                code: "network".into(),
                message: "network".into(),
            })?;
        let status = response.status().as_u16();
        let body = match read_json(response, cancel).await {
            Ok(body) => body,
            Err(error)
                if status >= 400
                    && !cancel.load(Ordering::Acquire)
                    && (error.downcast_ref::<serde_json::Error>().is_some()
                        || error.downcast_ref::<reqwest::Error>().is_some()) =>
            {
                Value::Null
            }
            Err(error) => return Err(error),
        };
        if !(200..300).contains(&status) {
            let mut message = if config.id == "openrouter" {
                [body.pointer("/error/message"), body.get("message")]
                    .into_iter()
                    .flatten()
                    .find(|value| truthy(value))
                    .map(string)
            } else {
                body.pointer("/error/message")
                    .filter(|value| truthy(value))
                    .map(string)
            }
            .unwrap_or_default();
            if config.id == "openrouter"
                && message
                    .to_ascii_lowercase()
                    .contains("provider returned error")
                && let Some(raw) = body
                    .pointer("/error/metadata/raw")
                    .and_then(Value::as_str)
                    .filter(|text| !text.is_empty())
            {
                message =
                    String::from_utf16_lossy(&raw.encode_utf16().take(300).collect::<Vec<_>>());
            }
            let code = if config.id == "openrouter" {
                [body.pointer("/error/type"), body.pointer("/error/code")]
                    .into_iter()
                    .flatten()
                    .find(|value| truthy(value))
                    .map(string)
                    .unwrap_or_default()
            } else {
                String::new()
            };
            return Err(CatalogueError {
                status,
                code,
                message: if message.is_empty() {
                    format!(
                        "{} returned error {status}",
                        if config.id == "openrouter" {
                            "OpenRouter"
                        } else {
                            "DeepSeek"
                        }
                    )
                } else {
                    message
                },
            }
            .into());
        }
        if config.id == "deepseek" {
            if body
                .get("data")
                .is_some_and(|value| truthy(value) && !value.is_array())
            {
                bail!("DeepSeek sent no list of models");
            }
            Ok(deepseek_models(&body))
        } else {
            openrouter_models(&body)
        }
    })
}
pub(crate) fn validate_url(url: &reqwest::Url) -> Result<()> {
    if !matches!(url.scheme(), "http" | "https")
        || url.host_str().is_none()
        || !url.username().is_empty()
        || url.password().is_some()
        || url.query().is_some()
        || url.fragment().is_some()
    {
        bail!("Provider address must be HTTP(S) without embedded credentials, query or fragment");
    }
    Ok(())
}
pub(crate) async fn read_json(
    mut response: reqwest::Response,
    cancel: &AtomicBool,
) -> Result<Value> {
    let mut bytes = Vec::new();
    while let Some(chunk) = crate::providers::cancellable(response.chunk(), cancel).await?? {
        if bytes.len().saturating_add(chunk.len()) > 32 * 1024 * 1024 {
            return Err(CatalogueError {
                status: 0,
                code: "catalogue_too_large".into(),
                message: "Provider catalogue exceeded the 32 MiB response limit".into(),
            }
            .into());
        }
        bytes.extend_from_slice(&chunk);
    }
    serde_json::from_slice(&bytes).context("Provider catalogue is not valid JSON")
}
