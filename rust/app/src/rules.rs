//! Native rule execution semantics, ported against the original Rules helpers.
pub mod handlers;
mod matching;
mod outcome;
pub use matching::{Matcher, command_parts};
pub use outcome::{Outcome, merge, read_answer, read_verdict};
