//! Where a print request is, and how soon it is wanted.

use serde::{Deserialize, Serialize};

use crate::fields::Choice;

#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize, sqlx::Type)]
#[serde(rename_all = "snake_case")]
#[sqlx(rename_all = "snake_case")]
pub enum Status {
    Submitted,
    Approved,
    WaitingOnFilament,
    Queued,
    Printing,
    Done,
    PickedUp,
    Rejected,
    Cancelled,
    /// Not the end: it can be printed again.
    Failed,
}

impl Choice for Status {
    const NAMES: &'static str = "'submitted', 'approved', 'waiting_on_filament', 'queued', \
         'printing', 'done', 'picked_up', 'rejected', 'cancelled' or 'failed'";
}

impl Status {
    /// As it is stored.
    pub fn name(self) -> &'static str {
        match self {
            Self::Submitted => "submitted",
            Self::Approved => "approved",
            Self::WaitingOnFilament => "waiting_on_filament",
            Self::Queued => "queued",
            Self::Printing => "printing",
            Self::Done => "done",
            Self::PickedUp => "picked_up",
            Self::Rejected => "rejected",
            Self::Cancelled => "cancelled",
            Self::Failed => "failed",
        }
    }

    /// Nothing more happens to it. It is on the Closed tab.
    pub fn is_closed(self) -> bool {
        matches!(self, Self::PickedUp | Self::Rejected | Self::Cancelled)
    }

    /// Filament is held for it, but it isn't being printed.
    pub fn holds_filament(self) -> bool {
        matches!(
            self,
            Self::Approved | Self::WaitingOnFilament | Self::Queued
        )
    }
}

/// The most pressing first.
#[derive(Clone, Copy, Debug, Deserialize, PartialEq, Serialize, sqlx::Type)]
#[serde(rename_all = "snake_case")]
#[sqlx(rename_all = "snake_case")]
pub enum Priority {
    Urgent,
    Normal,
    NoRush,
}

impl Choice for Priority {
    const NAMES: &'static str = "'urgent', 'normal' or 'no_rush'";
}

impl Priority {
    /// As it is stored.
    pub fn name(self) -> &'static str {
        match self {
            Self::Urgent => "urgent",
            Self::Normal => "normal",
            Self::NoRush => "no_rush",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Urgent => "Urgent",
            Self::Normal => "Normal",
            Self::NoRush => "No rush",
        }
    }
}
