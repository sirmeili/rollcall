//! What time it is. A test puts its own clock in the `App`, so it can let a month go by; the
//! program always uses the system's.

use std::time::{Duration, Instant};

use time::OffsetDateTime;

pub trait Clock: Send + Sync {
    /// The date and time.
    fn now(&self) -> OffsetDateTime;

    /// The time since some fixed moment, for measuring how long ago something was. Unlike the
    /// date and time, it never jumps when the system's clock is set.
    fn running(&self) -> Duration;
}

pub struct SystemClock(Instant);

impl SystemClock {
    pub fn start() -> Self {
        Self(Instant::now())
    }
}

impl Clock for SystemClock {
    fn now(&self) -> OffsetDateTime {
        OffsetDateTime::now_utc()
    }

    fn running(&self) -> Duration {
        self.0.elapsed()
    }
}
