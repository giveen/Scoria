//! Native rule execution semantics, ported against the original Rules helpers.
mod matching;
mod outcome;
pub use matching::{Matcher, command_parts};
pub use outcome::{Outcome, merge, read_answer, read_verdict};
