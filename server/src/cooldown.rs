//! One attempt per gap, for the whole server or for each phone. Kept in memory, so a restart ends
//! the wait.

use std::collections::HashMap;
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use crate::clock::Clock;

pub struct Cooldown {
    gap: Duration,
    clock: Arc<dyn Clock>,
    /// By phone. An attempt for the whole server has no name.
    last: Mutex<HashMap<String, Duration>>,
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
        self.begin_for("")
    }

    /// The same for one phone, which doesn't wait for another.
    pub fn begin_for(&self, phone: &str) -> bool {
        let now = self.clock.running();
        let mut last = self.last.lock().unwrap_or_else(PoisonError::into_inner);
        last.retain(|_, last| now - *last < self.gap);
        if last.contains_key(phone) {
            return false;
        }
        last.insert(phone.to_owned(), now);
        true
    }
}
