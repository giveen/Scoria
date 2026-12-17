use super::*;
use crate::providers::{CompletionOptions, ProviderConfig};
use std::{
    collections::{BTreeSet, HashMap},
    sync::{Arc, LazyLock, Mutex},
};

const NO_VISION: &str = "[A picture was here, but the selected model can't see pictures]";
type Slot = Arc<Mutex<Option<Live>>>;
static TURNS: LazyLock<Mutex<HashMap<String, Slot>>> = LazyLock::new(|| Mutex::new(HashMap::new()));

/// Clones belong to one user reply. The last owner releases any CLI still waiting
/// for tool approval/results, even when no further provider call will be made.
#[derive(Clone, Debug)]
pub struct Turn(Arc<Owner>);
#[derive(Debug)]
struct Owner {
    id: String,
    generation: AtomicU64,
    signature: Mutex<Option<String>>,
}
impl Default for Turn {
    fn default() -> Self {
        Self::new()
    }
}
impl Turn {
    pub fn new() -> Self {
        let generation = account_generation();
        Self(Arc::new(Owner {
            id: format!("{generation}:{}", uuid::Uuid::new_v4()),
            generation: AtomicU64::new(generation),
            signature: Mutex::new(None),
        }))
    }
    pub fn with_cancel(cancel: Arc<AtomicBool>) -> Self {
        let turn = Self::new();
        register_turn(turn.generation(), turn.identity(), &cancel);
        turn
    }
    pub(super) fn generation(&self) -> u64 {
        self.0.generation.load(Ordering::Acquire)
    }
    pub(super) fn identity(&self) -> &str {
        &self.0.id
    }
    pub(super) fn bound(&self) -> bool {
        self.signature().is_some()
    }
    pub(super) fn signature(&self) -> Option<String> {
        self.0
            .signature
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .clone()
    }
    pub(super) fn bind(&self, signature: &str) {
        *self
            .0
            .signature
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner) = Some(signature.into());
    }
    pub(super) fn adopt_generation(&self, generation: u64) {
        self.0.generation.store(generation, Ordering::Release);
    }
}
impl Drop for Owner {
    fn drop(&mut self) {
        release(&self.id);
    }
}
pub(super) fn release_through(through: u64) {
    release_through_except(through, None);
}
pub(super) fn release_through_except(through: u64, except: Option<&str>) {
    let slots = {
        let mut turns = TURNS
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let keys = turns
            .keys()
            .filter(|key| {
                except != Some(key.as_str())
                    && key
                        .split(':')
                        .next()
                        .and_then(|value| value.parse::<u64>().ok())
                        .is_some_and(|generation| generation <= through)
            })
            .cloned()
            .collect::<Vec<_>>();
        keys.into_iter()
            .filter_map(|key| turns.remove(&key))
            .collect::<Vec<_>>()
    };
    drop(slots);
}
fn release(key: &str) {
    if let Ok(mut turns) = TURNS.lock()
        && let Some(slot) = turns.remove(key)
    {
        // A UI scope may be the last owner. Reaping happens on an owned worker,
        // never in GPUI's event loop. Only this reply's child is affected.
        std::thread::spawn(move || {
            drop(slot);
        });
    }
}

