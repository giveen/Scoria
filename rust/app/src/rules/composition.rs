//! Source rule authoring with caller-owned completion work, never an inference client.
use crate::{
    js_value::{self, string, truthy},
    rules::{Matcher, parse_rule, problems, shaped},
};
use anyhow::{Result, bail};
use serde_json::{Map, Value, json};
use std::{
    future::Future,
    pin::Pin,
    sync::{
        Arc, LazyLock,
        atomic::{AtomicBool, Ordering},
    },
    task::{Context, Poll},
    time::{Duration, Instant},
};

static PROMPTS: LazyLock<Value> = LazyLock::new(|| {
    serde_json::from_str(include_str!("../../../assets/rules-composition.json"))
        .expect("recorded Source rule composition prompts")
});
fn platform_key(platform: &str) -> &'static str {
    match platform {
        "linux" => "linux",
        "darwin" => "darwin",
        _ => "win32",
    }
}
pub fn composition_shape(platform: &str) -> &'static str {
    PROMPTS["platforms"][platform_key(platform)]["shape"]
        .as_str()
        .expect("Source shape")
}
fn prompt(platform: &str, kind: &str) -> &'static str {
    PROMPTS["platforms"][platform_key(platform)][kind]
        .as_str()
        .expect("Source prompt")
}
#[derive(Clone, Copy)]
pub struct CompositionOptions<'a> {
    pub language: &'a str,
    pub places: Option<&'a Value>,
}
impl Default for CompositionOptions<'_> {
    fn default() -> Self {
        Self {
            language: "en",
            places: None,
        }
    }
}

