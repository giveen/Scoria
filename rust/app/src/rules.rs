//! Native rule execution semantics, ported against the original Rules helpers.
mod outcome;
pub use outcome::{Outcome, merge, read_answer, read_verdict};
