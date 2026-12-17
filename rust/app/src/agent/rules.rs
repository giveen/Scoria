//! Application-owned rule context and native-loop adapters.
use super::{AgentContext, AgentEvent};
use crate::{
    js_value::{self, string, truthy},
    permissions,
    rules::{self, EventContext, Fired, HookContext, Prompt, RulesRuntime, StepContext},
};
use anyhow::{Result, bail};
use serde_json::{Value, json};
use std::sync::{Arc, Mutex, atomic::AtomicBool};

#[derive(Clone)]
pub struct RuleContext {
    pub runtime: RulesRuntime,
    pub chat: String,
    pub lang: String,
    pub turn_cancel: Arc<AtomicBool>,
    pub effort: Option<Value>,
    pub prompt: Option<Prompt>,
    pub source: String,
    pub eligible: bool,
    /// Set only by an application caller after prepare_rule_prompt succeeds.
    pub prompt_prepared: bool,
    /// Canonical model identity; transport API aliases are not hook metadata.
    pub model: Option<String>,
    /// Source PostModelSwitch context, drained by the application per turn.
    pub pending_notes: Arc<Mutex<Vec<String>>>,
}

#[derive(Debug)]
pub(super) struct RuleError(pub String);
impl std::fmt::Display for RuleError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}
impl std::error::Error for RuleError {}

