//! Native rule execution semantics, ported against the original Rules helpers.
mod action;
mod facts;
pub mod handlers;
mod matching;
mod outcome;
mod past;
mod schema;
mod validation;
pub use action::{ActionContext, ActionHost, execute_action};
pub use facts::{
    HookContext, StepContext, as_claude, from_claude, identity_place, input_of, paths_in,
    step_facts,
};
pub use matching::{Matcher, command_parts};
pub use outcome::{Outcome, merge, read_answer, read_verdict};
pub use past::past;
pub use schema::schema;
pub use validation::{import_claude, issues, parse_rule, problems, read_pasted, shaped};