/// The callback owns this request and all work it starts.
/// It must honor cancel/deadline and its future's Drop must stop/reap owned work.
/// Spawning detached inference/children violates this API's ownership contract.
pub struct CompletionRequest {
    pub messages: Vec<Value>,
    pub cancel: Arc<AtomicBool>,
    pub deadline: Instant,
}
struct Pending<F: Future> {
    future: Pin<Box<F>>,
    cancel: Arc<AtomicBool>,
}
impl<F: Future> Future for Pending<F> {
    type Output = F::Output;
    fn poll(self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<Self::Output> {
        self.get_mut().future.as_mut().poll(cx)
    }
}
impl<F: Future> Drop for Pending<F> {
    fn drop(&mut self) {
        self.cancel.store(true, Ordering::Release);
    }
}

pub struct Composer<'a> {
    platform: &'static str,
    cancel: &'a AtomicBool,
    deadline: Instant,
}
impl<'a> Composer<'a> {
    pub fn new(platform: &str, cancel: &'a AtomicBool) -> Self {
        Self::with_deadline(platform, cancel, Instant::now() + Duration::from_secs(90))
    }
    pub fn with_deadline(platform: &str, cancel: &'a AtomicBool, deadline: Instant) -> Self {
        Self {
            platform: platform_key(platform),
            cancel,
            deadline,
        }
    }
    fn check(&self) -> Result<()> {
        if self.cancel.load(Ordering::Acquire) {
            bail!("Rule composition cancelled");
        }
        if Instant::now() >= self.deadline {
            bail!("Rule composition timed out");
        }
        Ok(())
    }
    async fn write<F, Fut>(&self, kind: &str, user: String, mut complete: F) -> Result<Value>
    where
        F: FnMut(CompletionRequest) -> Fut,
        Fut: Future<Output = Result<Value>>,
    {
        self.check()?;
        let mut messages = vec![
            json!({"role":"system","content":prompt(self.platform,kind)}),
            json!({"role":"user","content":user}),
        ];
        let mut last = Value::Null;
        let mut matcher = Matcher::with_deadline(self.cancel, self.deadline);
        for tries in 1..=3 {
            self.check()?;
            let cancel = Arc::new(AtomicBool::new(false));
            let future = complete(CompletionRequest {
                messages: messages.clone(),
                cancel: cancel.clone(),
                deadline: self.deadline,
            });
            let pending = Pending {
                future: Box::pin(future),
                cancel,
            };
            tokio::pin!(pending);
            let mut tick = tokio::time::interval(Duration::from_millis(20));
            let deadline = tokio::time::sleep_until(tokio::time::Instant::from_std(self.deadline));
            tokio::pin!(deadline);
            let text = loop {
                tokio::select! {result=&mut pending=>{self.check()?;break result?;},_=&mut deadline=>{self.check()?;},_=tick.tick()=>self.check()?,}
            };
            self.check()?;
            let parsed = parse_rule(&text).unwrap_or(Value::Null);
            let got = shaped(&parsed, &mut matcher)?;
            self.check()?;
            if !got.get("error").is_some_and(truthy) {
                return Ok(json!({"rule":got["rule"],"tries":tries}));
            }
            messages.push(json!({"role":"assistant","content":or_empty(Some(&text))}));
            messages.push(json!({"role":"user","content":format!("That rule cannot be used: {}. Write it again, the JSON object only.",string(&got["error"]))}));
            last = got;
        }
        Ok(
            json!({"error":last.get("error").filter(|v|truthy(v)).cloned().unwrap_or(json!("no rule")),"rule":last.get("rule").filter(|v|truthy(v)).cloned().unwrap_or(Value::Null)}),
        )
    }
    pub async fn compose<F, Fut>(
        &self,
        words: &Value,
        options: CompositionOptions<'_>,
        complete: F,
    ) -> Result<Value>
    where
        F: FnMut(CompletionRequest) -> Fut,
        Fut: Future<Output = Result<Value>>,
    {
        self.check()?;
        let words = or_empty(Some(words));
        let user = format!(
            "{}\n\n({}){}",
            js_value::trim(&words),
            said(options.language),
            where_(options.places)
        );
        self.write("compose", user, complete).await
    }
    pub async fn revise<F, Fut>(
        &self,
        rule: &Value,
        words: &Value,
        options: CompositionOptions<'_>,
        complete: F,
    ) -> Result<Value>
    where
        F: FnMut(CompletionRequest) -> Fut,
        Fut: Future<Output = Result<Value>>,
    {
        self.check()?;
        let mut original = spread(rule);
        original.retain(|key, _| !matches!(key.as_str(), "id" | "scope" | "from" | "on"));
        let words = or_empty(Some(words));
        let user = format!(
            "The rule:\n{}\n\nWhat the user wants changed: {}\n\n{}{}",
            pretty_one(&Value::Object(original)),
            js_value::trim(&words),
            said(options.language),
            where_(options.places)
        );
        let mut got = self.write("revise", user, complete).await?;
        if got.get("rule").is_some_and(truthy) {
            if let Some(id) = rule.get("id").filter(|v| truthy(v)) {
                got["rule"]["id"] = id.clone();
            }
            got["rule"]["on"] = json!(rule.get("on") != Some(&Value::Bool(false)));
            if let Some(from) = rule.get("from").filter(|v| truthy(v)) {
                got["rule"]["from"] = from.clone();
            }
        }
        Ok(got)
    }
    pub async fn adapt<F, Fut>(
        &self,
        rule: &Value,
        options: CompositionOptions<'_>,
        complete: F,
    ) -> Result<Value>
    where
        F: FnMut(CompletionRequest) -> Fut,
        Fut: Future<Output = Result<Value>>,
    {
        self.check()?;
        let mut original = spread(rule);
        original.retain(|key, _| !matches!(key.as_str(), "id" | "scope"));
        let wrong = problems(
            rule,
            &mut Matcher::with_deadline(self.cancel, self.deadline),
        )?
        .join("; ");
        let user = format!(
            "The hook:\n{}\n\nWhat keeps it from running in Scoria: {}\n\n{}{}",
            pretty_one(&Value::Object(original)),
            if wrong.is_empty() { "nothing" } else { &wrong },
            said(options.language),
            where_(options.places)
        );
        let mut got = self.write("adapt", user, complete).await?;
        if got.get("rule").is_some_and(truthy) {
            if rule.is_null() {
                bail!("Cannot read properties of null (reading 'from')");
            }
            if let Some(id) = rule.get("id").filter(|v| truthy(v)) {
                got["rule"]["id"] = id.clone();
            }
            let mut from = rule.get("from").map(spread).unwrap_or_default();
            from.insert("adapted".into(), json!(true));
            got["rule"]["from"] = Value::Object(from);
        }
        Ok(got)
    }
}
fn or_empty(value: Option<&Value>) -> String {
    value.filter(|v| truthy(v)).map(string).unwrap_or_default()
}
fn said(language: &str) -> String {
    let language = match language {
        "ru" => "Russian",
        "fr" => "French",
        "it" => "Italian",
        "pt" => "Portuguese",
        "uk" => "Ukrainian",
        "zh" => "Chinese",
        _ => "English",
    };
    format!("The user's language: {language}; write the name and every text in it.")
}
fn spread(value: &Value) -> Map<String, Value> {
    match value {
        Value::Object(map) => map.clone(),
        Value::Array(values) => values
            .iter()
            .enumerate()
            .map(|(n, v)| (n.to_string(), v.clone()))
            .collect(),
        Value::String(text) => text
            .encode_utf16()
            .enumerate()
            .map(|(n, v)| (n.to_string(), json!(String::from_utf16_lossy(&[v]))))
            .collect(),
        _ => Map::new(),
    }
}
fn where_(places: Option<&Value>) -> String {
    let Some(places) = places.filter(|v| truthy(v)) else {
        return String::new();
    };
    let map = spread(places);
    if map.is_empty() {
        return String::new();
    }
    // Object.entries puts integer keys first; stable sorting preserves insertion
    // order for every other folder name.
    let mut keys = map.keys().collect::<Vec<_>>();
    keys.sort_by(|a, b| {
        let index = |key: &str| {
            key.parse::<u32>()
                .ok()
                .filter(|n| *n < u32::MAX && n.to_string() == key)
        };
        match (index(a), index(b)) {
            (Some(a), Some(b)) => a.cmp(&b),
            (Some(_), None) => std::cmp::Ordering::Less,
            (None, Some(_)) => std::cmp::Ordering::Greater,
            _ => std::cmp::Ordering::Equal,
        }
    });
    format!(
        "\n\nThe user's real folders on this computer: {}.",
        keys.into_iter()
            .map(|key| format!("{key}: {}", string(&map[key])))
            .collect::<Vec<_>>()
            .join("; ")
    )
}
/// Pretty-print already Source-stringified JSON, retaining JS number/key rendering.
fn pretty_one(value: &Value) -> String {
    let compact = js_value::json_stringify(value);
    let chars = compact.chars().collect::<Vec<_>>();
    let mut out = String::new();
    let (mut depth, mut quoted, mut escaped) = (0usize, false, false);
    for (index, ch) in chars.iter().copied().enumerate() {
        if quoted {
            out.push(ch);
            if escaped {
                escaped = false;
            } else if ch == '\\' {
                escaped = true;
            } else if ch == '"' {
                quoted = false;
            }
            continue;
        }
        match ch {
            '"' => {
                quoted = true;
                out.push(ch);
            }
            '{' | '[' => {
                out.push(ch);
                depth += 1;
                if chars.get(index + 1) != Some(&if ch == '{' { '}' } else { ']' }) {
                    out.push('\n');
                    out.push_str(&" ".repeat(depth));
                }
            }
            '}' | ']' => {
                depth -= 1;
                if chars.get(index.wrapping_sub(1)) != Some(&if ch == '}' { '{' } else { '[' }) {
                    out.push('\n');
                    out.push_str(&" ".repeat(depth));
                }
                out.push(ch);
            }
            ',' => {
                out.push_str(",\n");
                out.push_str(&" ".repeat(depth));
            }
            ':' => out.push_str(": "),
            _ => out.push(ch),
        }
    }
    out
}