#[derive(Default)]
pub(super) struct Before {
    pub args: Option<Value>,
    pub asks: Option<bool>,
    pub deny: Option<String>,
    pub notes: String,
    pub rule: String,
}
pub(super) struct LoopRules<'a> {
    scope: &'a AgentContext,
    pub stopped: Option<String>,
    kept: usize,
    total: usize,
}
impl<'a> LoopRules<'a> {
    pub fn new(scope: &'a AgentContext) -> Self {
        Self {
            scope,
            stopped: None,
            kept: 0,
            total: 0,
        }
    }
    fn context<'b>(&'b self, cwd: &'b str) -> Option<EventContext<'b>> {
        let rule = self.scope.rules.as_ref()?;
        Some(EventContext {
            hook: HookContext {
                chat: &rule.chat,
                cwd,
                mode: self.scope.permission_mode.get(),
                effort: rule.effort.as_ref(),
                agent: None,
            },
            lang: &rule.lang,
            cancel: rule.turn_cancel.clone(),
            eligible: rule.eligible,
            prompt: rule.prompt.clone(),
        })
    }
    pub fn fire(
        &self,
        name: &str,
        facts: &Value,
        event: &mut impl FnMut(AgentEvent),
    ) -> Result<Option<Fired>> {
        let Some(rule) = &self.scope.rules else {
            return Ok(None);
        };
        let cwd = self.scope.cwd.to_string_lossy();
        let context = self.context(&cwd).unwrap();
        let got = rule
            .runtime
            .fire_blocking(name, facts, context)
            .map_err(|error| RuleError(format!("Rule {name} failed: {error}")))?;
        if let Some(got) = &got {
            event(AgentEvent::Rule {
                event: name.into(),
                outcome: serde_json::to_value(got)?,
            });
        }
        Ok(got)
    }
    pub fn start(&self, name: &str, facts: &Value) -> Result<()> {
        let Some(rule) = &self.scope.rules else {
            return Ok(());
        };
        let cwd = self.scope.cwd.to_string_lossy();
        rule.runtime
            .start_event(name, facts, self.context(&cwd).unwrap())
            .map_err(|error| RuleError(format!("Rule {name} failed: {error}")))?;
        Ok(())
    }
    pub fn compacted(&self, summary: &str) -> Result<()> {
        self.start("PostCompact",&json!({"extra":{"trigger":"auto","compact_summary":prefix(summary,20000)},"trigger":"auto"}))
    }
    /// Source ruleNotice is independent of OS toasts and does not block the turn.
    pub fn notice(&self, kind: &str, message: &str) {
        if !self.scope.rules.as_ref().is_some_and(|rule| rule.eligible) {
            return;
        }
        let _=self.start("Notification",&json!({"notification_type":kind,"message":message,"extra":{"message":message,"notification_type":kind,"title":"Scoria"}}));
    }
    pub fn failure(&self, error: &anyhow::Error) -> Result<()> {
        let details = prefix(&error.to_string(), 2000);
        let status = crate::provider_catalog::CatalogueError::from_error(error).status;
        let code = (status > 0)
            .then_some(status)
            .or_else(|| {
                error
                    .downcast_ref::<crate::responses::ResponsesError>()
                    .map(|error| error.status)
            })
            .or_else(|| {
                error
                    .downcast_ref::<crate::accounts::AccountError>()
                    .map(|error| error.status)
            })
            .or_else(|| {
                error
                    .downcast_ref::<crate::chatgpt::AuthError>()
                    .map(|error| error.status)
            })
            .or_else(|| {
                error
                    .downcast_ref::<reqwest::Error>()
                    .and_then(|error| error.status().map(|status| status.as_u16()))
            })
            .or_else(|| {
                error
                    .to_string()
                    .strip_prefix("HTTP ")
                    .and_then(|text| text.get(..3))
                    .and_then(|text| text.parse::<u16>().ok())
            });
        let kind = match code {
            Some(429) => "rate_limit",
            Some(401 | 403) => "authentication_failed",
            Some(404) => "model_not_found",
            Some(400) => "invalid_request",
            Some(500..) => "server_error",
            _ => "unknown",
        };
        self.start("StopFailure",&json!({"extra":{"error":kind,"error_details":details,"last_assistant_message":details},"error":kind}))
    }
    pub fn facts(&self, name: &str, args: &Value, id: Option<&Value>) -> Value {
        let cwd = self.scope.cwd.to_string_lossy();
        let mut facts = rules::step_facts(
            name,
            args,
            StepContext {
                cwd: &cwd,
                ..Default::default()
            },
            |value| place(&cwd, value),
        );
        if let Some(id) = id.filter(|value| truthy(value)) {
            facts["tool_use_id"] = id.clone();
        }
        facts
    }
    fn record_stop(&mut self, got: &Fired) {
        if got.outcome.stop && self.stopped.is_none() {
            self.stopped = Some(note("stopped", &names(got, None), &got.outcome.stop_reason));
        }
    }
    pub fn prompt(
        &mut self,
        initial: &mut Vec<Value>,
        model: &str,
        event: &mut impl FnMut(AgentEvent),
    ) -> Result<Option<String>> {
        if self.scope.rules.is_none() {
            return Ok(None);
        }
        let Some(index) = initial.iter().rposition(|entry| entry["role"] == "user") else {
            return Ok(None);
        };
        let mut notes = vec![];
        let users = self
            .scope
            .compaction
            .as_ref()
            .map(|policy| policy.originals.as_slice())
            .unwrap_or(initial);
        if users.iter().filter(|entry| entry["role"] == "user").count() == 1 {
            let source = self.scope.rules.as_ref().unwrap().source.as_str();
            if let Some(got) = self.fire(
                "SessionStart",
                &json!({"extra":{"source":source,"model":model},"source":source}),
                event,
            )? && !got.outcome.context.is_empty()
            {
                notes.push(note(
                    "started",
                    &names(&got, None),
                    &got.outcome.context.join("\n\n"),
                ));
            }
        }
        let pending = {
            let mut pending = self
                .scope
                .rules
                .as_ref()
                .unwrap()
                .pending_notes
                .lock()
                .map_err(|_| RuleError("Pending model-note queue is unavailable".into()))?;
            std::mem::take(&mut *pending)
        };
        notes.extend(pending);
        let entry = &initial[index];
        let prompt = entry
            .get("text")
            .filter(|value| truthy(value))
            .or_else(|| entry.get("content").filter(|value| value.is_string()))
            .map(string)
            .unwrap_or_default();
        if let Some(got) = self.fire(
            "UserPromptSubmit",
            &json!({"extra":{"prompt":prompt},"prompt":prompt}),
            event,
        )? {
            if got.outcome.block || (got.outcome.stop && got.outcome.context.is_empty()) {
                let why = if got.outcome.block_reason.is_empty() {
                    &got.outcome.stop_reason
                } else {
                    &got.outcome.block_reason
                };
                let reason = note("blocked", &names(&got, None), why);
                event(AgentEvent::RulePrompt {
                    note: reason.clone(),
                    blocked: true,
                });
                bail!(RuleError(reason));
            }
            if !got.outcome.context.is_empty() {
                notes.push(note(
                    "started",
                    &names(&got, None),
                    &got.outcome.context.join("\n\n"),
                ));
            }
        }
        if !notes.is_empty() {
            let notes = notes.join("\n\n");
            apply_rule_prompt(initial, &notes, false)?;
            event(AgentEvent::RulePrompt {
                note: notes.clone(),
                blocked: false,
            });
            return Ok(Some(notes));
        }
        Ok(None)
    }
    pub fn before(
        &mut self,
        name: &str,
        args: &Value,
        id: &Value,
        event: &mut impl FnMut(AgentEvent),
    ) -> Result<Before> {
        if free(name) {
            return Ok(Before::default());
        }
        let Some(got) = self.fire("PreToolUse", &self.facts(name, args, Some(id)), event)? else {
            return Ok(Before::default());
        };
        self.record_stop(&got);
        if got.outcome.decision.as_deref() == Some("deny") {
            return Ok(Before {
                deny: Some(note(
                    "denied",
                    &names(&got, Some("deny")),
                    &got.outcome.reason,
                )),
                ..Default::default()
            });
        }
        Ok(Before {
            args: truthy(&got.outcome.input)
                .then(|| rules::from_claude(name, &got.outcome.input, args)),
            asks: match got.outcome.decision.as_deref() {
                Some("ask") => Some(true),
                Some("allow") => Some(false),
                _ => None,
            },
            notes: if got.outcome.context.is_empty() {
                String::new()
            } else {
                note(
                    "context",
                    &names(&got, None),
                    &got.outcome.context.join("\n\n"),
                )
            },
            deny: None,
            rule: if got.outcome.decision.as_deref() == Some("ask") {
                got.acted
                    .iter()
                    .find(|item| item["decision"] == "ask")
                    .and_then(|item| item["name"].as_str())
                    .unwrap_or_default()
                    .to_owned()
            } else {
                String::new()
            },
        })
    }
    pub fn permission(
        &mut self,
        name: &str,
        args: &Value,
        event: &mut impl FnMut(AgentEvent),
    ) -> Result<Before> {
        if free(name) {
            return Ok(Before::default());
        }
        let Some(got) = self.fire("PermissionRequest", &self.facts(name, args, None), event)?
        else {
            return Ok(Before::default());
        };
        self.record_stop(&got);
        match got.outcome.decision.as_deref() {
            Some("deny") => Ok(Before {
                deny: Some(note("denied", &names(&got, None), &got.outcome.reason)),
                ..Default::default()
            }),
            Some("allow") => Ok(Before {
                asks: Some(false),
                args: truthy(&got.outcome.input)
                    .then(|| rules::from_claude(name, &got.outcome.input, args)),
                ..Default::default()
            }),
            _ => Ok(Before::default()),
        }
    }
    #[allow(clippy::too_many_arguments)]
    pub fn after(
        &mut self,
        name: &str,
        args: &Value,
        id: &Value,
        output: &Value,
        wire: String,
        notes: &str,
        event: &mut impl FnMut(AgentEvent),
    ) -> Result<String> {
        if free(name) {
            return Ok(wire);
        }
        let text = output_text(name, output, &wire);
        let mut facts = self.facts(name, args, Some(id));
        let shell = matches!(facts["tool_name"].as_str(), Some("Bash" | "PowerShell"));
        let failed = text.starts_with("Error:")
            || (text.starts_with("Exit code ") && !text.starts_with("Exit code 0\n"));
        facts["extra"] = if failed {
            json!({"error":prefix(&text,4000)})
        } else if shell {
            json!({"tool_response":{"stdout":text.strip_prefix("Exit code 0\n").unwrap_or(&text),"stderr":"","interrupted":false,"isImage":false}})
        } else if truthy(&facts["path"]) {
            json!({"tool_response":{"filePath":facts["path"],"output":prefix(&text,4000)}})
        } else {
            json!({"tool_response":{"output":prefix(&text,4000)}})
        };
        let mut wire = wire;
        if let Some(got) = self.fire(
            if failed {
                "PostToolUseFailure"
            } else {
                "PostToolUse"
            },
            &facts,
            event,
        )? {
            if !got.outcome.output.is_null() {
                wire = if let Some(text) = got.outcome.output.as_str() {
                    text.into()
                } else if let Some(stdout) = got.outcome.output["stdout"].as_str() {
                    format!("{}{stdout}", if shell { "Exit code 0\n" } else { "" })
                } else {
                    js_value::json_stringify(&got.outcome.output)
                };
            }
            if !got.outcome.context.is_empty() {
                wire.push_str(&format!(
                    "\n\n{}",
                    note(
                        "context",
                        &names(&got, None),
                        &got.outcome.context.join("\n\n")
                    )
                ));
            }
            self.record_stop(&got);
        }
        if !notes.is_empty() {
            wire.push_str("\n\n");
            wire.push_str(notes);
        }
        Ok(wire)
    }
    pub fn batch(
        &mut self,
        calls: &[Value],
        args: &std::collections::BTreeMap<String, Value>,
        steps: &mut [Value],
        event: &mut impl FnMut(AgentEvent),
    ) -> Result<()> {
        self.kept = 0;
        let cwd = self.scope.cwd.to_string_lossy();
        let list = calls
            .iter()
            .map(|call| {
                let name = call["function"]["name"].as_str().unwrap_or_default();
                let original: Value =
                    serde_json::from_str(call["function"]["arguments"].as_str().unwrap_or("{}"))
                        .unwrap_or(json!({}));
                let input = args
                    .get(call["id"].as_str().unwrap_or_default())
                    .unwrap_or(&original);
                let mut item = rules::as_claude(name, input, |value| place(&cwd, value));
                item["tool_use_id"] = call["id"].clone();
                item["tool_response"] = json!(prefix(
                    steps
                        .iter()
                        .rev()
                        .find(|step| step["role"] == "tool" && step["tool_call_id"] == call["id"])
                        .and_then(|step| step["content"].as_str())
                        .unwrap_or_default(),
                    4000
                ));
                item
            })
            .collect::<Vec<_>>();
        if let Some(got) = self.fire(
            "PostToolBatch",
            &json!({"extra":{"tool_calls":list}}),
            event,
        )? {
            self.record_stop(&got);
            if !got.outcome.context.is_empty()
                && let Some(last) = steps.iter_mut().rev().find(|step| step["role"] == "tool")
            {
                last["content"] = json!(format!(
                    "{}\n\n{}",
                    last["content"].as_str().unwrap_or_default(),
                    note(
                        "context",
                        &names(&got, None),
                        &got.outcome.context.join("\n\n")
                    )
                ));
            }
        }
        Ok(())
    }
    pub fn stopping(
        &mut self,
        said: &str,
        event: &mut impl FnMut(AgentEvent),
    ) -> Result<Option<String>> {
        let facts = json!({"extra":{"stop_hook_active":self.kept>0,"last_assistant_message":prefix(said,20000)}});
        let Some(got) = self.fire("Stop", &facts, event)? else {
            return Ok(None);
        };
        self.record_stop(&got);
        if got.outcome.stop || !got.outcome.block || self.kept >= 8 || self.total >= 48 {
            return Ok(None);
        }
        self.kept += 1;
        self.total += 1;
        let reason = if got.outcome.block_reason.is_empty() {
            got.outcome.context.join("\n\n")
        } else {
            got.outcome.block_reason.clone()
        };
        Ok(Some(note("keep", &names(&got, Some("block")), &reason)))
    }
}
/// Apply an owned RulePrompt event to canonical originals, never to a slimmed
/// attachment copy. Returns false for no pending user or an empty nonblocking note.
/// A blocked event removes only the latest user. Unknown metadata stays untouched.
pub fn apply_rule_prompt(messages: &mut Vec<Value>, note: &str, blocked: bool) -> Result<bool> {
    let Some(index) = messages.iter().rposition(|entry| entry["role"] == "user") else {
        return Ok(false);
    };
    if blocked {
        messages.remove(index);
        return Ok(true);
    }
    if note.is_empty() {
        return Ok(false);
    }
    let entry = &mut messages[index];
    if let Some(content) = entry["content"].as_array_mut() {
        content.push(json!({"type":"text","text":note}));
    } else if let Some(content) = entry["content"].as_str() {
        entry["content"] = json!(format!("{content}\n\n{note}"));
    } else {
        bail!(RuleError(
            "Pending user content must be text or multimodal parts".into()
        ));
    }
    Ok(true)
}
fn free(name: &str) -> bool {
    matches!(
        permissions::native_name(name),
        "notepad" | "routine" | "calendar" | "memory" | "record" | "plan" | "ask_user" | "skill"
    )
}
fn place(cwd: &str, value: Option<&Value>) -> Option<Value> {
    let raw = value
        .map(|value| {
            if value.is_null() {
                Value::Null
            } else {
                json!(string(value))
            }
        })
        .unwrap_or(Value::Null);
    permissions::resolve(permissions::Platform::native(), cwd, &raw)
        .map(|path| {
            if cfg!(windows) {
                path.replace('/', "\\")
                    .trim_end_matches('\\')
                    .to_lowercase()
            } else {
                path.replace('\\', "/").trim_end_matches('/').to_owned()
            }
        })
        .filter(|path| !path.is_empty())
        .map(Value::String)
        .or_else(|| value.cloned())
}
fn names(got: &Fired, filter: Option<&str>) -> Vec<String> {
    got.acted
        .iter()
        .filter(|item| match filter {
            Some("block") => item["block"] == true,
            Some(decision) => item["decision"] == decision,
            None => true,
        })
        .map(|item| item.get("name").map(string).unwrap_or("undefined".into()))
        .collect()
}
/// Source's pending app note, used for PostModelSwitch context only.
pub fn started_rule_note(got: &Fired) -> Option<String> {
    (!got.outcome.context.is_empty()).then(|| {
        note(
            "started",
            &names(got, None),
            &got.outcome.context.join("\n\n"),
        )
    })
}
fn note(kind: &str, names: &[String], text: &str) -> String {
    let names = if names.is_empty() {
        vec!["(unnamed)".into()]
    } else {
        names.to_vec()
    }
    .iter()
    .map(|name| format!("“{name}”"))
    .collect::<Vec<_>>()
    .join(", ");
    match kind {
        "denied" => format!(
            "Error: the user's rule {names} blocked this step{}\nDo not try to get round the rule: do the task another way, or tell the user what the rule stopped.",
            if text.is_empty() {
                ".".into()
            } else {
                format!(": {text}")
            }
        ),
        "context" => format!("[From the user's rule {names}]\n{text}"),
        "keep" => format!(
            "This note comes from the app: the user's rule {names} does not let you finish yet.\n{text}"
        ),
        "stopped" => format!(
            "Stopped by the rule {names}{}",
            if text.is_empty() {
                String::new()
            } else {
                format!(": {text}")
            }
        ),
        "blocked" => format!(
            "Not sent: the rule {names} stopped this message{}",
            if text.is_empty() {
                String::new()
            } else {
                format!(": {text}")
            }
        ),
        "started" => format!("This note comes from the app, from the user's rule {names}:\n{text}"),
        _ => unreachable!(),
    }
}
fn prefix(text: &str, limit: usize) -> String {
    let mut units = 0;
    text.chars()
        .take_while(|ch| {
            units += ch.len_utf16();
            units <= limit
        })
        .collect()
}
fn output_text(name: &str, output: &Value, wire: &str) -> String {
    if let Some(error) = output.get("error") {
        return format!("Error: {}", string(error));
    }
    if matches!(name, "run_bash" | "run_zsh" | "run_powershell" | "git")
        && let Some(code) = output.get("code")
    {
        return format!(
            "Exit code {}\n{}",
            string(code),
            output["output"].as_str().unwrap_or_default()
        );
    }
    wire.into()
}
impl RuleContext {
    pub fn new(
        runtime: RulesRuntime,
        chat: impl Into<String>,
        lang: impl Into<String>,
        turn_cancel: Arc<AtomicBool>,
    ) -> Self {
        Self {
            runtime,
            chat: chat.into(),
            lang: lang.into(),
            turn_cancel,
            effort: None,
            prompt: None,
            source: "startup".into(),
            eligible: false,
            prompt_prepared: false,
            model: None,
            pending_notes: Arc::new(Mutex::new(Vec::new())),
        }
    }
}
