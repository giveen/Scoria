//! Pure conversation-local state. Clocks and effects belong to the caller.
use super::{SOURCE, limit, note};
use crate::js_value::{self, string, truthy};
use anyhow::{Context, Result, ensure};
use serde_json::{Map, Value, json};
pub fn words(value: &Value) -> String {
    if !truthy(value) {
        String::new()
    } else {
        crate::ask_user::normalize_text(&string(value))
    }
}
pub fn short(value: &Value, most: usize) -> String {
    let one = words(value);
    let units = one.encode_utf16().count();
    if units > most {
        format!(
            "{}…",
            crate::plan::prefix(
                &one,
                if most == 0 {
                    units.saturating_sub(1)
                } else {
                    most - 1
                }
            )
        )
    } else {
        one
    }
}
pub fn wait_seconds(value: Option<&Value>) -> f64 {
    js_value::numeric(value)
        .filter(|seconds| *seconds != 0. && !seconds.is_nan())
        .unwrap_or(limit("wait"))
        .clamp(5., limit("longest"))
}
fn defaulted(value: &Value, default: Value) -> Value {
    if truthy(value) {
        value.clone()
    } else {
        default
    }
}
fn joined(values: &[Value], separator: &str) -> String {
    values
        .iter()
        .map(|value| {
            if value.is_null() {
                String::new()
            } else {
                string(value)
            }
        })
        .collect::<Vec<_>>()
        .join(separator)
}
fn plain(content: &Value) -> Result<String> {
    if let Some(text) = content.as_str() {
        return Ok(text.into());
    }
    if !truthy(content) {
        return Ok(String::new());
    }
    let parts = content
        .as_array()
        .context("Helper content must be text or multimodal parts")?;
    Ok(joined(
        &parts
            .iter()
            .filter(|part| part["type"] == "text")
            .map(|part| part["text"].clone())
            .collect::<Vec<_>>(),
        "\n",
    ))
}
pub fn transcript(messages: &[Value]) -> Result<Vec<String>> {
    let mut out = vec![];
    for message in messages.iter().skip(1) {
        if message["role"] == "user" {
            out.push(format!(
                "Main agent or app: {}",
                plain(&message["content"])?
            ));
        } else if message["role"] == "tool" {
            out.push(format!("[Result] {}", plain(&message["content"])?));
        } else if message["role"] == "assistant" {
            if truthy(&message["content"]) {
                out.push(format!("Helper: {}", plain(&message["content"])?));
            }
            if truthy(&message["tool_calls"]) {
                for call in message["tool_calls"]
                    .as_array()
                    .context("Helper tool calls must be an array")?
                {
                    let function = call
                        .get("function")
                        .context("Helper tool call has no function")?;
                    let name = function
                        .get("name")
                        .map(string)
                        .unwrap_or_else(|| "undefined".into());
                    out.push(format!(
                        "[Tool {name}] {}",
                        string(&defaulted(&function["arguments"], json!("")))
                    ));
                }
            }
        }
    }
    Ok(out)
}
#[derive(Clone, Debug)]
pub struct Helper {
    data: Value,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Finish {
    Done,
    Stopped,
    Failed,
}
impl Finish {
    fn name(self) -> &'static str {
        match self {
            Self::Done => "done",
            Self::Stopped => "stopped",
            Self::Failed => "failed",
        }
    }
}