enum Answer {
    Rpc(Value),
    Pending(String),
}
struct Waiting {
    answer: Answer,
}
struct Live {
    runtime: Runtime,
    id: String,
    at: usize,
    model: String,
    effort: Option<String>,
    system: Value,
    tools: Value,
    names: BTreeSet<String>,
    waiting: BTreeMap<String, Waiting>,
    order: Vec<String>,
    pending: BTreeMap<u64, (String, Instant)>,
    keep: bool,
    closed: bool,
    lease: Option<mpsc::SyncSender<()>>,
}
fn system_key(system: &str, messages: &[Value]) -> Value {
    json!([
        system,
        messages
            .iter()
            .filter(|m| m["role"] == "system")
            .map(|m| m["content"].clone())
            .collect::<Vec<_>>()
    ])
}
fn tool_key(tools: &[Value]) -> Value {
    json!(
        tools
            .iter()
            .map(|tool| json!([
                tool["function"]["name"],
                tool["function"]["description"],
                tool["function"]["parameters"]
            ]))
            .collect::<Vec<_>>()
    )
}
impl Live {
    fn start(
        config: &ProviderConfig,
        messages: &[Value],
        system: &str,
        options: &CompletionOptions,
        keep: bool,
        cancel: &AtomicBool,
    ) -> Result<Self> {
        let key = configured_key(config)?;
        let path = find_cli(&config.base_url).context("GitHub Copilot CLI was not found.")?;
        let mut runtime =
            Runtime::start_generation(&path, key, cancel, options.copilot_session.as_ref())?;
        let requested = config.model.trim_start_matches("copilot:");
        let mut model = requested.to_owned();
        let mut effort = options.effort.clone();
        if options.copilot_side_job {
            // Source desktop/copilot.js:855-878 uses an included/free model for
            // one-shot summaries where the CLI catalogue offers one. No raw API.
            if let Ok(reply) = runtime.request("models.list", json!({}), cancel) {
                let list = reply
                    .as_array()
                    .or_else(|| reply["models"].as_array())
                    .cloned()
                    .unwrap_or_default();
                let usable = list
                    .iter()
                    .filter(|m| {
                        m["id"].as_str().is_some_and(|id| !id.is_empty())
                            && m["policy"]["state"] != "disabled"
                    })
                    .collect::<Vec<_>>();
                let free = |m: &&Value| {
                    m.get("billing").is_some_and(|b| {
                        b.get("multiplier").is_some_and(|n| {
                            n.is_null()
                                || n.as_f64() == Some(0.)
                                || n.as_str()
                                    .is_some_and(|s| s.trim().parse::<f64>() == Ok(0.))
                                || n.as_bool() == Some(false)
                        })
                    })
                };
                if let Some(selected) = usable
                    .iter()
                    .copied()
                    .find(|m| m["id"] == requested && free(m))
                    .or_else(|| usable.iter().copied().find(free))
                {
                    model = selected["id"].as_str().unwrap_or(requested).into();
                }
                effort = if model != requested {
                    Some("none".into())
                } else {
                    usable.iter().find(|m| m["id"] == requested).map(|m| {
                        let description = describe(m);
                        let efforts = description["efforts"].as_array();
                        if efforts.is_some_and(|v| v.iter().any(|v| v == "none")) {
                            "none".into()
                        } else {
                            efforts
                                .and_then(|v| v.first())
                                .and_then(Value::as_str)
                                .unwrap_or("low")
                                .into()
                        }
                    })
                };
            }
        }
        Ok(Self {
            runtime,
            id: format!("og-{}", uuid::Uuid::new_v4()),
            at: messages.len(),
            model,
            effort,
            system: system_key(system, messages),
            tools: tool_key(&options.tools),
            names: options
                .tools
                .iter()
                .filter_map(|tool| tool["function"]["name"].as_str().map(str::to_owned))
                .collect(),
            waiting: BTreeMap::new(),
            order: Vec::new(),
            pending: BTreeMap::new(),
            keep,
            closed: false,
            lease: None,
        })
    }
    fn send(&mut self, method: &str, params: Value) -> Result<u64> {
        let id = self.runtime.next;
        self.runtime.next = self
            .runtime
            .next
            .checked_add(1)
            .context("Copilot request identifier limit reached")?;
        self.runtime
            .write(&json!({"jsonrpc":"2.0","id":id,"method":method,"params":params}))?;
        if method != "session.permissions.handlePendingPermissionRequest" {
            self.pending
                .insert(id, (method.into(), Instant::now() + RPC_TIMEOUT));
        }
        Ok(id)
    }
    fn response(&mut self, id: Value, result: Value) -> Result<()> {
        self.runtime
            .write(&json!({"jsonrpc":"2.0","id":id,"result":result}))
    }
    fn create(
        &mut self,
        messages: &[Value],
        system: &str,
        options: &CompletionOptions,
        cancel: &AtomicBool,
    ) -> Result<()> {
        let mut all = Vec::new();
        if !system.is_empty() {
            all.push(json!({"role":"system","content":system}));
        }
        all.extend_from_slice(messages);
        let formatted = format_messages(&all, options.vision.unwrap_or(true));
        let mut available = Vec::new();
        for tool in &options.tools {
            if let Some(name) = tool["function"]["name"].as_str()
                && !available.contains(&name)
            {
                available.push(name);
            }
        }
        let mut params = json!({"sessionId":self.id,"model":self.model,"clientName":"Scoria","streaming":true,"includeSubAgentStreamingEvents":false,"availableTools":available,"tools":options.tools.iter().map(|tool| {
            let mut value=json!({"name":tool["function"]["name"],"description":tool["function"]["description"].as_str().unwrap_or(""),"parameters":tool["function"]["parameters"],"overridesBuiltInTool":true,"skipPermission":true,"hasHandler":true,"defer":"never"});
            if !self.keep { value["isTerminal"]=json!(true); }value
        }).collect::<Vec<_>>(),"enableConfigDiscovery":false,"enableSkills":false,"enableFileHooks":false,"enableHostGitOperations":false,"enableSessionStore":false,"infiniteSessions":{"enabled":false}});
        if formatted["systemPrompt"]
            .as_str()
            .is_some_and(|s| !s.is_empty())
        {
            params["systemMessage"] = json!({"mode":"replace","content":formatted["systemPrompt"]});
        }
        if let Some(effort) = self
            .effort
            .as_deref()
            .filter(|s| !s.is_empty() && *s != "none")
            && options.thinking.as_deref() != Some("none")
        {
            params["reasoningEffort"] = json!(effort);
        }
        self.runtime.request("session.create", params, cancel)?;
        let mut prompt = json!({"sessionId":self.id,"prompt":formatted["prompt"]});
        if formatted["attachments"]
            .as_array()
            .is_some_and(|items| !items.is_empty())
        {
            prompt["attachments"] = formatted["attachments"].clone();
        }
        // Responses and streamed events can be interleaved before the send ack.
        self.send("session.send", prompt)?;
        Ok(())
    }
    fn follows(
        &self,
        config: &ProviderConfig,
        messages: &[Value],
        system: &str,
        options: &CompletionOptions,
    ) -> Option<(BTreeMap<String, Value>, Vec<Value>)> {
        if self.closed
            || self.waiting.is_empty()
            || self.model != config.model.trim_start_matches("copilot:")
            || self.runtime.secret != config.api_key
            || find_cli(&config.base_url).as_deref() != Some(self.runtime.cli_path.as_path())
            || self.tools != tool_key(&options.tools)
            || messages.len() <= self.at
            || self.system != system_key(system, &messages[..self.at])
        {
            return None;
        }
        let said = &messages[self.at];
        if said["role"] != "assistant" {
            return None;
        }
        let calls = said["tool_calls"].as_array()?;
        if calls.len() != self.waiting.len()
            || calls.iter().any(|call| {
                !call["id"]
                    .as_str()
                    .is_some_and(|id| self.waiting.contains_key(id))
            })
        {
            return None;
        }
        let mut results = BTreeMap::new();
        let mut extra = Vec::new();
        for message in &messages[self.at + 1..] {
            if message["role"] == "tool"
                && let Some(id) = message["tool_call_id"]
                    .as_str()
                    .filter(|id| self.waiting.contains_key(*id) && !results.contains_key(*id))
            {
                results.insert(id.into(), message.clone());
            } else if message["role"] == "user" || message["role"] == "system" {
                extra.push(message.clone());
            } else {
                return None;
            }
        }
        (results.len() == self.waiting.len()).then_some((results, extra))
    }
    fn resume(
        &mut self,
        results: BTreeMap<String, Value>,
        extra: Vec<Value>,
        vision: bool,
    ) -> Result<()> {
        self.lease = None;
        let mut calls = std::mem::take(&mut self.waiting);
        let count = calls.len();
        for (at, id) in std::mem::take(&mut self.order).into_iter().enumerate() {
            let call = calls.remove(&id).context("Copilot tool call disappeared")?;
            let message = results
                .get(&id)
                .context("Copilot tool result disappeared")?;
            let result = tool_result(message, if at + 1 == count { &extra } else { &[] }, vision);
            match call.answer {
                Answer::Rpc(id) => self.response(id, result)?,
                Answer::Pending(request) => {
                    self.send(
                        "session.tools.handlePendingToolCall",
                        json!({"sessionId":self.id,"requestId":request,"result":result}),
                    )?;
                }
            }
        }
        Ok(())
    }
    fn hold(&mut self, key: &str) {
        if let Some(lease) = &self.lease {
            let _ = lease.try_send(());
            return;
        }
        let (tx, rx) = mpsc::sync_channel(1);
        self.lease = Some(tx);
        let key = key.to_owned();
        std::thread::spawn(move || {
            loop {
                match rx.recv_timeout(Duration::from_secs(15 * 60)) {
                    Ok(()) => {}
                    Err(mpsc::RecvTimeoutError::Disconnected) => break,
                    Err(mpsc::RecvTimeoutError::Timeout) => {
                        release(&key);
                        break;
                    }
                }
            }
        });
    }
}
impl Drop for Live {
    fn drop(&mut self) {
        // Source desktop/copilot.js:627-648 releases pending v2 handles, aborts,
        // detaches and deletes the reply session. The owned process is then reaped.
        for (_, call) in std::mem::take(&mut self.waiting) {
            if let Answer::Rpc(id) = call.answer {
                let _ = self.response(
                    id,
                    json!({"textResultForLlm":"Cancelled.","resultType":"failure"}),
                );
            }
        }
        for method in ["session.abort", "session.detach", "session.delete"] {
            let _ = self.send(method, json!({"sessionId":self.id}));
        }
    }
}

