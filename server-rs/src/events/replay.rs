//! What a spool's events come to: its state and its dates (ADR-0001, ADR-0003).
//!
//! The state is worked out anew from all of the spool's events, in the order in which they
//! happened. An event that doesn't fit, such as opening an empty spool, is never refused. It is
//! flagged, for a person to look at.
//!
//! The Python server has the same rules in `domain/state.py`. A change to one is made in both.

use serde::{Deserialize, Serialize};

use crate::fields::Choice;
use crate::times::Given;

/// What can happen to a spool. Undoing (`revert`) isn't one of them.
#[derive(Clone, Copy, Debug, Deserialize, PartialEq, Serialize, sqlx::Type)]
#[serde(rename_all = "lowercase")]
#[sqlx(rename_all = "lowercase")]
pub enum Action {
    Received,
    Opened,
    Empty,
}

impl Choice for Action {
    const NAMES: &'static str = "'received', 'opened' or 'empty'";
}

/// None of these: the state is unknown, because nothing happened to the spool yet, or all of it
/// was undone.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, sqlx::Type)]
#[serde(rename_all = "lowercase")]
#[sqlx(rename_all = "lowercase")]
pub enum State {
    Sealed,
    Open,
    Empty,
}

impl State {
    pub fn is_in_stock(self) -> bool {
        matches!(self, Self::Sealed | Self::Open)
    }
}

/// What the replay needs of an event.
#[derive(Clone, Copy)]
pub struct Happened {
    pub action: Action,
    pub at: Given,
    /// By a person, or a machine token. Such a one can correct a mistake.
    pub by_hand: bool,
}

/// A spool's state and dates.
#[derive(Clone, Copy, Debug, Default)]
pub struct Projection {
    pub state: Option<State>,
    pub received_at: Option<Given>,
    pub opened_at: Option<Given>,
    pub emptied_at: Option<Given>,
}

/// What an event did to the spool.
#[derive(Clone, Copy, Debug, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Outcome {
    Applied,
    AlreadyInState,
    /// It didn't fit.
    Flagged,
}

#[derive(Clone, Copy)]
pub struct Step {
    pub outcome: Outcome,
    /// The spool was never received, so this event received it too.
    pub received_too: bool,
}

/// What the events come to, in the order in which they happened, and what each did.
pub fn replay(events: &[Happened]) -> (Projection, Vec<Step>) {
    let mut projection = Projection::default();
    let steps = events
        .iter()
        .map(|event| {
            let received_too = projection.state.is_none() && event.action != Action::Received;
            let outcome = apply(&mut projection, event);
            Step {
                outcome,
                received_too,
            }
        })
        .collect();
    (projection, steps)
}

fn apply(spool: &mut Projection, event: &Happened) -> Outcome {
    let at = Some(event.at);
    match (spool.state, event.action) {
        (None, Action::Received) => {
            spool.state = Some(State::Sealed);
            spool.received_at = at;
            Outcome::Applied
        }
        (None, Action::Opened) => {
            spool.state = Some(State::Open);
            spool.received_at = at;
            spool.opened_at = at;
            Outcome::Applied
        }
        (None, Action::Empty) => {
            *spool = Projection {
                state: Some(State::Empty),
                received_at: at,
                opened_at: at,
                emptied_at: at,
            };
            Outcome::Flagged
        }
        (Some(State::Sealed), Action::Received)
        | (Some(State::Open), Action::Opened)
        | (Some(State::Empty), Action::Empty) => Outcome::AlreadyInState,
        // It can't be received again: nothing changes.
        (Some(_), Action::Received) => Outcome::Flagged,
        (Some(State::Sealed), Action::Opened) => {
            spool.state = Some(State::Open);
            spool.opened_at = spool.opened_at.or(at);
            Outcome::Applied
        }
        (Some(State::Empty), Action::Opened) => {
            spool.state = Some(State::Open);
            spool.emptied_at = None;
            if event.by_hand {
                Outcome::Applied
            } else {
                Outcome::Flagged
            }
        }
        (Some(before), Action::Empty) => {
            spool.state = Some(State::Empty);
            spool.opened_at = spool.opened_at.or(at);
            spool.emptied_at = at;
            if before == State::Open {
                Outcome::Applied
            } else {
                Outcome::Flagged
            }
        }
    }
}
