//! Select all applicable rules before effects; run rules together and each rule's actions in order.
use super::{
    ActionContext, ActionHost, Matcher, Outcome, SelectedRule, execute_action, merge, problems,
};
use crate::js_value::truthy;
use anyhow::{Result, ensure};
use serde::Serialize;
use serde_json::{Value, json};
use std::{
    future::{Future, poll_fn},
    task::Poll,
};

#[derive(Debug, Serialize)]
pub struct Fired {
    #[serde(flatten)]
    pub outcome: Outcome,
    pub rules: Vec<Value>,
    pub acted: Vec<Value>,
}
fn identity(rule: &Value) -> Value {
    let mut map = serde_json::Map::new();
    for key in ["id", "name"] {
        if let Some(value) = rule.get(key) {
            map.insert(key.into(), value.clone());
        }
    }
    Value::Object(map)
}
fn acted(out: &Outcome) -> bool {
    out.decision.is_some()
        || out.block
        || out.stop
        || !out.context.is_empty()
        || truthy(&out.input)
        || !out.output.is_null()
        || !out.shown.is_empty()
}
/// Only `RulesService` can construct the selected rule handles. The application
/// host must retain its own approval/ownership context; JSON cannot grant it.
pub async fn fire(
    host: &impl ActionHost,
    rules: &[SelectedRule],
    event: &str,
    facts: &Value,
    context: ActionContext<'_>,
) -> Result<Option<Fired>> {
    context.check()?;
    ensure!(rules.len() <= 256, "Rule event exceeds 256 candidate rules");
    let mut matcher = Matcher::new(context.cancel);
    let mut selected = vec![];
    for rule in rules {
        if matcher.applies(rule.value(), event, facts)?
            && problems(rule.value(), &mut matcher)?.is_empty()
        {
            let actions = rule.value()["then"]
                .as_array()
                .map(Vec::as_slice)
                .unwrap_or_default();
            ensure!(
                actions.len() <= 64,
                "Rule event exceeds 64 actions in one rule"
            );
            selected.push((rule, actions));
        }
    }
    if selected.is_empty() {
        return Ok(None);
    }
    // Poll together without spawning/detaching tasks or introducing a runtime.
    // Completion order never changes Source's rule-order merge precedence.
    let mut pending = selected
        .iter()
        .map(|(rule, actions)| {
            Some(Box::pin(async move {
                let mut outcomes = vec![];
                for action in *actions {
                    context.check()?;
                    let out =
                        execute_action(host, rule.value(), action, event, facts, context).await;
                    // JavaScript await yields even for an immediately resolved action.
                    let mut yielded = false;
                    poll_fn(|cx| {
                        if yielded {
                            Poll::Ready(())
                        } else {
                            yielded = true;
                            cx.waker().wake_by_ref();
                            Poll::Pending
                        }
                    })
                    .await;
                    context.check()?;
                    outcomes.push(out.unwrap_or_else(|error| Outcome {
                        failed: vec![json!(error.to_string())],
                        ..Default::default()
                    }));
                }
                Ok::<_, anyhow::Error>(merge(&outcomes))
            }))
        })
        .collect::<Vec<_>>();
    let mut results = (0..pending.len()).map(|_| None).collect::<Vec<_>>();
    poll_fn(|cx| {
        let mut waiting = false;
        for (future, result) in pending.iter_mut().zip(&mut results) {
            if let Some(task) = future {
                match task.as_mut().poll(cx) {
                    Poll::Ready(value) => {
                        *result = Some(value);
                        *future = None;
                    }
                    Poll::Pending => waiting = true,
                }
            }
        }
        if waiting {
            Poll::Pending
        } else {
            Poll::Ready(())
        }
    })
    .await;
    context.check()?;
    let outcomes = results
        .into_iter()
        .map(|out| out.expect("completed rule future"))
        .collect::<Result<Vec<_>>>()?;
    let mut acted_rules = vec![];
    for ((rule, _), out) in selected.iter().zip(&outcomes) {
        if !acted(out) {
            continue;
        }
        let mut metadata = identity(rule.value());
        metadata["decision"] = json!(out.decision);
        metadata["block"] = json!(out.block);
        metadata["stop"] = json!(out.stop);
        acted_rules.push(metadata);
        let decision = out.decision.as_deref().unwrap_or(if out.block {
            "block"
        } else if out.stop {
            "stop"
        } else {
            "note"
        });
        host.log(super::action::journal(
            rule.value(),
            event,
            facts,
            context.hook.chat,
            decision,
        ))?;
    }
    Ok(Some(Fired {
        outcome: merge(&outcomes),
        rules: selected
            .iter()
            .map(|(rule, _)| identity(rule.value()))
            .collect(),
        acted: acted_rules,
    }))
}
