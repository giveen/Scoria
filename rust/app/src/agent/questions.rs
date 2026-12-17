//! Application-owned question bridge. Called only on the existing agent worker.
use crate::ask_user::{Answer, Question};
use anyhow::Result;
use std::sync::atomic::Ordering;
use std::sync::{Arc, atomic::AtomicBool};
pub struct QuestionRequest<'a> {
    pub questions: Vec<Question>,
    pub cancel: &'a AtomicBool,
}
pub enum QuestionReply {
    Answered(Vec<Answer>),
    Interrupted(String),
}
/// The closure captures validated chat/turn identity and the app's cancellation
/// Arc. It must poll cancellation while waiting and release/reap any owned work
/// before returning. It may not detach a worker or retain the borrowed request.
pub type QuestionHandler =
    Arc<dyn for<'a> Fn(QuestionRequest<'a>) -> Result<QuestionReply> + Send + Sync>;
pub(super) fn run(
    args: &serde_json::Value,
    scope: &super::AgentContext,
    cancel: &AtomicBool,
    hooks: &super::rules::LoopRules<'_>,
) -> Result<(String, Option<Vec<crate::ask_user::Record>>)> {
    let questions = crate::ask_user::clean(&args["questions"]);
    if questions.is_empty() {
        return Ok((crate::ask_user::error("bad").unwrap().into(), None));
    }
    let Some(handler) = &scope.questions else {
        return Ok((crate::ask_user::error("side").unwrap().into(), None));
    };
    anyhow::ensure!(!cancel.load(Ordering::Acquire), "Request cancelled");
    hooks.notice("agent_needs_input", &questions[0].question);
    let answer = handler(QuestionRequest {
        questions: questions.clone(),
        cancel,
    })?;
    anyhow::ensure!(!cancel.load(Ordering::Acquire), "Request cancelled");
    match answer {
        QuestionReply::Interrupted(text) => Ok((text, None)),
        QuestionReply::Answered(answers) => {
            crate::ask_user::validate_answers(&questions, &answers)?;
            Ok((
                crate::ask_user::report(&questions, &answers)?,
                Some(crate::ask_user::record(&questions, &answers)?),
            ))
        }
    }
}