pub fn complete(
    config: &ProviderConfig,
    messages: &[Value],
    system: &str,
    options: &CompletionOptions,
    mut on_delta: impl FnMut(String),
    cancel: &AtomicBool,
) -> Result<Value> {
    // Compaction clones completion options but removes tools: that request must
    // never feed a summary prompt to the CLI that is waiting for tool results.
    let turn = options
        .copilot_session
        .as_ref()
        .filter(|_| !options.tools.is_empty());
    if options
        .copilot_session
        .as_ref()
        .is_some_and(|turn| turn.generation() != account_generation())
    {
        bail!("Copilot account was disconnected; start a new turn");
    }
    let key = turn.map(|turn| turn.0.id.as_str());
    let slot = if let Some(key) = key {
        TURNS
            .lock()
            .map_err(|_| anyhow::anyhow!("Copilot turn registry is unavailable"))?
            .entry(key.into())
            .or_default()
            .clone()
    } else {
        Arc::new(Mutex::new(None))
    };
    let mut state = slot
        .try_lock()
        .map_err(|_| anyhow::anyhow!("This Copilot reply is already running"))?;
    let result = (|| {
        let follow = state
            .as_ref()
            .and_then(|live| live.follows(config, messages, system, options));
        if let Some((results, extra)) = follow {
            state
                .as_mut()
                .context("Copilot live reply disappeared")?
                .resume(results, extra, options.vision.unwrap_or(true))?;
        } else {
            *state = None;
            let mut live = Live::start(config, messages, system, options, key.is_some(), cancel)?;
            live.create(messages, system, options, cancel)?;
            *state = Some(live);
        }
        let live = state
            .as_mut()
            .context("Copilot live reply is unavailable")?;
        let result = read_step(live, &mut on_delta, cancel)?;
        live.at = messages.len();
        if result["finishReason"] == "tool_calls"
            && !live.closed
            && let Some(key) = key
        {
            live.hold(key);
        }
        Ok(result)
    })();
    let retained = result
        .as_ref()
        .is_ok_and(|value: &Value| value["finishReason"] == "tool_calls")
        && state.as_ref().is_some_and(|live| !live.closed)
        && key.is_some();
    if !retained {
        *state = None;
    }
    drop(state);
    if !retained && let Some(key) = key {
        release(key);
    }
    result
}

