//! Local/custom inference contracts from the unchanged desktop/local.js adapter.
mod transport;
use crate::js_value::{number, numeric, string, truthy};
use serde_json::{Value, json};
use std::{
    collections::BTreeMap,
    sync::{Arc, LazyLock, Mutex},
    time::{SystemTime, UNIX_EPOCH},
};
pub use transport::{complete, stream};

const NO_VISION: &str = "[A picture was here, but the selected model can't see pictures]";
const REFUSAL_MS: u64 = 10 * 60 * 1000;

#[derive(Clone)]
pub struct ModelsStale(Arc<dyn Fn() + Send + Sync>);
impl ModelsStale {
    pub fn new(callback: impl Fn() + Send + Sync + 'static) -> Self {
        Self(Arc::new(callback))
    }
    pub fn notify(&self) {
        (self.0)();
    }
}
impl std::fmt::Debug for ModelsStale {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("ModelsStale([opaque])")
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Refused {
    pub tools: bool,
    pub pictures: bool,
    pub thinking: bool,
    pub quiet: bool,
}
#[derive(Clone, Copy)]
enum Capability {
    Tools,
    Pictures,
    Thinking,
    Quiet,
}
#[derive(Default)]
struct Refusals(BTreeMap<String, [Option<u64>; 4]>);
impl Refusals {
    fn get(&mut self, server: &str, model: &str, now: u64) -> Refused {
        let key = format!("{server} {model}");
        let Some(entry) = self.0.get_mut(&key) else {
            return Refused::default();
        };
        for time in entry.iter_mut() {
            if time.is_some_and(|at| now.saturating_sub(at) >= REFUSAL_MS) {
                *time = None;
            }
        }
        let value = Refused {
            tools: entry[0].is_some(),
            pictures: entry[1].is_some(),
            thinking: entry[2].is_some(),
            quiet: entry[3].is_some(),
        };
        if *entry == [None; 4] {
            self.0.remove(&key);
        }
        value
    }
    fn mark(&mut self, server: &str, model: &str, capability: Capability, now: u64) {
        self.0.entry(format!("{server} {model}")).or_default()[match capability {
            Capability::Tools => 0,
            Capability::Pictures => 1,
            Capability::Thinking => 2,
            Capability::Quiet => 3,
        }] = Some(now);
    }
}
static REFUSALS: LazyLock<Mutex<Refusals>> = LazyLock::new(Default::default);
fn now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis()
        .try_into()
        .unwrap_or(u64::MAX)
}
pub fn refused(server: &str, model: &str) -> Refused {
    REFUSALS
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .get(server, model, now())
}
pub fn record_refusal(server: &str, model: &str, value: Refused) {
    let mut registry = REFUSALS
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    let now = now();
    for (flag, capability) in [
        (value.tools, Capability::Tools),
        (value.pictures, Capability::Pictures),
        (value.thinking, Capability::Thinking),
        (value.quiet, Capability::Quiet),
    ] {
        if flag {
            registry.mark(server, model, capability, now);
        }
    }
}
fn positive(value: Option<&Value>) -> Option<Value> {
    numeric(value)
        .filter(|n| n.is_finite() && *n > 0.)
        .map(|n| number(n.round()))
}
fn fallback(value: &Value) -> Value {
    if truthy(value) {
        value.clone()
    } else {
        json!("")
    }
}
fn words(content: &Value) -> String {
    if let Some(text) = content.as_str() {
        return text.into();
    }
    content
        .as_array()
        .into_iter()
        .flatten()
        .filter(|part| part["type"] == "text")
        .map(|part| {
            if part["text"].is_null() {
                String::new()
            } else {
                string(&part["text"])
            }
        })
        .collect::<Vec<_>>()
        .join("\n")
}
fn parts(content: &Value, vision: bool) -> Value {
    let Some(content) = content.as_array() else {
        return fallback(content);
    };
    if content.iter().all(|part| part["type"] != "image_url") {
        return json!(words(&json!(content)));
    }
    json!(
        content
            .iter()
            .map(|part| if part["type"] != "image_url" {
                json!({"type":"text","text":fallback(&part["text"])})
            } else if vision {
                json!({"type":"image_url","image_url":{"url":part["image_url"]["url"]}})
            } else {
                json!({"type":"text","text":NO_VISION})
            })
            .collect::<Vec<_>>()
    )
}
fn lead(messages: &[Value]) -> (String, &[Value]) {
    let count = messages
        .iter()
        .position(|message| message["role"] != "system")
        .unwrap_or(messages.len());
    (
        messages[..count]
            .iter()
            .map(|m| words(&m["content"]))
            .filter(|s| !s.is_empty())
            .collect::<Vec<_>>()
            .join("\n\n"),
        &messages[count..],
    )
}
fn field(target: &mut Value, from: &Value, name: &str) {
    if let Some(value) = from.get(name) {
        target[name] = value.clone();
    }
}
fn function(call: &Value) -> Value {
    let mut function = json!({});
    for name in ["name", "description", "parameters"] {
        field(&mut function, &call["function"], name);
    }
    json!({"type":"function","function":function})
}
fn tools(value: &Value) -> Vec<Value> {
    value
        .as_array()
        .into_iter()
        .flatten()
        .map(function)
        .collect()
}

