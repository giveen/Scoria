//! Local/custom address discovery and model descriptions from desktop/local.js.
use crate::{
    js_value::{numeric, string, truthy},
    provider_catalog::{CatalogueError, read_json, validate_url},
    providers::{ProviderConfig, cancellable},
};
use anyhow::{Context, Result, bail};
use serde_json::{Value, json};
use std::{
    collections::BTreeMap,
    future::{Future, poll_fn},
    pin::Pin,
    sync::{
        LazyLock, Mutex,
        atomic::{AtomicBool, Ordering},
    },
    task::Poll,
    time::Duration,
};
static FOUND: LazyLock<Mutex<BTreeMap<String, String>>> = LazyLock::new(Default::default);
static KINDS: LazyLock<Mutex<BTreeMap<String, String>>> = LazyLock::new(Default::default);
pub struct Place {
    pub id: String,
    pub bases: Vec<String>,
    pub root: String,
    token: String,
}
impl Place {
    pub fn token(&self) -> &str {
        &self.token
    }
}
pub(crate) fn remember_base(id: &str, base: &str) -> Result<()> {
    FOUND
        .lock()
        .map_err(|_| anyhow::anyhow!("Local address registry lock poisoned"))?
        .insert(id.into(), base.into());
    Ok(())
}
pub(crate) fn known_kind(root: &str) -> Result<Option<String>> {
    Ok(KINDS
        .lock()
        .map_err(|_| anyhow::anyhow!("Local server registry lock poisoned"))?
        .get(root)
        .cloned())
}
pub async fn kind(root: &str, cancel: &AtomicBool) -> Result<String> {
    validate_url(&reqwest::Url::parse(root)?)?;
    if let Some(kind) = known_kind(root)? {
        return Ok(kind);
    }
    let http = Http {
        client: reqwest::Client::builder()
            .no_proxy()
            .connect_timeout(Duration::from_secs(15))
            .redirect(reqwest::redirect::Policy::none())
            .build()?,
        cancel,
    };
    let (kind, _) = look(&http, root).await?;
    KINDS
        .lock()
        .map_err(|_| anyhow::anyhow!("Local server registry lock poisoned"))?
        .insert(root.into(), kind.clone());
    Ok(kind)
}
pub fn origin(address: &str) -> Result<String> {
    let typed = address.trim().trim_end_matches('/');
    if typed.contains("://")
        && !typed.to_ascii_lowercase().starts_with("http://")
        && !typed.to_ascii_lowercase().starts_with("https://")
    {
        bail!("Provider address must use HTTP(S)");
    }
    let typed = if typed.to_ascii_lowercase().ends_with("/v1") {
        &typed[..typed.len() - 3]
    } else {
        typed
    };
    if typed.is_empty() {
        bail!("network");
    }
    let text = if typed.to_ascii_lowercase().starts_with("http://")
        || typed.to_ascii_lowercase().starts_with("https://")
    {
        typed.into()
    } else {
        format!("http://{typed}")
    };
    validate_url(&reqwest::Url::parse(&text)?)?;
    Ok(text)
}
pub fn place(provider: &str, address: &str, key: &str) -> Result<Place> {
    if provider != "custom" {
        let root = origin(address)?;
        return Ok(Place {
            id: root.clone(),
            bases: vec![format!("{root}/v1")],
            root,
            token: String::new(),
        });
    }
    let typed = address.trim().trim_end_matches('/');
    if typed.contains("://")
        && !typed.to_ascii_lowercase().starts_with("http://")
        && !typed.to_ascii_lowercase().starts_with("https://")
    {
        bail!("Provider address must use HTTP(S)");
    }
    if typed.is_empty() {
        bail!("network");
    }
    let lower = typed.to_ascii_lowercase();
    let base = if lower.starts_with("http://") || lower.starts_with("https://") {
        typed.to_owned()
    } else {
        format!(
            "{}://{typed}",
            if lower.starts_with("localhost")
                || lower.starts_with("127.")
                || lower.starts_with("10.")
                || lower.starts_with("192.168.")
                || lower.starts_with('[')
            {
                "http"
            } else {
                "https"
            }
        )
    };
    validate_url(&reqwest::Url::parse(&base)?)?;
    static VERSION: LazyLock<regex::Regex> =
        LazyLock::new(|| regex::Regex::new(r"(?i)/v\d+[a-z]*\d*(/[\w-]+)*$").unwrap());
    let mut bases = if VERSION.is_match(&base) {
        vec![base.clone()]
    } else {
        vec![base.clone(), format!("{base}/v1")]
    };
    if let Some(known) = FOUND
        .lock()
        .ok()
        .and_then(|found| found.get(&base).cloned())
    {
        bases.retain(|item| item != &known);
        bases.insert(0, known);
    }
    Ok(Place {
        id: base,
        bases,
        root: String::new(),
        token: key.trim().into(),
    })
}
fn n(value: Option<&Value>) -> u64 {
    numeric(value)
        .filter(|n| n.is_finite() && *n > 0.)
        .map(|n| n.round() as u64)
        .unwrap_or(0)
}
fn named(value: &Value) -> String {
    if value == false || value == "off" {
        "none".into()
    } else if value == true {
        "on".into()
    } else {
        value.as_str().unwrap_or("").into()
    }
}
const LEVELS: [&str; 9] = [
    "none", "auto", "on", "minimal", "low", "medium", "high", "xhigh", "max",
];
pub fn chosen(values: &Value, standard: &Value) -> Value {
    let mut efforts = Vec::new();
    for value in values.as_array().into_iter().flatten() {
        let name = named(value);
        if !name.is_empty() && !efforts.contains(&name) {
            efforts.push(name);
        }
    }
    efforts.sort_by_key(|level| {
        LEVELS
            .iter()
            .position(|known| *known == level)
            .unwrap_or(99)
    });
    if !efforts.iter().any(|level| level != "none") {
        return json!({"efforts":["none"],"defaultEffort":"none","thinking":"none"});
    }
    if efforts.len() == 1 {
        return json!({"efforts":efforts,"defaultEffort":efforts[0],"thinking":"fixed"});
    }
    let usual = named(standard);
    let default = if efforts.contains(&usual) {
        usual
    } else {
        efforts
            .iter()
            .find(|level| *level != "none")
            .unwrap()
            .clone()
    };
    json!({"efforts":efforts,"defaultEffort":default,"thinking":"levels"})
}
pub fn window_of(item: &Value) -> u64 {
    let raw = [
        item.get("context_length"),
        item.get("context_window"),
        item.get("max_context_length"),
        item.get("max_model_len"),
        item.pointer("/meta/n_ctx"),
    ]
    .into_iter()
    .flatten()
    .find(|value| !value.is_null());
    n(raw)
}
fn no_chat(id: &str) -> bool {
    let id = id.to_ascii_lowercase();
    [
        "whisper",
        "tts",
        "embed",
        "rerank",
        "moderation",
        "speech",
        "transcri",
        "dall-e",
    ]
    .iter()
    .any(|word| id.contains(word))
}
pub fn described(provider: &str, raw: &Value) -> Value {
    let id = raw["id"].as_str().unwrap_or("");
    static QWEN: LazyLock<regex::Regex> = LazyLock::new(|| {
        regex::Regex::new(r"(?i)qwen[-_ ]?(3\.5|3\.6|3\.7|3\.8|4(?:[.-]\d+)?)").unwrap()
    });
    let think = if QWEN.is_match(id) && id.to_ascii_lowercase().contains("35b") {
        json!({"efforts":["none","low","medium","high","xhigh","max"],"defaultEffort":"high","thinking":"levels"})
    } else if raw["think"].is_object() {
        raw["think"].clone()
    } else if provider == "custom" {
        json!({"efforts":["none","auto","low","medium","high"],"defaultEffort":"auto","thinking":"levels"})
    } else {
        json!({"efforts":["auto"],"defaultEffort":"auto","thinking":"none"})
    };
    let mut out = json!({"id":format!("{provider}:{id}"),"provider":provider,"api":id,"name":raw.get("name").cloned().unwrap_or(json!(id)),"context":raw.get("context").cloned().unwrap_or(json!(0)),"limit":raw.get("limit").cloned().unwrap_or(json!(0)),"output":0,"vision":if provider=="custom"{raw["vision"]!=false}else{raw["vision"]==true},"tools":raw["tools"]!=false});
    out.as_object_mut()
        .unwrap()
        .extend(think.as_object().unwrap().clone());
    out
}
pub fn described_at(provider: &str, at: &str, raw: &Value) -> Value {
    apply_refusals(
        at,
        raw["id"].as_str().unwrap_or(""),
        described(provider, raw),
    )
}
fn apply_refusals(at: &str, id: &str, mut model: Value) -> Value {
    let refused = crate::served_inference::refused(at, id);
    if refused.tools {
        model["tools"] = json!(false);
    }
    if refused.pictures {
        model["vision"] = json!(false);
    }
    let mut untold = refused.thinking;
    if !untold
        && refused.quiet
        && let Some(levels) = model["efforts"]
            .as_array()
            .filter(|levels| levels.contains(&json!("none")))
    {
        let efforts = levels
            .iter()
            .filter(|level| **level != "none")
            .cloned()
            .collect::<Vec<_>>();
        if efforts.len() > 1 {
            if !efforts.contains(&model["defaultEffort"]) {
                model["defaultEffort"] = efforts[0].clone();
            }
            model["efforts"] = json!(efforts);
        } else {
            untold = true;
        }
    }
    if untold {
        model["efforts"] = json!(["auto"]);
        model["defaultEffort"] = json!("auto");
        model["thinking"] = json!("none");
    }
    model
}
pub fn described_list_at(provider: &str, at: &str, list: &[Value], told: &[Value]) -> Vec<Value> {
    described_list(provider, list, told)
        .into_iter()
        .map(|model| {
            let id = model["api"].as_str().unwrap_or("").to_owned();
            apply_refusals(at, &id, model)
        })
        .collect()
}
pub fn described_list(provider: &str, list: &[Value], told: &[Value]) -> Vec<Value> {
    list.iter().filter_map(|model|{let id=model["id"].as_str().filter(|id|!id.is_empty()&&!no_chat(id))?;let about=told.iter().find(|item|item["id"]==id||item["id"]=="*"||item["also"].as_array().is_some_and(|also|also.contains(&json!(id)))).unwrap_or(&Value::Null);if about["chat"]==false{return None;}let mut raw=json!({"id":id,"name":model["display_name"].as_str().filter(|name|!name.is_empty()).unwrap_or(id),"context":n(about.get("context")),"limit":n(about.get("limit"))});if raw["context"]==0{raw["context"]=json!(window_of(model));}
if raw["limit"]==0{raw["limit"]=json!(n(model.pointer("/meta/n_ctx_train")));}
if raw["limit"]==0&&matches!(provider,"custom"|"basalt"){raw["limit"]=json!(window_of(model));}
if let Some(vision)=about.get("vision").filter(|value|!value.is_null()){raw["vision"]=vision.clone();}else if let Some(items)=model.pointer("/architecture/input_modalities").and_then(Value::as_array){raw["vision"]=json!(items.contains(&json!("image")));}for key in ["tools","think"]{if let Some(value)=about.get(key){raw[key]=value.clone();}}
if raw.get("think").is_none()&&provider=="basalt"{raw["think"]=json!({"efforts":["none","auto","low","medium","high"],"defaultEffort":"auto","thinking":"levels"});}Some(described(provider,&raw))}).collect()
}
pub fn problem(body: &Value, status: u16) -> CatalogueError {
    let detail = body
        .get("error")
        .filter(|value| !value.is_null())
        .unwrap_or(body);
    let fields = if detail.is_object() {
        detail
    } else {
        &Value::Null
    };
    let code = [
        fields.get("code"),
        fields.get("type"),
        body.get("code"),
        body.get("type"),
    ]
    .into_iter()
    .flatten()
    .filter_map(Value::as_str)
    .map(str::trim)
    .find(|text| {
        !text.is_empty()
            && !text.eq_ignore_ascii_case("error")
            && !numeric(Some(&json!(text))).is_some_and(|n| n.is_finite())
    })
    .unwrap_or("")
    .to_owned();
    let numeric_status = |value: &Value| {
        numeric(Some(value))
            .filter(|n| n.fract() == 0. && (100. ..=599.).contains(n))
            .map(|n| n as u16)
    };
    let status = if status > 0 {
        status
    } else {
        [
            fields.get("status"),
            fields.get("status_code"),
            body.get("status"),
            body.get("status_code"),
            fields.get("code"),
            body.get("code"),
        ]
        .into_iter()
        .flatten()
        .find_map(numeric_status)
        .unwrap_or(0)
    };
    let message = detail
        .as_str()
        .map(str::to_owned)
        .or_else(|| {
            [fields.get("message"), body.get("message")]
                .into_iter()
                .flatten()
                .find(|value| truthy(value))
                .map(string)
        })
        .unwrap_or_default();
    CatalogueError {
        status,
        code,
        message: if message.is_empty() {
            if status > 0 {
                format!("The server returned error {status}")
            } else {
                "The server stopped the answer".into()
            }
        } else {
            message
        },
    }
}
struct Http<'a> {
    client: reqwest::Client,
    cancel: &'a AtomicBool,
}
impl Http<'_> {
    async fn ask(
        &self,
        url: String,
        token: &str,
        body: Option<Value>,
        seconds: u64,
    ) -> Result<Value> {
        let mut request = if let Some(body) = body {
            self.client.post(url).json(&body)
        } else {
            self.client.get(url)
        }
        .timeout(Duration::from_millis(seconds));
        if !token.is_empty() {
            request = request.bearer_auth(token);
        }
        let response = cancellable(request.send(), self.cancel)
            .await?
            .map_err(|_| CatalogueError {
                status: 0,
                code: "network".into(),
                message: "network".into(),
            })?;
        let status = response.status().as_u16();
        let body = match read_json(response, self.cancel).await {
            Ok(body) => body,
            Err(error) if status >= 400 && error.downcast_ref::<serde_json::Error>().is_some() => {
                Value::Null
            }
            Err(error) => return Err(error),
        };
        if !(200..300).contains(&status) {
            return Err(problem(&body, status).into());
        }
        Ok(body)
    }
}
async fn all<F: Future>(jobs: Vec<F>) -> Vec<F::Output> {
    let mut jobs = jobs
        .into_iter()
        .map(|job| Some(Box::pin(job)))
        .collect::<Vec<_>>();
    let mut results = (0..jobs.len()).map(|_| None).collect::<Vec<_>>();
    poll_fn(move |cx| {
        for (index, job) in jobs.iter_mut().enumerate() {
            if let Some(future) = job
                && let Poll::Ready(value) = Pin::new(future).poll(cx)
            {
                results[index] = Some(value);
                *job = None;
            }
        }
        if results.iter().all(Option::is_some) {
            Poll::Ready(
                results
                    .iter_mut()
                    .map(|value| value.take().unwrap())
                    .collect(),
            )
        } else {
            Poll::Pending
        }
    })
    .await
}
async fn look(http: &Http<'_>, root: &str) -> Result<(String, Vec<Value>)> {
    let (tags, ps) = tokio::join!(
        http.ask(format!("{root}/api/tags"), "", None, 2500),
        http.ask(format!("{root}/api/ps"), "", None, 2500)
    );
    if let Ok(tags) = tags
        && let Some(models) = tags["models"].as_array()
    {
        let ps = ps.unwrap_or(Value::Null);
        let ps = &ps;
        let slots = tokio::sync::Semaphore::new(16);
        let slots = &slots;
        let jobs = models
            .iter()
            .filter_map(|item| {
                item["name"]
                    .as_str()
                    .or_else(|| item["model"].as_str())
                    .filter(|name| !name.is_empty())
            })
            .map(|id| async move {
                let _slot = slots
                    .acquire()
                    .await
                    .expect("Local catalogue semaphore stays open");
                let shown = http
                    .ask(
                        format!("{root}/api/show"),
                        "",
                        Some(json!({"model":id})),
                        20000,
                    )
                    .await
                    .unwrap_or(Value::Null);
                let limit = shown["model_info"]
                    .as_object()
                    .and_then(|info| {
                        info.iter()
                            .find(|(key, _)| key.ends_with(".context_length"))
                    })
                    .map(|(_, value)| n(Some(value)))
                    .unwrap_or(0);
                let runs = ps["models"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .find(|item| item["name"] == id || item["model"] == id)
                    .map(|item| n(item.get("context_length")))
                    .unwrap_or(0);
                let context = if runs >= 131072 {
                    runs
                } else if limit > 0 {
                    limit.min(131072)
                } else {
                    131072
                };
                let caps = shown["capabilities"].as_array();
                let think = if shown
                    .pointer("/thinking/values")
                    .is_some_and(Value::is_array)
                {
                    chosen(&shown["thinking"]["values"], &shown["thinking"]["default"])
                } else if caps.is_some_and(|caps| caps.contains(&json!("thinking"))) {
                    json!({"efforts":["on"],"defaultEffort":"on","thinking":"fixed"})
                } else {
                    json!({"efforts":["none"],"defaultEffort":"none","thinking":"none"})
                };
                let mut out = json!({"id":id,"context":context,"limit":limit,"think":think});
                if let Some(caps) = caps {
                    for (key, cap) in [
                        ("chat", "completion"),
                        ("vision", "vision"),
                        ("tools", "tools"),
                    ] {
                        out[key] = json!(caps.contains(&json!(cap)));
                    }
                }
                out
            })
            .collect();
        let told = all(jobs).await;
        if http.cancel.load(Ordering::Acquire) {
            bail!("Request cancelled");
        }
        return Ok(("ollama".into(), told));
    }
    if http.cancel.load(Ordering::Acquire) {
        bail!("Request cancelled");
    }
    if let Ok(value) = http
        .ask(format!("{root}/api/v1/models"), "", None, 2500)
        .await
        && let Some(items) = value["models"].as_array()
    {
        let told=items.iter().filter_map(|item|{let id=item["key"].as_str().filter(|name|!name.is_empty())?;let mut row=json!({"id":id,"also":item["loaded_instances"].as_array().into_iter().flatten().filter_map(|item|item.get("id")).filter(|value|truthy(value)).cloned().collect::<Vec<_>>(),"context":n(item.pointer("/loaded_instances/0/config/context_length")),"limit":n(item.get("max_context_length")),"think":if item.pointer("/capabilities/reasoning/allowed_options").is_some_and(Value::is_array){chosen(&item["capabilities"]["reasoning"]["allowed_options"],&item["capabilities"]["reasoning"]["default"])}else{json!({"efforts":["none"],"defaultEffort":"none","thinking":"none"})}});if truthy(&item["type"]){row["chat"]=json!(item["type"]=="llm");}
if item.get("capabilities").is_some_and(truthy){row["vision"]=json!(truthy(&item["capabilities"]["vision"]));}Some(row)}).collect();
        return Ok(("lmstudio".into(), told));
    }
    if let Ok(value) = http
        .ask(format!("{root}/api/v0/models"), "", None, 2500)
        .await
        && let Some(items) = value["data"].as_array()
    {
        let told = items
            .iter()
            .filter_map(|item| {
                let id = item["id"].as_str().filter(|name| !name.is_empty())?;
                let mut row =
                    json!({"id":id,"context":0,"limit":n(item.get("max_context_length"))});
                if truthy(&item["type"]) {
                    row["chat"] = json!(item["type"] != "embeddings");
                    row["vision"] = json!(item["type"] == "vlm");
                }
                Some(row)
            })
            .collect();
        return Ok(("lmstudio".into(), told));
    }
    if let Ok(props) = http.ask(format!("{root}/props"), "", None, 2500).await {
        let context = n(props.pointer("/default_generation_settings/n_ctx"));
        if context > 0 || truthy(&props["modalities"]) {
            let mut levels = vec!["none", "auto"];
            if truthy(&props["chat_template_caps"]["supports_reasoning_effort"]) {
                levels.extend(["low", "medium", "high"]);
            }
            let mut row = json!({"id":"*","context":context,"limit":context,"think":{"efforts":levels,"defaultEffort":"auto","thinking":"levels"}});
            if truthy(&props["modalities"]) {
                row["vision"] = json!(truthy(&props["modalities"]["vision"]));
            }
            return Ok(("llamacpp".into(), vec![row]));
        }
    }
    if http.cancel.load(Ordering::Acquire) {
        bail!("Request cancelled");
    }
    Ok(("plain".into(), Vec::new()))
}
pub fn models(config: &ProviderConfig, cancel: &AtomicBool) -> Result<Vec<Value>> {
    let where_ = place(&config.id, &config.base_url, &config.api_key)?;
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()?;
    runtime.block_on(async {
        let http = Http {
            client: reqwest::Client::builder()
                .no_proxy()
                .connect_timeout(Duration::from_secs(15))
                .redirect(reqwest::redirect::Policy::none())
                .build()?,
            cancel,
        };
        let (kind, told) = if where_.root.is_empty() {
            ("plain".into(), Vec::new())
        } else {
            look(&http, &where_.root).await?
        };
        if !where_.root.is_empty() {
            KINDS
                .lock()
                .map_err(|_| anyhow::anyhow!("Local server registry lock poisoned"))?
                .insert(where_.root.clone(), kind.clone());
        }
        if kind == "ollama" {
            return Ok(told
                .iter()
                .filter(|model| {
                    model["chat"] != false && !no_chat(model["id"].as_str().unwrap_or(""))
                })
                .map(|model| described_at(&config.id, &where_.id, model))
                .collect());
        }
        let mut result = None;
        for base in where_.bases {
            let got = http
                .ask(
                    format!("{base}/models"),
                    &where_.token,
                    None,
                    if config.id == "custom" { 10000 } else { 2500 },
                )
                .await;
            let retry = got
                .as_ref()
                .err()
                .and_then(|error| error.downcast_ref::<CatalogueError>())
                .is_some_and(|error| matches!(error.status, 404 | 405));
            if !retry {
                if got.is_ok()
                    || got
                        .as_ref()
                        .err()
                        .and_then(|error| error.downcast_ref::<CatalogueError>())
                        .is_some_and(|error| error.status > 0)
                {
                    remember_base(&where_.id, &base)?;
                }
                return got.and_then(|body| {
                    body["data"]
                        .as_array()
                        .context("The server sent no list of models")
                        .map(|list| described_list_at(&config.id, &where_.id, list, &told))
                });
            }
            result = Some(got);
        }
        result
            .unwrap_or_else(|| anyhow::bail!("The server sent no list of models"))
            .and_then(|_| anyhow::bail!("The server sent no list of models"))
    })
}
