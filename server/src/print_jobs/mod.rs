//! The print jobs that the printers recorded: which they were, what they used (`used.rs`), and
//! whose use each was (`list.rs`). What they mean for a print request is in `print_requests/`.

mod list;
mod used;

use crate::fields::Choice;

pub use list::{list_people, list_print_jobs, set_person};
pub use used::{SpoolUse, measure, set_by_hand, set_estimates, spools_used, start_percent};

/// How a print job ended.
#[derive(Clone, Copy, Debug, PartialEq, serde::Deserialize, serde::Serialize, sqlx::Type)]
#[serde(rename_all = "snake_case")]
#[sqlx(rename_all = "snake_case")]
pub enum JobResult {
    Finished,
    Failed,
    /// The server heard nothing of the printer when it ended.
    EndNotSeen,
}

impl Choice for JobResult {
    const NAMES: &'static str = "'finished', 'failed' or 'end_not_seen'";
}

impl JobResult {
    /// As it is stored.
    pub fn name(self) -> &'static str {
        match self {
            Self::Finished => "finished",
            Self::Failed => "failed",
            Self::EndNotSeen => "end_not_seen",
        }
    }
}