#[derive(Clone, Debug, Default)]
pub struct Conversation {
    pub(super) helpers: Vec<Helper>,
    sequence: u64,
    pub held: bool,
}
#[derive(Clone, Copy, Debug, Default)]
pub struct WakeGuard {
    pub turn_active: bool,
    pub record_exists: bool,
    pub chat_exists: bool,
    pub unlocked: bool,
    pub agent: bool,
    pub model_ready: bool,
}
#[derive(Clone, Debug, Default)]
pub struct Action {
    pub reply: String,
    pub launch: Option<String>,
    pub interrupt: Option<String>,
}
impl Action {
    fn reply(reply: impl Into<String>) -> Self {
        Self {
            reply: reply.into(),
            ..Default::default()
        }
    }
}
impl Conversation {
    /// Pure state transition for an owning runner. This grants no tool effects.
    pub fn finish(
        &mut self,
        id: &str,
        state: Finish,
        final_text: Option<&str>,
        error: Option<&str>,
        now: u64,
    ) -> bool {
        let Some(helper) = self.get_mut(id) else {
            return false;
        };
        helper.finish(state, final_text, error, now);
        true
    }
    pub fn restore(items: &[Value], now: u64) -> Result<Self> {
        let mut out = Self::default();
        for item in items {
            let helper = Helper::restore(item, now)?;
            ensure!(
                helper.title().is_some() && helper.data["task"].is_string(),
                "Stored helper title and task must be text"
            );
            ensure!(
                matches!(
                    helper.data["state"].as_str(),
                    Some("done" | "stopped" | "failed")
                ),
                "Stored helper state is invalid"
            );
            let id = helper.id().context("Stored helper id must be text")?;
            let sequence = id
                .strip_prefix('h')
                .context("Stored helper id is invalid")?
                .parse::<u64>()?;
            ensure!(sequence < u64::MAX, "Stored helper sequence is exhausted");
            out.sequence = out.sequence.max(sequence);
            if let Some(old) = out.helpers.iter_mut().find(|old| old.id() == helper.id()) {
                *old = helper;
            } else {
                out.helpers.push(helper);
            }
        }
        Ok(out)
    }
    pub fn helpers(&self) -> &[Helper] {
        &self.helpers
    }
    pub fn stored(&self) -> Vec<Value> {
        self.helpers.iter().map(Helper::stored).collect()
    }
    pub(crate) fn get_mut(&mut self, id: &str) -> Option<&mut Helper> {
        self.helpers
            .iter_mut()
            .find(|helper| helper.id() == Some(id))
    }
    pub fn get(&self, id: &str) -> Option<&Helper> {
        self.helpers.iter().find(|helper| helper.id() == Some(id))
    }
    pub fn working(&self) -> usize {
        self.helpers
            .iter()
            .filter(|helper| helper.working())
            .count()
    }
    pub fn unread(&self) -> bool {
        self.helpers.iter().any(Helper::unread)
    }
    pub fn wake_ready(&self, guard: WakeGuard) -> bool {
        !guard.turn_active
            && !self.held
            && self.working() == 0
            && guard.record_exists
            && guard.chat_exists
            && guard.unlocked
            && guard.agent
            && guard.model_ready
            && self.helpers.iter().any(|helper| {
                helper.unread()
                    && !SOURCE["by_user"]
                        .as_array()
                        .unwrap()
                        .contains(&helper.data["stoppedBy"])
            })
    }
    pub fn find(&self, value: &Value) -> Option<&Helper> {
        let key = words(value).to_lowercase();
        self.helpers.iter().find(|helper| {
            helper
                .title()
                .is_some_and(|title| title.to_lowercase() == key)
                || helper.id() == Some(key.as_str())
        })
    }
    pub fn list(&self, now: u64) -> String {
        if self.helpers.is_empty() {
            "You have no helpers.".into()
        } else {
            self.helpers
                .iter()
                .map(|helper| helper.line(now))
                .collect::<Vec<_>>()
                .join("\n")
        }
    }
    pub fn spawn(&mut self, args: &Value, now: u64) -> Result<Action> {
        let title = short(
            if truthy(&args["task_name"]) {
                &args["task_name"]
            } else {
                &args["title"]
            },
            limit("title") as usize,
        );
        let task = string(&defaulted(&args["message"], json!("")));
        let task = js_value::trim(&task);
        if title.is_empty() || task.is_empty() {
            return Ok(Action::reply(
                "Error: spawn_agent needs task_name (a short name of the part, in the user's language) and message (the whole task for the helper).",
            ));
        }
        if self.working() >= limit("most") as usize {
            return Ok(Action::reply(format!(
                "Error: {} helpers are at work already, the most there can be at once: {}. Wait for one to finish (wait_agent), or do this part yourself.",
                limit("most"),
                self.helpers
                    .iter()
                    .filter(|helper| helper.working())
                    .map(|helper| format!("“{}”", helper.title().unwrap_or_default()))
                    .collect::<Vec<_>>()
                    .join(", ")
            )));
        }
        if self.find(&json!(title)).is_some() {
            return Ok(Action::reply(format!(
                "Error: there is a helper named “{title}” already. Give this one another name, or send that one more work with send_message."
            )));
        }
        self.sequence = self
            .sequence
            .checked_add(1)
            .context("Helper sequence is exhausted")?;
        let id = format!("h{}", self.sequence);
        self.helpers
            .push(Helper::new(&id, &title, task, self.sequence, now));
        Ok(Action {
            reply: format!(
                "Helper “{title}” started. It works on its own, at the same time as you, in the same folder, and goes on after your turn ends; the user sees it at work. Do your own part meanwhile (not its part). Its report comes to you by itself when it finishes: at your next step, or in a new turn the app starts for you once all your helpers have finished, if yours has ended by then. Wait for it with wait_agent only when your next step needs its result."
            ),
            launch: Some(id),
            interrupt: None,
        })
    }
    pub fn message(&mut self, args: &Value, now: u64) -> Action {
        let target = if truthy(&args["target"]) {
            &args["target"]
        } else {
            &args["task_name"]
        };
        let Some(found) = self.find(target) else {
            return Action::reply(format!(
                "Error: no helper is named “{}”. Your helpers: {}.",
                words(&args["target"]),
                if self.helpers.is_empty() {
                    "none".into()
                } else {
                    self.helpers
                        .iter()
                        .map(|helper| format!("“{}”", helper.title().unwrap_or_default()))
                        .collect::<Vec<_>>()
                        .join(", ")
                }
            ));
        };
        let id = found.id().unwrap().to_string();
        let title = found.title().unwrap().to_string();
        let text = string(&defaulted(&args["message"], json!("")));
        let text = js_value::trim(&text);
        if text.is_empty() {
            return Action::reply("Error: the message is empty.");
        }
        if found.working() {
            self.get_mut(&id).unwrap().queue(text, false);
            return Action::reply(format!("Sent: “{title}” reads it after its current step."));
        }
        if self.working() >= limit("most") as usize {
            return Action::reply(format!(
                "Error: {} helpers are at work already. Wait for one to finish first.",
                limit("most")
            ));
        }
        let helper = self.get_mut(&id).unwrap();
        let again = helper.data["state"] == "stopped";
        if again {
            let by = helper.data["stoppedBy"].as_str().unwrap_or_default();
            let resume = SOURCE["notes"]["resumed"]
                .get(by)
                .unwrap_or(&SOURCE["notes"]["resumed"][""])
                .clone();
            helper.append_message(json!({"role":"user","content":resume}));
        }
        helper.append_message(json!({"role":"user","content":note("fromAgent",&[("text",text)])}));
        for key in ["final", "error", "stoppedBy"] {
            helper.data[key] = json!("");
        }
        helper.data["reported"] = json!(false);
        helper.start(now);
        Action {
            reply: if again {
                format!(
                    "“{title}” goes on from where it stopped, with your message. Its report comes to you when it finishes."
                )
            } else {
                format!(
                    "“{title}” is at work again on your message. Its report comes to you when it finishes."
                )
            },
            launch: Some(id),
            interrupt: None,
        }
    }
    pub fn interrupt(&mut self, args: &Value) -> Action {
        let target = if truthy(&args["target"]) {
            &args["target"]
        } else {
            &args["task_name"]
        };
        let Some(found) = self.find(target) else {
            return Action::reply(format!(
                "Error: no helper is named “{}”.",
                words(&args["target"])
            ));
        };
        let id = found.id().unwrap().to_string();
        let title = found.title().unwrap().to_string();
        if !self.get_mut(&id).unwrap().stop_by("agent") {
            return Action::reply(format!("“{title}” is not at work."));
        }
        Action {
            reply: format!(
                "“{title}” is stopped. Its files stay as they are, and its conversation is kept: send it a message to have it go on."
            ),
            launch: None,
            interrupt: Some(id),
        }
    }
    pub fn news(&mut self, now: u64) -> Result<String> {
        let reports = self
            .helpers
            .iter_mut()
            .filter(|helper| helper.unread())
            .map(Helper::report)
            .collect::<Result<Vec<_>>>()?;
        if reports.is_empty() {
            return Ok(String::new());
        }
        let still = self
            .helpers
            .iter()
            .filter(|helper| helper.working())
            .map(|helper| helper.line(now))
            .collect::<Vec<_>>()
            .join("\n");
        Ok(note(
            if still.is_empty() {
                "reportsIdle"
            } else {
                "reports"
            },
            &[("text", &reports.join("\n\n")), ("still", &still)],
        ))
    }
    pub fn new_user(&mut self) {
        self.held = false;
        self.helpers.retain(|helper| {
            helper.working()
                || !truthy(&helper.data["reported"])
                || (helper.data["state"] == "stopped" && !truthy(&helper.data["spent"]))
        });
    }
    pub fn end_turn(&mut self) {
        for helper in &mut self.helpers {
            if helper.data["state"] == "stopped" && truthy(&helper.data["reported"]) {
                helper.data["spent"] = json!(true);
            }
        }
    }
    pub fn stop_all(&mut self, by: &str) -> Vec<String> {
        if by == "user" && !self.helpers.is_empty() {
            self.held = true;
        }
        self.helpers
            .iter_mut()
            .filter_map(|helper| helper.stop_by(by).then(|| helper.id().unwrap().to_string()))
            .collect()
    }
    pub fn tell(&mut self, id: &str, text: &str) -> bool {
        let text = js_value::trim(text);
        if text.is_empty() {
            return false;
        }
        let Some(helper) = self.get_mut(id).filter(|helper| helper.working()) else {
            return false;
        };
        helper.queue(text, true);
        let told = js_value::numeric(helper.data.get("told")).unwrap_or(0.);
        helper.data["told"] = json!(told + 1.);
        true
    }
}
impl Helper {
    pub(crate) fn stop_by(&mut self, by: &str) -> bool {
        if !self.working() {
            return false;
        }
        self.data["stoppedBy"] = json!(by);
        true
    }
    pub fn finish(
        &mut self,
        state: Finish,
        final_text: Option<&str>,
        error: Option<&str>,
        now: u64,
    ) {
        self.data["state"] = json!(state.name());
        self.data["ended"] = json!(now);
        self.data["deed"] = Value::Null;
        if let Some(text) = final_text {
            self.data["final"] = json!(text);
        }
        if let Some(error) = error {
            self.data["error"] = json!(crate::plan::prefix(&words(&json!(error)), 300));
        }
    }
    pub(crate) fn start(&mut self, now: u64) {
        self.data["state"] = json!("working");
        self.data["ended"] = json!(0);
        self.data["spent"] = json!(false);
        self.data["started"] = json!(now);
    }
    pub fn snapshot(&self) -> Value {
        self.data.clone()
    }
    pub fn id(&self) -> Option<&str> {
        self.data["id"].as_str()
    }
    pub fn title(&self) -> Option<&str> {
        self.data["title"].as_str()
    }
    pub fn working(&self) -> bool {
        self.data["state"] == "working"
    }
    pub fn unread(&self) -> bool {
        !self.working() && !truthy(&self.data["reported"])
    }
    pub fn messages(&self) -> &[Value] {
        self.data["messages"].as_array().unwrap()
    }
    pub fn restore(item: &Value, now: u64) -> Result<Self> {
        ensure!(item.is_object(), "Stored helper must be an object");
        let stopped = item["state"] == "working";
        let mut data = Map::new();
        for key in ["id", "title", "task"] {
            if let Some(value) = item.get(key) {
                data.insert(key.into(), value.clone());
            }
        }
        data.insert(
            "tone".into(),
            defaulted(&item["tone"], SOURCE["tones"][0].clone()),
        );
        if stopped {
            data.insert("state".into(), json!("stopped"));
        } else if let Some(value) = item.get("state") {
            data.insert("state".into(), value.clone());
        }
        data.insert(
            "stoppedBy".into(),
            if stopped {
                json!("restart")
            } else {
                defaulted(&item["stoppedBy"], json!(""))
            },
        );
        for key in ["started", "ended"] {
            data.insert(key.into(), defaulted(&item[key], json!(now)));
        }
        for key in ["final", "error"] {
            data.insert(key.into(), defaulted(&item[key], json!("")));
        }
        data.insert(
            "reported".into(),
            json!(!stopped && truthy(&item["reported"])),
        );
        data.insert("spent".into(), json!(truthy(&item["spent"])));
        for key in ["log", "messages"] {
            data.insert(
                key.into(),
                if item[key].is_array() {
                    item[key].clone()
                } else {
                    json!([])
                },
            );
        }
        let files = if truthy(&item["files"]) {
            item["files"]
                .as_array()
                .context("Stored helper files must be an array")?
                .clone()
        } else {
            vec![]
        };
        let mut unique = vec![];
        for file in files {
            if file.is_object() || file.is_array() || !unique.contains(&file) {
                unique.push(file);
            }
        }
        data.insert("files".into(), json!(unique));
        data.insert("compacted".into(), defaulted(&item["compacted"], json!(0)));
        for (key, value) in [
            ("conv", Value::Null),
            ("deed", Value::Null),
            ("inbox", json!([])),
            ("warned", json!(false)),
        ] {
            data.insert(key.into(), value);
        }
        Ok(Self {
            data: Value::Object(data),
        })
    }
    pub fn stored(&self) -> Value {
        let mut stored = Map::new();
        for key in [
            "id",
            "title",
            "task",
            "tone",
            "state",
            "stoppedBy",
            "started",
            "ended",
            "final",
            "error",
            "reported",
            "spent",
            "files",
            "log",
            "compacted",
        ] {
            if let Some(value) = self.data.get(key) {
                stored.insert(key.into(), value.clone());
            }
        }
        let messages=self.messages().iter().map(|message|{
            let Some(parts)=message["content"].as_array()else{return message.clone();};
            let mut message=message.clone();
            message["content"]=json!(parts.iter().map(|part|if part["type"]=="image_url"{json!({"type":"text","text":"[A picture the helper looked at was here.]"})}else{part.clone()}).collect::<Vec<_>>());message
        }).collect::<Vec<_>>();
        stored.insert("messages".into(), json!(messages));
        Value::Object(stored)
    }
    pub fn line(&self, now: u64) -> String {
        let deed = &self.data["deed"];
        let current = if truthy(deed) {
            format!(
                "{}{}",
                deed.get("verb")
                    .map(string)
                    .unwrap_or_else(|| "undefined".into()),
                if truthy(&deed["what"]) {
                    format!(" {}", string(&deed["what"]))
                } else {
                    String::new()
                }
            )
        } else {
            String::new()
        };
        let ended = if truthy(&self.data["ended"]) {
            js_value::numeric(self.data.get("ended")).unwrap_or(f64::NAN)
        } else {
            now as f64
        };
        let duration =
            (((ended - js_value::numeric(self.data.get("started")).unwrap_or(f64::NAN)) / 1000.)
                + 0.5)
                .floor();
        let time = if duration.is_nan() {
            "NaN".into()
        } else {
            string(&js_value::number(duration))
        };
        let title = self
            .data
            .get("title")
            .map(string)
            .unwrap_or_else(|| "undefined".into());
        if self.working() {
            let files = self.data["files"].as_array().unwrap();
            format!(
                "- “{title}”: at work for {time} s{}{}.",
                if current.is_empty() {
                    String::new()
                } else {
                    format!(", now: {current}")
                },
                if files.is_empty() {
                    String::new()
                } else {
                    format!(
                        "; files it changed: {}",
                        joined(&files[files.len().saturating_sub(8)..], ", ")
                    )
                }
            )
        } else {
            format!(
                "- “{title}”: {} after {time} s.",
                if self.data["state"] == "done" {
                    "done"
                } else if self.data["state"] == "stopped" {
                    "stopped"
                } else {
                    "failed"
                }
            )
        }
    }
    pub fn report(&mut self) -> Result<String> {
        self.data["reported"] = json!(true);
        let title = self
            .data
            .get("title")
            .map(string)
            .unwrap_or_else(|| "undefined".into());
        let files = self.data["files"].as_array().unwrap();
        let files = if files.is_empty() {
            String::new()
        } else {
            format!("\nFiles it changed: {}.", joined(files, ", "))
        };
        let final_text = if truthy(&self.data["final"]) {
            Some(js_value::trim(
                self.data["final"]
                    .as_str()
                    .context("Helper final report must be text")?,
            ))
        } else {
            None
        };
        if self.data["state"] == "done" {
            return Ok(format!(
                "Helper “{title}” finished. Its report:{}{files}",
                final_text
                    .map(|text| format!("\n{text}"))
                    .unwrap_or_else(|| " (it said nothing)".into())
            ));
        }
        let said = final_text
            .map(|text| format!("\nWhat it said last:\n{text}"))
            .unwrap_or_default();
        let log = self.data["log"].as_array().unwrap();
        let did = if log.is_empty() {
            String::new()
        } else {
            format!(
                "\nIts last steps: {}.",
                log.iter()
                    .map(|item| format!(
                        "{}{}",
                        item.get("verb")
                            .map(string)
                            .unwrap_or_else(|| "undefined".into()),
                        if truthy(&item["what"]) {
                            format!(" {}", string(&item["what"]))
                        } else {
                            String::new()
                        }
                    ))
                    .collect::<Vec<_>>()
                    .join("; ")
            )
        };
        if self.data["state"] == "failed" {
            return Ok(format!(
                "Helper “{title}” could not go on: {}.{said}{did}{files}",
                string(&defaulted(&self.data["error"], json!("its model failed")))
            ));
        }
        let by = match self.data["stoppedBy"].as_str() {
            Some("user") => " by the user",
            Some("restart") => " when the app was closed",
            Some("agent") => " by you",
            _ => "",
        };
        Ok(format!(
            "Helper “{title}” was stopped{by} before it finished. Its conversation is kept: when the work should go on (the user asks for it, or your task needs it), send it a message with send_message and it goes on from where it stopped, without starting over. Don't send it on against the user's wish: they may have stopped it on purpose.{said}{did}{files}"
        ))
    }
    pub fn new(id: &str, title: &str, task: &str, sequence: u64, now: u64) -> Self {
        let tones = SOURCE["tones"].as_array().unwrap();
        let tone = tones[sequence.saturating_sub(1) as usize % tones.len()].clone();
        Self {
            data: json!({"id":id,"title":title,"task":task,"tone":tone,"state":"working","stoppedBy":"","started":now,"ended":0,"final":"","error":"","reported":false,"files":[],"log":[],"messages":[{"role":"user","content":note("role",&[("task",task),("title",title)])}],"inbox":[],"warned":false,"compacted":0,"spent":false,"conv":null,"deed":null}),
        }
    }
    pub fn append_message(&mut self, message: Value) {
        if message["role"] == "assistant"
            && message["content"]
                .as_str()
                .is_some_and(|text| !js_value::trim(text).is_empty())
        {
            self.data["final"] = message["content"].clone();
        }
        self.data["messages"].as_array_mut().unwrap().push(message);
    }
    pub fn replace_messages(&mut self, messages: Vec<Value>) {
        self.data["messages"] = json!(messages);
    }
    pub fn drain_inbox(&mut self) -> Vec<Value> {
        std::mem::take(self.data["inbox"].as_array_mut().unwrap())
    }
    pub fn queue(&mut self, text: &str, from_user: bool) {
        self.data["inbox"].as_array_mut().unwrap().push(json!({"role":"user","content":note(if from_user{"fromUser"}else{"fromAgent"},&[("text",text)])}));
    }
    pub fn changed_file(&mut self, path: &str) {
        let files = self.data["files"].as_array_mut().unwrap();
        if !files.contains(&json!(path)) {
            files.push(json!(path));
        }
    }
    pub fn deed(&mut self, verb: &str, what: &str, now: u64) {
        let value = json!({"verb":verb,"what":what});
        self.data["deed"] = value.clone();
        let mut logged = value;
        logged["at"] = json!(now);
        let log = self.data["log"].as_array_mut().unwrap();
        log.push(logged);
        if log.len() > limit("log") as usize {
            log.remove(0);
        }
    }
}
