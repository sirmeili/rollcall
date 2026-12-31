//! The print jobs that the printers recorded: which they were, what they used, and whose use it
//! was. What they mean for a print request is in `print_requests/`.

mod used;

use crate::fields::Choice;

pub use used::{Slot, SpoolUse, set_by_hand, set_estimates, slots, spools_used};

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
