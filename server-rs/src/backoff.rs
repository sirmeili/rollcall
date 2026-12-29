//! How long to wait before starting the Python server again after it dies.

use std::time::Duration;

const FIRST_DELAY: Duration = Duration::from_secs(1);
const LONGEST_DELAY: Duration = Duration::from_secs(30);
/// After running this long, a crash is a new problem rather than the same one again.
const STEADY: Duration = Duration::from_secs(60);

pub struct Backoff {
    next: Duration,
}

impl Backoff {
    pub fn new() -> Self {
        Self { next: FIRST_DELAY }
    }

    /// The wait after a server that ran for `ran_for`. It doubles with each quick crash.
    pub fn delay_after(&mut self, ran_for: Duration) -> Duration {
        if ran_for >= STEADY {
            self.next = FIRST_DELAY;
        }
        let delay = self.next;
        self.next = (delay * 2).min(LONGEST_DELAY);
        delay
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn delays(backoff: &mut Backoff, ran_for: u64, crashes: usize) -> Vec<u64> {
        (0..crashes)
            .map(|_| backoff.delay_after(Duration::from_secs(ran_for)).as_secs())
            .collect()
    }

    #[test]
    fn quick_crashes_wait_longer_each_time_up_to_half_a_minute() {
        let mut backoff = Backoff::new();

        assert_eq!(delays(&mut backoff, 2, 7), [1, 2, 4, 8, 16, 30, 30]);
    }

    #[test]
    fn a_crash_after_a_steady_minute_starts_over() {
        let mut backoff = Backoff::new();
        delays(&mut backoff, 2, 4);

        assert_eq!(delays(&mut backoff, 60, 1), [1]);
        assert_eq!(delays(&mut backoff, 59, 2), [2, 4]);
    }
}
