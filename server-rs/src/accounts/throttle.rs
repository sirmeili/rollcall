//! Refusing a username or an address after too many wrong passwords or setup codes.
//!
//! The counts are kept in memory, so a restart clears them. That is good enough for the handful
//! of people a server has.

use std::collections::HashMap;
use std::net::IpAddr;
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use crate::clock::Clock;

/// How long a failure counts.
const WINDOW: Duration = Duration::from_secs(15 * 60);
const MOST_FOR_A_NAME: usize = 5;
const MOST_FROM_AN_ADDRESS: usize = 20;

#[derive(Clone, Eq, Hash, PartialEq)]
enum Who {
    Name(String),
    /// None: the address isn't known.
    Address(Option<IpAddr>),
}

impl Who {
    fn most(&self) -> usize {
        match self {
            Self::Name(_) => MOST_FOR_A_NAME,
            Self::Address(_) => MOST_FROM_AN_ADDRESS,
        }
    }
}

pub struct Throttle {
    clock: Arc<dyn Clock>,
    /// When each failure was, the oldest first.
    failures: Mutex<HashMap<Who, Vec<Duration>>>,
}

impl Throttle {
    pub fn new(clock: Arc<dyn Clock>) -> Self {
        Self {
            clock,
            failures: Mutex::default(),
        }
    }

    pub fn is_blocked(&self, name: &str, address: Option<IpAddr>) -> bool {
        self.with_recent(|failures| {
            let count = |who: &Who| failures.get(who).map_or(0, Vec::len);
            let [name, address] = both(name, address);
            count(&name) >= name.most() || count(&address) >= address.most()
        })
    }

    pub fn failed(&self, name: &str, address: Option<IpAddr>) {
        let now = self.clock.running();
        self.with_recent(|failures| {
            for who in both(name, address) {
                failures.entry(who).or_default().push(now);
            }
        });
    }

    /// Forget the failures for this name. Those from the address stay: whoever tries many
    /// usernames may know the password of one.
    pub fn succeeded(&self, name: &str) {
        self.with_recent(|failures| failures.remove(&Who::Name(name.to_owned())));
    }

    /// Do something with the failures that still count.
    fn with_recent<T>(&self, work: impl FnOnce(&mut HashMap<Who, Vec<Duration>>) -> T) -> T {
        let now = self.clock.running();
        // The counts are right also if a thread stopped while it had them.
        let mut failures = self.failures.lock().unwrap_or_else(PoisonError::into_inner);
        failures.retain(|_, times| {
            times.retain(|time| now.saturating_sub(*time) < WINDOW);
            !times.is_empty()
        });
        work(&mut failures)
    }
}

fn both(name: &str, address: Option<IpAddr>) -> [Who; 2] {
    [Who::Name(name.to_owned()), Who::Address(address)]
}
