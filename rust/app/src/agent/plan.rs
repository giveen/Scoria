//! Live plan orchestration. Persisted plan snapshots stay on assistant messages;
//! the app owns a per-conversation proof journal and work counters across turns.
use super::{AgentContext, AgentEvent, rules::LoopRules};
use crate::{
    js_value,
    plan::{self, proof::Journal},
};
use anyhow::{Context, Result, ensure};
use serde_json::{Value, json};
use std::{
    path::Path,
    sync::{
        Arc, Mutex, OnceLock,
        atomic::{AtomicBool, Ordering},
    },
    time::{Duration, Instant},
};

#[derive(Clone)]
pub struct PlanState {
    pub work: Value,
    pub journal: Journal,
    watching: bool,
}
impl Default for PlanState {
    fn default() -> Self {
        Self {
            work: json!({}),
            journal: Journal::default(),
            watching: false,
        }
    }
}
pub struct ProofRequest<'a> {
    pub journal: &'a mut Journal,
    pub step: &'a Value,
    pub context: plan::proof::GateContext<'a>,
}
/// Off-UI worker callback. It must own and cancel/join any effect it starts;
/// the borrowed request cannot escape. Returning never authorizes tool effects.
pub type ProofHandler = Arc<dyn for<'a> Fn(ProofRequest<'a>) -> Result<Value> + Send + Sync>;
#[derive(Clone)]
pub struct PlanContext {
    /// Validated application conversation identity, never tool arguments.
    pub chat: String,
    pub command_owner: Arc<OnceLock<crate::commands::servers::Owner>>,
    pub state: Arc<Mutex<PlanState>>,
    pub proof: Option<ProofHandler>,
    pub vision: bool,
}
impl Default for PlanContext {
    fn default() -> Self {
        Self {
            chat: String::new(),
            command_owner: Arc::new(OnceLock::new()),
            state: Arc::new(Mutex::new(PlanState {
                work: json!({}),
                ..Default::default()
            })),
            proof: None,
            vision: true,
        }
    }
}
impl PlanContext {
    /// Initializes one opaque command principal across this conversation's turns.
    /// Only admitted listeners pin state; this cell lives outside the journal
    /// so the registry cannot form a strong ownership cycle through that state.
    pub fn bind_commands(&self) -> Result<Option<crate::commands::servers::Owner>> {
        if self.chat.is_empty() {
            return Ok(None);
        }
        let _guard = self
            .state
            .lock()
            .map_err(|_| anyhow::anyhow!("Plan state is unavailable"))?;
        if self.command_owner.get().is_none() {
            let erased: Arc<dyn crate::commands::servers::KeepAlive> = self.state.clone();
            let owner = crate::commands::shared()
                .server_owner_with_pin(self.chat.clone(), Arc::downgrade(&erased))?;
            let _ = self.command_owner.set(owner);
        }
        let owner = self.command_owner.get().cloned();
        ensure!(
            owner
                .as_ref()
                .is_some_and(|owner| owner.chat() == self.chat && owner.active()),
            "Conversation command owner is stale"
        );
        Ok(owner)
    }
    pub fn revoke_commands(&self) {
        if let Some(owner) = self.command_owner.get() {
            owner.revoke();
        }
    }
}
fn asset() -> &'static Value {
    static ASSET: std::sync::OnceLock<Value> = std::sync::OnceLock::new();
    ASSET.get_or_init(|| {
        serde_json::from_str(include_str!("../../../assets/live-plan.json"))
            .expect("recorded live plan asset")
    })
}
pub fn schema() -> Value {
    asset()["schema"].clone()
}
pub fn idle_context_limit() -> usize {
    asset()["idleContexts"]
        .as_u64()
        .expect("Source warm chat limit") as usize
}
pub(super) fn image_step(images: &[Value]) -> Result<Value> {
    let mut content = vec![json!({"type":"text","text":note("images")})];
    for image in images {
        let label = image["label"]
            .as_str()
            .context("Plan proof image has no label")?;
        let url = image["url"]
            .as_str()
            .filter(|s| !s.is_empty())
            .context("Plan proof image has no URL")?;
        content.push(json!({"type":"text","text":label}));
        content.push(json!({"type":"image_url","image_url":{"url":url}}));
    }
    Ok(json!({"role":"user","content":content,"nativeAgentNote":true}))
}
fn note(key: &str) -> String {
    asset()["text"][key].as_str().unwrap_or_default().into()
}
pub fn latest(messages: &[Value]) -> Option<(usize, &Value)> {
    messages
        .iter()
        .enumerate()
        .rev()
        .find_map(|(i, m)| js_value::truthy(&m["plan"]).then_some((i, &m["plan"])))
}
pub fn view(messages: &[Value], running: bool, asking: bool, approving: bool) -> Option<Value> {
    let (at, plan) = latest(messages)?;
    let after = messages[at + 1..]
        .iter()
        .any(|m| m["role"] == "user" && m["nativeAgentNote"] != true);
    let finished = plan::finished(plan);
    if finished && after {
        return None;
    }
    Some(
        json!({"plan":plan,"finished":finished,"running":running,"waiting":asking||approving||(js_value::truthy(&plan["wait"])&&!after)}),
    )
}
pub fn seen(messages: &[Value]) -> String {
    let head = note("plan");
    for message in messages.iter().rev() {
        if message["role"] == "user"
            && let Some(content) = message["content"].as_str()
            && content.starts_with(&head)
        {
            return content.get(head.len() + 1..).unwrap_or_default().into();
        }
        if message["role"] == "tool" {
            let seen = plan::seen(&message["content"]);
            if !seen.is_empty() {
                return seen;
            }
        }
    }
    String::new()
}
/// Original PlanIsland.seen labels, using the caller's current localization.
pub fn proof_seen(step: &Value, translate: impl Fn(&str, &Value) -> String) -> String {
    let params = |key: &str, value: Option<&Value>| {
        let mut map = serde_json::Map::new();
        if let Some(value) = value {
            map.insert(key.into(), value.clone());
        }
        Value::Object(map)
    };
    let mut said = vec![];
    for item in step["saw"].as_array().into_iter().flatten() {
        let text = match item["k"].as_str().unwrap_or_default() {
            "check" => translate("proof.check", &params("command", item.get("command"))),
            "judged" => translate("proof.judged", &Value::Null),
            "site" => translate(
                if js_value::truthy(&item["errors"]) {
                    "proof.siteErrors"
                } else {
                    "proof.site"
                },
                &params("count", item.get("errors")),
            ),
            "read" | "shown" => translate(
                if item["k"] == "read" {
                    "proof.read"
                } else {
                    "proof.shown"
                },
                &params("file", item.get("file")),
            ),
            "page" => {
                let title = if js_value::truthy(&item["title"]) {
                    js_value::string(&item["title"])
                } else {
                    String::new()
                };
                if js_value::trim(&title).is_empty() {
                    String::new()
                } else {
                    translate("proof.page", &json!({"title":item["title"]}))
                }
            }
            "opened" => translate("proof.opened", &params("count", item.get("count"))),
            "files" => {
                let parts = [
                    ("added", "proof.filesNew"),
                    ("moved", "proof.filesMoved"),
                    ("changed", "proof.filesChanged"),
                    ("removed", "proof.filesRemoved"),
                ]
                .into_iter()
                .filter(|(key, _)| js_value::numeric(item.get(*key)).is_some_and(|n| n > 0.))
                .map(|(key, word)| translate(word, &params("count", item.get(key))))
                .collect::<Vec<_>>();
                if parts.is_empty() {
                    String::new()
                } else {
                    translate("proof.files", &json!({"list":parts.join(", ")}))
                }
            }
            "ran" => translate("proof.ran", &Value::Null),
            _ => String::new(),
        };
        if !text.is_empty() {
            said.push(text);
        }
    }
    if said.is_empty() && step["by"] == "word" {
        translate("proof.word", &Value::Null)
    } else {
        said.join(" · ")
    }
}
fn user_texts(messages: &[Value]) -> Vec<String> {
    let mut found = messages
        .iter()
        .filter(|m| m["role"] == "user" && m["nativeAgentNote"] != true)
        .filter_map(|m| m["text"].as_str().or_else(|| m["content"].as_str()))
        .filter(|s| !s.is_empty())
        .map(str::to_owned)
        .collect::<Vec<_>>();
    if found.len() > 6 {
        found.drain(..found.len() - 6);
    }
    found
}
pub fn judge_request(messages: &[Value]) -> String {
    let texts = user_texts(messages);
    texts[texts.len().saturating_sub(3)..].join("\n\n")
}
pub(super) struct LoopPlan<'a> {
    context: Option<&'a PlanContext>,
    current: Value,
    given: Vec<String>,
    planned: bool,
    nudged: bool,
    audited: bool,
    work: u64,
    returns: u8,
    waiting: bool,
}
impl<'a> LoopPlan<'a> {
    pub fn new(scope: &'a AgentContext, originals: &[Value]) -> Result<Self> {
        if let Some(context) = &scope.plans {
            context
                .state
                .lock()
                .map_err(|_| anyhow::anyhow!("Plan state lock poisoned"))?
                .work["planAnswered"] = json!(false);
        }
        Ok(Self {
            context: scope.plans.as_ref(),
            current: latest(originals)
                .map(|(_, plan)| plan.clone())
                .unwrap_or(Value::Null),
            given: user_texts(originals),
            planned: false,
            nudged: false,
            audited: false,
            work: 0,
            returns: 0,
            waiting: view(originals, false, false, false).is_some_and(|v| v["waiting"] == true),
        })
    }
    fn state(&self) -> Result<Option<std::sync::MutexGuard<'_, PlanState>>> {
        self.context
            .map(|context| {
                context
                    .state
                    .lock()
                    .map_err(|_| anyhow::anyhow!("Plan state lock poisoned"))
            })
            .transpose()
    }
    pub fn reminder(&self, history: &[Value]) -> String {
        if self.context.is_none() || plan::open(&self.current).is_empty() {
            return String::new();
        }
        let now = plan::lines(&self.current);
        if now == seen(history) {
            String::new()
        } else {
            format!("{}\n{now}", note("plan"))
        }
    }
    pub fn use_plan(
        &mut self,
        args: &Value,
        steps: &mut [Value],
        history: &mut [Value],
        cancel: &AtomicBool,
        hooks: &LoopRules<'_>,
        event: &mut impl FnMut(AgentEvent),
    ) -> Result<(String, Vec<Value>)> {
        ensure!(!cancel.load(Ordering::Acquire), "Request cancelled");
        let Some(context) = self.context else {
            return Ok((
                "Error: the plan is unavailable in this context.".into(),
                vec![],
            ));
        };
        let mut state = context
            .state
            .lock()
            .map_err(|_| anyhow::anyhow!("Plan state lock poisoned"))?;
        let work = json!({"work":state.work["planWork"],"check":state.work["planCheck"],"answered":state.work["planAnswered"]});
        let now = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)?
            .as_millis()
            .min(u64::MAX as u128) as u64;
        let mut got = plan::apply(&self.current, args, &work, now)?;
        if !js_value::truthy(&got["plan"]) {
            return Ok((got["text"].as_str().unwrap_or_default().into(), vec![]));
        }
        let next = &got["plan"];
        if let Some(refusal) = task_rules(args, next, hooks, event)? {
            return Ok((refusal, vec![]));
        }
        if args["action"] == "done" && !plan::open(&self.current).is_empty() {
            let Some(proof) = &context.proof else {
                return Ok(("Error: the app cannot verify this plan step because its proof reader is unavailable. Leave the step open.".into(),vec![]));
            };
            if !state.watching {
                state.journal.begin();
                state.watching = true;
            }
            let texts = steps
                .iter()
                .filter(|m| m["role"] == "assistant")
                .filter_map(|m| m["content"].as_str())
                .chain(
                    next["steps"]
                        .as_array()
                        .into_iter()
                        .flatten()
                        .filter_map(|s| s["proof"].as_str()),
                )
                .map(str::to_owned)
                .collect::<Vec<_>>();
            let gate = proof(ProofRequest {
                journal: &mut state.journal,
                step: &args["step"],
                context: plan::proof::GateContext {
                    last: plan::finished(next),
                    texts: &texts,
                    given: &self.given,
                    vision: context.vision,
                    cancel,
                    deadline: Instant::now() + Duration::from_secs(120),
                },
            })?;
            ensure!(!cancel.load(Ordering::Acquire), "Request cancelled");
            if js_value::truthy(&gate["refuse"]) {
                return Ok((
                    js_value::string(&gate["refuse"]),
                    gate["images"].as_array().cloned().unwrap_or_default(),
                ));
            }
            ensure!(
                gate["by"].is_string() && gate["saw"].is_array(),
                "Plan proof reader returned no verified verdict; the step remains open"
            );
            let n = js_value::numeric(args.get("step")).context("Plan step number is missing")?
                as usize;
            got["plan"]["steps"][n - 1]["by"] = gate["by"].clone();
            got["plan"]["steps"][n - 1]["saw"] = gate["saw"].clone();
        }
        self.current = got["plan"].clone();
        self.planned = true;
        self.waiting = args["action"] == "wait";
        for messages in [steps, history] {
            let reply = messages
                .iter_mut()
                .rev()
                .find(|m| m["role"] == "assistant")
                .context("Plan tool has no owning assistant reply")?;
            reply["plan"] = self.current.clone();
        }
        if args["action"] == "start" {
            state.work = json!({"planWork":0,"planCheck":null,"planAnswered":false});
            state.journal.begin();
            state.watching = true;
        }
        if args["action"] == "done" {
            state.work["planWork"] =
                json!((js_value::numeric(state.work.get("planWork")).unwrap_or(0.) - 1.).max(0.));
            state.journal.closed();
        }
        Ok((got["text"].as_str().unwrap_or_default().into(), vec![]))
    }
    pub fn servers(&mut self, ports: &[u16]) -> Result<()> {
        if !ports.is_empty()
            && !plan::open(&self.current).is_empty()
            && let Some(mut state) = self.state()?
        {
            if !state.watching {
                state.journal.begin();
                state.watching = true;
            }
            state.journal.note(
                &ports
                    .iter()
                    .map(|port| json!({"kind":"server","port":port}))
                    .collect::<Vec<_>>(),
            );
        }
        Ok(())
    }
    pub fn observe(
        &mut self,
        name: &str,
        args: &Value,
        output: &Value,
        wire: &str,
        cwd: &Path,
        worked: bool,
    ) -> Result<()> {
        if self.context.is_none() {
            return Ok(());
        }
        let text = proof_text(name, output, wire);
        let worked = worked
            && !plan::js_regex(r"^Error\b", false, false).is_match(&text)
            && !asset()["undone"].as_array().unwrap().contains(&json!(text));
        let mut counted = false;
        if let Some(mut state) = self.state()? {
            counted = plan::saw(
                &mut state.work,
                &json!({"name":name,"args":js_value::json_stringify(args),"shell":name==crate::commands::shell_name(),"output":text,"worked":worked}),
            );
            if !plan::open(&self.current).is_empty() {
                if !state.watching {
                    state.journal.begin();
                    state.watching = true;
                }
                let events = plan::proof::read(
                    name,
                    args,
                    &json!(text),
                    |shown| {
                        let path = Path::new(shown);
                        json!(crate::tools::lexical(&if path.is_absolute() {
                            path.into()
                        } else {
                            cwd.join(path)
                        }))
                    },
                    worked,
                    crate::commands::shell_name(),
                    true,
                );
                if let Some(events) = events.as_array() {
                    state.journal.note(events);
                } else {
                    state.journal.note(&[events]);
                }
            }
        }
        if counted {
            self.work += 1;
        }
        Ok(())
    }
    pub fn nudge(&mut self) -> String {
        if self.context.is_none()
            || self.nudged
            || self.planned
            || self.work < 6
            || !plan::open(&self.current).is_empty()
        {
            String::new()
        } else {
            self.nudged = true;
            note("planNudge")
        }
    }
    pub fn ending(
        &mut self,
        answer: &str,
        audit_text: &str,
        finish: &str,
        quiet: bool,
        cancel: &AtomicBool,
    ) -> Result<String> {
        if self.context.is_none() {
            return Ok(String::new());
        }
        let open = plan::open(&self.current);
        if !open.is_empty()
            && plan::answer(&json!(answer))
            && let Some(mut state) = self.state()?
        {
            state.work["planAnswered"] = json!(true);
        }
        if quiet
            || cancel.load(Ordering::Acquire)
            || matches!(
                finish,
                "length" | "content_filter" | "insufficient_system_resource"
            )
        {
            return Ok(String::new());
        }
        if !open.is_empty() && self.returns < 2 && !self.waiting {
            self.returns += 1;
            let list = self.current["steps"]
                .as_array()
                .unwrap()
                .iter()
                .enumerate()
                .filter(|(_, s)| s["state"] == "open")
                .map(|(i, s)| format!("{}. {}", i + 1, js_value::string(&s["text"])))
                .collect::<Vec<_>>()
                .join("; ");
            let answered = self
                .state()?
                .is_some_and(|state| js_value::truthy(&state.work["planAnswered"]));
            return Ok(
                note(if answered { "planAnswered" } else { "planBack" }).replace("{list}", &list)
            );
        }
        if !self.audited && self.planned && plan::finished(&self.current) {
            self.audited = true;
            if let Some(state) = self.state()?
                && state.watching
            {
                return Ok(plan::proof::audit(&state.journal, audit_text, &self.given));
            }
        }
        Ok(String::new())
    }
}
fn proof_text(name: &str, output: &Value, wire: &str) -> String {
    let original = output
        .as_str()
        .map(str::to_owned)
        .unwrap_or_else(|| serde_json::to_string(output).unwrap_or_default());
    if !wire.starts_with(&original) {
        return wire.into();
    }
    if let Some(error) = output.get("error") {
        return format!("Error: {}", js_value::string(error));
    }
    if matches!(name, "run_bash" | "run_zsh" | "run_powershell" | "git")
        && let Some(code) = output.get("code")
    {
        return format!(
            "Exit code {}\n{}",
            js_value::string(code),
            output["output"].as_str().unwrap_or_default()
        );
    }
    output["text"].as_str().unwrap_or(wire).into()
}
fn task_rules(
    args: &Value,
    next: &Value,
    hooks: &LoopRules<'_>,
    event: &mut impl FnMut(AgentEvent),
) -> Result<Option<String>> {
    let action = args["action"].as_str().unwrap_or_default();
    if !matches!(action, "start" | "add" | "done") {
        return Ok(None);
    }
    let event_name = if action == "done" {
        "TaskCompleted"
    } else {
        "TaskCreated"
    };
    let subjects = if action == "done" {
        let n = js_value::numeric(args.get("step")).unwrap_or(0.) as usize;
        vec![
            next["steps"][n.saturating_sub(1)]["text"]
                .as_str()
                .unwrap_or_default()
                .to_owned(),
        ]
    } else {
        args["steps"]
            .as_array()
            .into_iter()
            .flatten()
            .map(js_value::string)
            .collect()
    };
    for (k, subject) in subjects.iter().enumerate() {
        let id = if action == "done" {
            js_value::string(&args["step"])
        } else {
            (next["steps"]
                .as_array()
                .unwrap()
                .iter()
                .position(|s| s["text"] == subject.as_str())
                .map(|n| n + 1)
                .unwrap_or(k + 1))
            .to_string()
        };
        let got=hooks.fire(event_name,&json!({"task_subject":subject,"extra":{"task_id":id,"task_subject":subject,"task_description":if action=="done"{args.get("proof").filter(|v|js_value::truthy(v)).map(js_value::string).unwrap_or_default()}else{String::new()}}}),event)?;
        if let Some(got) = got
            && got.outcome.block
        {
            let names = got
                .acted
                .iter()
                .filter(|item| js_value::truthy(&item["block"]))
                .map(|item| format!("“{}”", item["name"].as_str().unwrap_or_default()))
                .collect::<Vec<_>>()
                .join(", ");
            return Ok(Some(format!(
                "Error: the user's rule {names} does not let this plan step {} yet: {}",
                if action == "done" {
                    "close"
                } else {
                    "be added"
                },
                if got.outcome.block_reason.is_empty() {
                    "no reason given"
                } else {
                    &got.outcome.block_reason
                }
            )));
        }
    }
    Ok(None)
}
