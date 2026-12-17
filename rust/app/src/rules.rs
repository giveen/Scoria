//! Native rule execution semantics, ported against the original Rules helpers.
mod action;
mod composition;
pub mod editor;
mod facts;
mod fire;
pub mod handlers;
mod matching;
mod outcome;
mod past;
mod runtime;
mod schema;
mod service;
mod validation;
pub use action::{ActionContext, ActionHost, execute_action};
pub use composition::{CompletionRequest, Composer, CompositionOptions, composition_shape};
pub use facts::{
    HookContext, StepContext, as_claude, from_claude, identity_place, input_of, paths_in,
    step_facts,
};
pub use fire::{Fired, fire};
pub use matching::{Matcher, command_parts};
pub use outcome::{Outcome, merge, read_answer, read_verdict};
pub use past::past;
pub use runtime::{
    EffectFuture, EventContext, Notice, Notifier, Prompt, PromptRequest, RulesRuntime,
};
pub use schema::schema;
pub use service::{RuleOrigin, RulesService, SelectedRule};
pub use validation::{import_claude, issues, parse_rule, problems, read_pasted, shaped};