pub fn convert(messages: &[Value], vision: bool) -> Vec<Value> {
    let (system, rest) = lead(messages);
    let mut out = Vec::new();
    if !system.is_empty() {
        out.push(json!({"role":"system","content":system}));
    }
    for message in rest {
        if message["role"] == "tool" {
            let mut value = json!({"role":"tool","content":fallback(&message["content"])});
            field(&mut value, message, "tool_call_id");
            out.push(value);
            continue;
        }
        if message["role"] != "assistant" {
            out.push(json!({"role":if message["role"]=="system"{"system"}else{"user"},"content":parts(&message["content"],vision)}));
            continue;
        }
        let calls=message["tool_calls"].as_array().into_iter().flatten().map(|call|{
            let mut value=json!({"type":"function","function":{"arguments":if truthy(&call["function"]["arguments"]){call["function"]["arguments"].clone()}else{json!("{}")}}});field(&mut value,call,"id");field(&mut value["function"],&call["function"],"name");value
        }).collect::<Vec<_>>();
        let mut value = json!({"role":"assistant","content":fallback(&message["content"])});
        if !calls.is_empty() {
            value["tool_calls"] = json!(calls);
        }
        out.push(value);
    }
    out
}
fn hybrid(model: &Value) -> bool {
    static CLASS: LazyLock<regex::Regex> = LazyLock::new(|| {
        regex::Regex::new(r"(?i)qwen[-_ ]?(3\.5|3\.6|3\.7|3\.8|4(?:[.-]\d+)?)").unwrap()
    });
    let model = string(model);
    CLASS.is_match(&model) && model.to_ascii_lowercase().contains("35b")
}
pub fn build(request: &Value, with_tools: bool, effort: &str) -> Value {
    let mut body = json!({"messages":convert(request["messages"].as_array().map_or(&[],Vec::as_slice),request["vision"]==true),"stream":true,"stream_options":{"include_usage":true}});
    field(&mut body, request, "model");
    if truthy(&request["maxTokens"]) {
        body["max_tokens"] = request["maxTokens"].clone();
    }
    if !effort.is_empty() {
        body["reasoning_effort"] = json!(effort);
    }
    if !effort.is_empty() && hybrid(&request["model"]) {
        match effort {
            "none" | "off" => {
                body["chat_template_kwargs"] = json!({"enable_thinking":false});
                body["reasoning_effort"] = json!("none");
            }
            "on" => {
                body["chat_template_kwargs"] = json!({"enable_thinking":true});
                body.as_object_mut().unwrap().remove("reasoning_effort");
            }
            "minimal" | "low" | "medium" | "high" | "xhigh" | "max" => {
                let budget = match effort {
                    "minimal" | "low" => 8192,
                    "medium" => 16384,
                    "high" => 32768,
                    "xhigh" => 65536,
                    _ => 131072,
                };
                let tier = match effort {
                    "minimal" | "low" => "low",
                    "medium" => "medium",
                    "high" => "high",
                    _ => "xhigh",
                };
                body["chat_template_kwargs"] =
                    json!({"enable_thinking":true,"thinking_budget":budget});
                body["reasoning_effort"] = json!(tier);
            }
            _ => {}
        }
    }
    let tools = tools(&request["tools"]);
    if with_tools && !tools.is_empty() {
        body["tools"] = json!(tools);
    }
    body
}
#[derive(Clone, Copy, Debug)]
pub struct Asked {
    pub tools: bool,
    pub pictures: bool,
    pub thinking: bool,
}
fn ollama_messages(messages: &[Value], vision: bool) -> Vec<Value> {
    let (system, rest) = lead(messages);
    let mut out = Vec::new();
    let mut names = BTreeMap::new();
    if !system.is_empty() {
        out.push(json!({"role":"system","content":system}));
    }
    for message in rest {
        if message["role"] == "tool" {
            out.push(json!({"role":"tool","tool_name":names.get(&string(&message["tool_call_id"])).filter(|v|truthy(v)).cloned().unwrap_or(json!("")),"content":fallback(&message["content"])}));
            continue;
        }
        if message["role"] == "assistant" {
            let calls=message["tool_calls"].as_array().into_iter().flatten().map(|call|{
                names.insert(string(&call["id"]),call["function"]["name"].clone());
                let args=if truthy(&call["function"]["arguments"]){string(&call["function"]["arguments"])}else{"{}".into()};
                let mut function=json!({"arguments":serde_json::from_str::<Value>(&args).unwrap_or(json!({}))});field(&mut function,&call["function"],"name");json!({"function":function})
            }).collect::<Vec<_>>();
            let mut value = json!({"role":"assistant","content":fallback(&message["content"])});
            if !calls.is_empty() {
                value["tool_calls"] = json!(calls);
            }
            out.push(value);
            continue;
        }
        let mut images = Vec::new();
        let content = if let Some(parts) = message["content"].as_array() {
            let mut words = Vec::new();
            for part in parts {
                if part["type"] != "image_url" {
                    if truthy(&part["text"]) {
                        words.push(string(&part["text"]));
                    }
                } else {
                    let url = string(&part["image_url"]["url"]);
                    if vision && url.starts_with("data:") {
                        images.push(
                            url.split_once(',')
                                .map_or_else(|| url.clone(), |(_, bytes)| bytes.into()),
                        );
                    } else {
                        words.push(NO_VISION.into());
                    }
                }
            }
            json!(words.join("\n"))
        } else {
            fallback(&message["content"])
        };
        let mut value = json!({"role":"user","content":content});
        if !images.is_empty() {
            value["images"] = json!(images);
        }
        out.push(value);
    }
    out
}
pub fn ollama_body(request: &Value, asked: Asked) -> Value {
    let mut options = json!({});
    if let Some(window) = positive(request.get("window")) {
        options["num_ctx"] = window;
    }
    if truthy(&request["maxTokens"]) {
        options["num_predict"] = request["maxTokens"].clone();
    }
    let mut body = json!({"messages":ollama_messages(request["messages"].as_array().map_or(&[],Vec::as_slice),asked.pictures),"stream":true,"options":options});
    field(&mut body, request, "model");
    if asked.thinking && request.get("effort").is_some() {
        body["think"] = if request["effort"] == "none" {
            json!(false)
        } else if request["effort"] == "on" {
            json!(true)
        } else if hybrid(&request["model"])
            && matches!(request["effort"].as_str(), Some("xhigh" | "max"))
        {
            json!("high")
        } else {
            request["effort"].clone()
        };
    }
    let tools = tools(&request["tools"]);
    if asked.tools {
        body["tools"] = json!(tools);
    }
    body
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{
        io::Write,
        path::PathBuf,
        process::{Command, Stdio},
    };
    #[test]
    fn actual_source_local_builders_preserve_messages_context_tools_and_efforts() {
        let history = json!([
            {"role":"system","content":[{"type":"text","text":"First instruction"}]},
            {"role":"system","content":"Second instruction"},
            {"role":"user","content":[{"type":"text","text":"Describe these"},{"type":"image_url","image_url":{"url":"data:image/png;base64,ZXhhbXBsZQ=="}},{"type":"image_url","image_url":{"url":"https://example.invalid/picture.png"}}]},
            {"role":"assistant","content":"", "tool_calls":[{"id":"call-fixture","type":"function","function":{"name":"owned_tool","arguments":"{\"path\":\"owned.txt\"}"}}]},
            {"role":"tool","tool_call_id":"call-fixture","content":"Owned result"},
            {"role":"system","content":"A later instruction"},
            {"role":"assistant","content":"Owned answer"}
        ]);
        let tool = json!({"type":"function","extra":"not forwarded","function":{"name":"owned_tool","description":"Owned fixture","parameters":{"type":"object","properties":{"path":{"type":"string"}}},"strict":true}});
        let mut cases = Vec::new();
        for model in [
            "ordinary",
            "qwen4-35b-a3b",
            "Qwen3.5-35B-A3B",
            "qwen2-35b",
            "qwen4-7b",
        ] {
            for effort in [
                "", "none", "off", "on", "auto", "minimal", "low", "medium", "high", "xhigh",
                "max", "unknown",
            ] {
                for mask in [0, 3, 5, 7] {
                    let asked = Asked {
                        tools: mask & 1 != 0,
                        pictures: mask & 2 != 0,
                        thinking: mask & 4 != 0,
                    };
                    cases.push((json!({"provider":"local","model":model,"messages":history,"vision":true,"window":131072,"maxTokens":4096,"effort":effort,"thinking":"levels","tools":[tool]}),asked,effort.to_owned()));
                }
            }
        }
        for window in [
            json!(null),
            json!(0),
            json!(1),
            json!(131072.6),
            json!("32768"),
            json!(false),
            json!(true),
            json!([]),
            json!([2048]),
            json!({}),
            json!("Infinity"),
            json!("bad"),
            json!("0x20000"),
            json!(-1),
        ] {
            for vision in [true, false] {
                cases.push((json!({"model":"fixture","messages":history,"window":window,"vision":vision,"effort":"auto","tools":[tool]}),Asked{tools:true,pictures:vision,thinking:false},String::new()));
            }
        }
        for messages in [
            json!([]),
            json!([{"role":"system","content":"Only system"}]),
            json!([{"role":"user","content":[{"type":"text","text":"Text alone"}]}]),
            json!([{"role":"assistant","tool_calls":[{"id":"one","function":{"name":"first","arguments":"broken"}},{"id":"two","function":{"name":"second","arguments":"null"}}]},{"role":"tool","tool_call_id":"one","content":"first result"},{"role":"tool","tool_call_id":"missing","content":"unmatched result"}]),
        ] {
            cases.push((
                json!({"model":"fixture","messages":messages,"maxTokens":0}),
                Asked {
                    tools: false,
                    pictures: false,
                    thinking: false,
                },
                String::new(),
            ));
        }
        let input=cases.iter().map(|(request,asked,effort)|json!({"request":request,"asked":{"tools":asked.tools,"pictures":asked.pictures,"thinking":asked.thinking},"effort":effort})).collect::<Vec<_>>();
        let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..");
        let mut child = Command::new("node")
            .arg(root.join("rust/app/tests/support/served_inference.cjs"))
            .arg(&root)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap();
        child
            .stdin
            .take()
            .unwrap()
            .write_all(json!(input).to_string().as_bytes())
            .unwrap();
        let output = child.wait_with_output().unwrap();
        assert!(
            output.status.success(),
            "{}",
            String::from_utf8_lossy(&output.stderr)
        );
        let original: Vec<Value> = serde_json::from_slice(&output.stdout).unwrap();
        for ((request, asked, effort), expected) in cases.iter().zip(original) {
            assert_eq!(
                json!({"convert":convert(request["messages"].as_array().unwrap(),request["vision"]==true),"body":build(request,asked.tools,effort),"ollama":ollama_body(request,*asked)}),
                expected,
                "{request};{asked:?};{effort}"
            );
        }
        println!(
            "{} original local inference builder cases matched",
            cases.len()
        );
    }
    #[test]
    fn refusal_expiry_and_namespaces_follow_source_session_rules() {
        let mut registry = Refusals::default();
        registry.mark("one", "model", Capability::Tools, 100);
        registry.mark("one", "model", Capability::Quiet, 200);
        assert!(registry.get("one", "model", 100 + REFUSAL_MS - 1).tools);
        let capabilities = registry.get("one", "model", 100 + REFUSAL_MS);
        assert!(!capabilities.tools && capabilities.quiet && !capabilities.thinking);
        assert_eq!(registry.get("two", "model", 200), Refused::default());
        assert_eq!(registry.get("one", "other", 200), Refused::default());
        assert!(!registry.get("one", "model", 200 + REFUSAL_MS).quiet);
        registry.mark("one", "model", Capability::Pictures, 1000);
        assert!(
            registry.get("one", "model", 1).pictures,
            "A backwards wall clock retains a source refusal"
        );
        registry.mark("one shared", "model", Capability::Thinking, 1000);
        assert!(
            registry.get("one", "shared model", 1000).thinking,
            "The source key concatenates server and model with one space"
        );
    }
}