fn read_step(
    live: &mut Live,
    on_delta: &mut impl FnMut(String),
    cancel: &AtomicBool,
) -> Result<Value> {
    let mut result =
        json!({"content":"","reasoning":"","toolCalls":[],"finishReason":null,"usage":null});
    let mut expected = BTreeSet::new();
    let mut content_delta = false;
    let mut reasoning_delta = false;
    let mut settle = None;
    let mut idle = false;
    loop {
        if cancel.load(Ordering::Acquire) {
            bail!("Request cancelled");
        }
        if let Some((method, _)) = live
            .pending
            .values()
            .find(|(_, until)| *until <= Instant::now())
        {
            bail!("Copilot CLI request timed out ({method})");
        }
        if idle && live.pending.is_empty() {
            break;
        }
        if !idle
            && live.pending.is_empty()
            && settle.is_some_and(|at: Instant| at.elapsed() >= Duration::from_millis(200))
        {
            result["finishReason"] = json!("tool_calls");
            break;
        }
        let message = match live.runtime.replies.recv_timeout(Duration::from_millis(25)) {
            Ok(Ok(message)) => message,
            Ok(Err(error)) => bail!("Copilot CLI disconnected: {error}"),
            Err(mpsc::RecvTimeoutError::Timeout) => continue,
            Err(mpsc::RecvTimeoutError::Disconnected) => bail!("Copilot CLI disconnected"),
        };
        if message.get("method").is_none() {
            let awaited = message["id"]
                .as_u64()
                .and_then(|id| live.pending.remove(&id))
                .is_some();
            if awaited && let Some(error) = message.get("error") {
                bail!(
                    "{}",
                    redacted(
                        error["message"].as_str().unwrap_or("Copilot CLI RPC error"),
                        &live.runtime.secret
                    )
                );
            }
            continue;
        }
        if idle {
            continue;
        }
        let params = &message["params"];
        let method = message["method"].as_str().unwrap_or("");
        if params["sessionId"] != live.id {
            if message.get("id").is_some() {
                live.response(
                    message["id"].clone(),
                    json!({"result":{"kind":"denied-by-rules"}}),
                )?;
            }
            continue;
        }
        if method == "permission.request" {
            let permission = params.get("permissionRequest").unwrap_or(params);
            let name = permission["toolName"]
                .as_str()
                .or_else(|| permission["name"].as_str())
                .unwrap_or("");
            live.response(message["id"].clone(),json!({"result":{"kind":if live.names.contains(name){"approved"}else{"denied-by-rules"}}}))?;
            continue;
        }
        let event = if method == "session.event" {
            params.get("event").unwrap_or(params)
        } else {
            params
        };
        let kind = if method == "tool.call" {
            "external_tool.requested"
        } else {
            event["type"].as_str().unwrap_or("")
        };
        let data = if method == "tool.call" {
            params
        } else {
            &event["data"]
        };
        if event
            .get("agentId")
            .is_some_and(|id| !id.is_null() && id != "")
        {
            continue;
        }
        match kind {
            "assistant.message_delta" | "assistant.reasoning_delta" => {
                if let Some(text) = data["deltaContent"].as_str().filter(|s| !s.is_empty()) {
                    let content = kind == "assistant.message_delta";
                    let field = if content {
                        content_delta = true;
                        "content"
                    } else {
                        reasoning_delta = true;
                        "reasoning"
                    };
                    append(&mut result, field, text);
                    if content {
                        on_delta(text.into());
                    }
                }
            }
            "assistant.message" => {
                if !content_delta
                    && let Some(text) = data["content"].as_str().filter(|s| !s.is_empty())
                {
                    append(&mut result, "content", text);
                    on_delta(text.into());
                }
                if !reasoning_delta
                    && let Some(text) = data["reasoningText"].as_str().filter(|s| !s.is_empty())
                {
                    append(&mut result, "reasoning", text);
                }
                for call in data["toolRequests"].as_array().into_iter().flatten() {
                    let id = call["toolCallId"]
                        .as_str()
                        .or_else(|| call["id"].as_str())
                        .unwrap_or("");
                    let name = call["name"].as_str().unwrap_or("");
                    if !id.is_empty() && live.names.contains(name) {
                        expected.insert(id.to_owned());
                    }
                    if !live.keep {
                        add_call(&mut result, id, name, &call["arguments"]);
                    }
                }
            }
            "tool.requested" => add_call(
                &mut result,
                data["toolCallId"].as_str().unwrap_or(""),
                data["toolName"].as_str().unwrap_or(""),
                &data["arguments"],
            ),
            "external_tool.requested" => {
                if data["hasHandler"] == false {
                    continue;
                }
                let id = data["toolCallId"].as_str().unwrap_or("");
                let name = data["toolName"].as_str().unwrap_or("");
                if !live.names.contains(name) {
                    if method == "tool.call" {
                        live.response(message["id"].clone(),json!({"textResultForLlm":format!("Error: {name} is not a tool this session offered."),"resultType":"failure"}))?;
                    }
                    continue;
                }
                add_call(&mut result, id, name, &data["arguments"]);
                if live.keep {
                    if !id.is_empty() {
                        let answer = if method == "tool.call" {
                            Answer::Rpc(message["id"].clone())
                        } else {
                            Answer::Pending(data["requestId"].as_str().unwrap_or("").into())
                        };
                        if !live.waiting.contains_key(id) {
                            live.order.push(id.into());
                        }
                        live.waiting.insert(id.into(), Waiting { answer });
                    }
                } else if method == "tool.call" {
                    live.response(message["id"].clone(),json!({"textResultForLlm":"Tool call handed off to Scoria.","resultType":"success"}))?;
                } else if data.get("requestId").is_some() {
                    live.send("session.tools.handlePendingToolCall",json!({"sessionId":live.id,"requestId":data["requestId"],"result":"Tool call handed off to Scoria."}))?;
                }
            }
            "external_tool.completed" => {
                if live.waiting.values().any(
                    |call| matches!(&call.answer,Answer::Pending(id) if data["requestId"]==*id),
                ) {
                    bail!("GitHub Copilot ended a tool call before its result came");
                }
            }
            "permission.requested" => {
                if data.get("requestId").is_some() && data["resolvedByHook"] != true {
                    let permission = &data["permissionRequest"];
                    let name = permission["toolName"]
                        .as_str()
                        .or_else(|| permission["name"].as_str())
                        .unwrap_or("");
                    live.send("session.permissions.handlePendingPermissionRequest",json!({"sessionId":live.id,"requestId":data["requestId"],"result":{"kind":if live.names.contains(name){"approved"}else{"denied-by-rules"}}}))?;
                }
            }
            "assistant.usage" => {
                let input = data["inputTokens"].as_u64().unwrap_or(0);
                let output = data["outputTokens"].as_u64().unwrap_or(0);
                if input > 0 || output > 0 {
                    if result["usage"].is_null() {
                        result["usage"] = json!({"prompt_tokens":0,"completion_tokens":0,"total_tokens":0,"cached_tokens":0,"written_tokens":0});
                    }
                    for (field, value) in [
                        ("prompt_tokens", input),
                        ("completion_tokens", output),
                        ("total_tokens", input.saturating_add(output)),
                        (
                            "cached_tokens",
                            data["cacheReadTokens"].as_u64().unwrap_or(0),
                        ),
                        (
                            "written_tokens",
                            data["cacheWriteTokens"].as_u64().unwrap_or(0),
                        ),
                    ] {
                        result["usage"][field] = json!(
                            result["usage"][field]
                                .as_u64()
                                .unwrap_or(0)
                                .saturating_add(value)
                        );
                    }
                }
                if let Some(reason) = data["finishReason"].as_str().filter(|s| !s.is_empty()) {
                    result["finishReason"] = json!(reason);
                }
                if data["contentFilterTriggered"] == true {
                    result["finishReason"] = json!("content_filter");
                }
            }
            "session.error" => bail!(
                "{}",
                redacted(
                    data["message"]
                        .as_str()
                        .unwrap_or("GitHub Copilot returned an error"),
                    &live.runtime.secret
                )
            ),
            "session.idle" => {
                live.closed = true;
                if data["aborted"] == true {
                    bail!("Request cancelled");
                }
                idle = true;
            }
            _ => {
                if message.get("id").is_some() {
                    live.runtime.write(&json!({"jsonrpc":"2.0","id":message["id"],"error":{"code":-32601,"message":format!("Method not found: {method}")}}))?;
                }
            }
        }
        if live.keep
            && !live.waiting.is_empty()
            && expected.iter().all(|id| live.waiting.contains_key(id))
        {
            settle = Some(Instant::now());
        }
    }
    if result["finishReason"] == "length" {
        result["toolCalls"] = json!([]);
    }
    if !["stop", "tool_calls", "length", "content_filter"]
        .iter()
        .any(|reason| result["finishReason"] == *reason)
    {
        result["finishReason"] = json!(if result["toolCalls"]
            .as_array()
            .is_some_and(|calls| !calls.is_empty())
        {
            "tool_calls"
        } else {
            "stop"
        });
    }
    Ok(result)
}
fn append(result: &mut Value, field: &str, text: &str) {
    let value = result[field].as_str().unwrap_or("").to_owned() + text;
    result[field] = json!(value);
}
fn add_call(result: &mut Value, id: &str, name: &str, args: &Value) {
    if name.is_empty() {
        return;
    }
    let calls = result["toolCalls"].as_array_mut();
    if let Some(calls) = calls
        && !calls.iter().any(|call| call["id"] == id)
    {
        calls.push(json!({"id":if id.is_empty(){format!("call_{}",calls.len()+1)}else{id.into()},"type":"function","function":{"name":name,"arguments":if let Some(text)=args.as_str(){text.into()}else if args.is_null(){"{}".into()}else{args.to_string()}}}));
    }
}
fn image_data(part: &Value) -> Option<(&str, &str)> {
    let data = part["image_url"]["url"].as_str()?.strip_prefix("data:")?;
    let (mime, data) = data.split_once(";base64,")?;
    if mime.is_empty() || mime.contains([',', ';']) {
        None
    } else {
        Some((mime, data))
    }
}
fn content_text(
    content: &Value,
    vision: bool,
    attachments: &mut Vec<Value>,
    images: bool,
) -> String {
    if let Some(text) = content.as_str() {
        return text.into();
    }
    content
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|part| {
            if part["type"] == "image_url" {
                if vision
                    && images
                    && let Some((mime, data)) = image_data(part)
                {
                    let extension = mime
                        .split('/')
                        .nth(1)
                        .unwrap_or("png")
                        .chars()
                        .filter(|c| c.is_ascii_alphanumeric())
                        .collect::<String>();
                    let name = format!("image-{}.{}", attachments.len() + 1, extension);
                    attachments.push(
                        json!({"type":"blob","data":data,"mimeType":mime,"displayName":name}),
                    );
                    Some(format!("[Attached image: {name}]"))
                } else {
                    Some(NO_VISION.into())
                }
            } else {
                part["text"]
                    .as_str()
                    .filter(|text| !text.is_empty())
                    .map(str::to_owned)
            }
        })
        .collect::<Vec<_>>()
        .join("\n")
}
pub fn format_messages(messages: &[Value], vision: bool) -> Value {
    let mut systems = Vec::new();
    let mut turns = Vec::new();
    let mut names = BTreeMap::new();
    let mut attachments = Vec::new();
    for message in messages {
        if message["role"] == "system" {
            let text = content_text(&message["content"], false, &mut Vec::new(), false);
            if !text.is_empty() {
                systems.push(text);
            }
        } else {
            if message["role"] == "assistant" {
                for call in message["tool_calls"].as_array().into_iter().flatten() {
                    if let (Some(id), Some(name)) =
                        (call["id"].as_str(), call["function"]["name"].as_str())
                    {
                        names.insert(id, name);
                    }
                }
            }
            turns.push(message);
        }
    }
    let mut split = turns.len();
    if let Some(last) = turns.last()
        && (last["role"] == "tool" || last["role"] == "user")
    {
        while split > 0 && turns[split - 1]["role"] == last["role"] {
            split -= 1;
        }
    }
    let mut history = Vec::new();
    for message in &turns[..split] {
        let content = message["content"].as_str().unwrap_or("");
        match message["role"].as_str().unwrap_or("") {
            "user" => history.push(format!(
                "User:\n{}",
                content_text(&message["content"], false, &mut Vec::new(), false)
            )),
            "assistant" => {
                let mut parts = Vec::new();
                if !content.is_empty() {
                    parts.push(content.into());
                }
                for call in message["tool_calls"].as_array().into_iter().flatten() {
                    parts.push(format!(
                        "[Tool Call id={} name={} args={}]",
                        call["id"].as_str().unwrap_or(""),
                        call["function"]["name"].as_str().unwrap_or(""),
                        call["function"]["arguments"]
                            .as_str()
                            .filter(|s| !s.is_empty())
                            .unwrap_or("{}")
                    ));
                }
                if !parts.is_empty() {
                    history.push(format!("Assistant:\n{}", parts.join("\n")));
                }
            }
            "tool" => history.push(format!(
                "Tool Result ({}, id={}):\n{content}",
                names
                    .get(message["tool_call_id"].as_str().unwrap_or(""))
                    .copied()
                    .unwrap_or("tool"),
                message["tool_call_id"].as_str().unwrap_or("")
            )),
            _ => {}
        }
    }
    if !history.is_empty() {
        systems.push(format!("<conversation_history>\n{}\n</conversation_history>\nContinue the conversation naturally from the history above.",history.join("\n\n")));
    }
    let current = &turns[split..];
    let prompt = if current.first().is_some_and(|m| m["role"] == "tool") {
        format!(
            "{}\n\nContinue based on the tool result(s) above.",
            current
                .iter()
                .map(|m| format!(
                    "[Tool Result ({}, id={})]\n{}",
                    names
                        .get(m["tool_call_id"].as_str().unwrap_or(""))
                        .copied()
                        .unwrap_or("tool"),
                    m["tool_call_id"].as_str().unwrap_or(""),
                    m["content"].as_str().unwrap_or("")
                ))
                .collect::<Vec<_>>()
                .join("\n\n")
        )
    } else {
        current
            .iter()
            .map(|m| content_text(&m["content"], vision, &mut attachments, true))
            .filter(|text| !text.is_empty())
            .collect::<Vec<_>>()
            .join("\n\n")
    };
    json!({"systemPrompt":systems.join("\n\n"),"prompt":if prompt.is_empty(){"…"}else{&prompt},"attachments":attachments})
}
fn tool_result(message: &Value, extra: &[Value], vision: bool) -> Value {
    let mut binary = Vec::new();
    let mut text = Vec::new();
    for message in std::iter::once(message).chain(extra) {
        if let Some(content) = message["content"].as_str() {
            if !content.is_empty() {
                text.push(content.to_owned());
            }
        } else {
            let mut lines: Vec<String> = Vec::new();
            for part in message["content"].as_array().into_iter().flatten() {
                if part["type"] == "image_url" {
                    if vision && let Some((mime, data)) = image_data(part) {
                        binary.push(json!({"type":"image","data":data,"mimeType":mime}));
                        lines.push("[Image attached]".into());
                    } else {
                        lines.push(NO_VISION.into());
                    }
                } else if let Some(text) = part["text"].as_str() {
                    lines.push(text.into());
                }
            }
            let lines = lines.join("\n");
            if !lines.is_empty() {
                text.push(lines);
            }
        }
    }
    let mut result = json!({"textResultForLlm":if text.is_empty(){"(no output)".into()}else{text.join("\n\n")},"resultType":"success"});
    if !binary.is_empty() {
        result["binaryResultsForLlm"] = json!(binary);
    }
    result
}
