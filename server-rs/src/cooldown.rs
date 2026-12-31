//! One attempt per gap, for the whole server. Kept in memory, so a restart ends the wait.

use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use crate::clock::Clock;

pub struct Cooldown {
    gap: Duration,
    clock: Arc<dyn Clock>,
    last: Mutex<Option<Duration>>,
}

impl Cooldown {
    pub fn new(gap: Duration, clock: Arc<dyn Clock>) -> Self {
        Self {
            gap,
            clock,
            last: Mutex::default(),
        }
    }

    /// Count an attempt now. False if it is too soon after the last one, and then it isn't.
    pub fn begin(&self) -> bool {
        let now = self.clock.running();
        let mut last = self.last.lock().unwrap_or_else(PoisonError::into_inner);
        if last.is_some_and(|last| now - last < self.gap) {
            return false;
        }
        *last = Some(now);
        true
    }
}
