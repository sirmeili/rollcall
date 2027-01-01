//! Refusing a username or an address after too many wrong passwords or setup codes.
//!
//! The counts are kept in memory, so a restart clears them. That is good enough for the handful
//! of people a server has.

use std::collections::HashMap;
use std::net::IpAddr;
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use tokio::sync::Notify;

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

/// One attempt, as it is counted for a name or an address.
struct Counted {
    number: u64,
    /// Whether it was wrong isn't known yet. Until then it counts as if it was.
    in_progress: bool,
    /// When it began, or turned out to be wrong.
    time: Duration,
}

#[derive(Default)]
struct Counts {
    attempts: u64,
    failures: HashMap<Who, Vec<Counted>>,
}

pub struct Throttle {
    clock: Arc<dyn Clock>,
    counts: Mutex<Counts>,
    /// Told whenever an attempt has ended.
    ended: Notify,
}

/// Why an attempt can't begin.
#[derive(Debug, PartialEq)]
enum Full {
    TooManyFailures,
    /// Some of those that count are still in progress, and may be right.
    ForNow,
}

impl Throttle {
    pub fn new(clock: Arc<dyn Clock>) -> Self {
        Self {
            clock,
            counts: Mutex::default(),
            ended: Notify::new(),
        }
    }

    /// Begin an attempt, before looking whether it is right. None if there were too many, and
    /// then this one doesn't count.
    ///
    /// It counts as a failure from now on. Counting it only once it turned out to be wrong would
    /// let any number of guesses through that are made at the same moment. If others in progress
    /// fill the limit, this one waits until it is known whether they were wrong.
    pub async fn begin(&self, name: &str, address: Option<IpAddr>) -> Option<Attempt<'_>> {
        loop {
            // Made before looking, so an attempt that ends in between isn't missed.
            let ended = self.ended.notified();
            match self.try_begin(name, address) {
                Ok(attempt) => return Some(attempt),
                Err(Full::TooManyFailures) => return None,
                Err(Full::ForNow) => ended.await,
            }
        }
    }

    fn try_begin(&self, name: &str, address: Option<IpAddr>) -> Result<Attempt<'_>, Full> {
        let both = [Who::Name(name.to_owned()), Who::Address(address)];
        let time = self.clock.running();
        self.with_recent(|counts| {
            for who in &both {
                let counted = counts.failures.get(who).map_or(&[][..], Vec::as_slice);
                if counted.iter().filter(|it| !it.in_progress).count() >= who.most() {
                    return Err(Full::TooManyFailures);
                }
            }
            let is_full = |who: &Who| counts.failures.get(who).map_or(0, Vec::len) >= who.most();
            if both.iter().any(is_full) {
                return Err(Full::ForNow);
            }
            counts.attempts += 1;
            let number = counts.attempts;
            for who in both.clone() {
                counts.failures.entry(who).or_default().push(Counted {
                    number,
                    in_progress: true,
                    time,
                });
            }
            Ok(Attempt {
                throttle: self,
                both,
                number,
            })
        })
    }

    /// Do something with the attempts that still count.
    fn with_recent<T>(&self, work: impl FnOnce(&mut Counts) -> T) -> T {
        let now = self.clock.running();
        // The counts are right also if a thread stopped while it had them.
        let mut counts = self.counts.lock().unwrap_or_else(PoisonError::into_inner);
        counts.failures.retain(|_, attempts| {
            attempts.retain(|it| it.in_progress || now.saturating_sub(it.time) < WINDOW);
            !attempts.is_empty()
        });
        work(&mut counts)
    }
}

/// An attempt in progress. It stays counted as a failure when it is dropped, also because the
/// client left before the answer.
pub struct Attempt<'a> {
    throttle: &'a Throttle,
    both: [Who; 2],
    number: u64,
}

impl Attempt<'_> {
    /// It was right: don't count it.
    pub fn was_right(self) {
        self.throttle.with_recent(|counts| self.take_back(counts));
    }

    /// It was right: don't count it, and forget the failures for its name. Other attempts in
    /// progress still count. So do failures from the address: whoever tries many usernames may
    /// know the password of one.
    pub fn signed_in(self) {
        self.throttle.with_recent(|counts| {
            self.take_back(counts);
            if let Some(attempts) = counts.failures.get_mut(&self.both[0]) {
                attempts.retain(|it| it.in_progress);
            }
        });
    }

    fn take_back(&self, counts: &mut Counts) {
        for who in &self.both {
            if let Some(attempts) = counts.failures.get_mut(who) {
                attempts.retain(|it| it.number != self.number);
            }
        }
    }
}

impl Drop for Attempt<'_> {
    fn drop(&mut self) {
        let now = self.throttle.clock.running();
        self.throttle.with_recent(|counts| {
            for who in &self.both {
                let attempts = counts.failures.get_mut(who).into_iter().flatten();
                for it in attempts.filter(|it| it.number == self.number) {
                    it.in_progress = false;
                    it.time = now;
                }
            }
        });
        self.throttle.ended.notify_waiters();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::clock::SystemClock;

    fn throttle() -> Throttle {
        Throttle::new(Arc::new(SystemClock::start()))
    }

    #[test]
    fn signing_in_forgets_failures_but_not_other_attempts_in_progress() {
        let throttle = throttle();
        let begin = || throttle.try_begin("alice", None);
        let full = || begin().err().unwrap();
        drop(begin().ok().unwrap());
        drop(begin().ok().unwrap());
        let guesses = [begin().ok().unwrap(), begin().ok().unwrap()];
        let right = begin().ok().unwrap();
        assert_eq!(full(), Full::ForNow);

        right.signed_in();

        let more = [(); 3].map(|()| begin().ok().unwrap());
        assert_eq!(full(), Full::ForNow);
        drop(guesses);
        drop(more);
        assert_eq!(full(), Full::TooManyFailures);
    }

    #[test]
    fn a_right_attempt_leaves_the_counts_as_they_were() {
        let throttle = throttle();
        let begin = |name| throttle.try_begin(name, None).ok();
        for _ in 0..4 {
            drop(begin("alice").unwrap());
        }

        for _ in 0..20 {
            begin("alice").unwrap().was_right();
        }

        drop(begin("alice").unwrap());
        assert!(begin("alice").is_none());
        assert!(begin("bob").is_some());
    }
}
