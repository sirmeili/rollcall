//! What the server does by itself at a fixed hour, in its time zone: the nightly backups and the
//! catalog's syncs.

use std::time::Duration;

use jiff::Timestamp;
use jiff::civil::{Date, time};
use jiff::tz::TimeZone;

use crate::clock::Clock;
use crate::times::Time;

/// The settings are read again this often, so a change to them counts without a restart.
const HOUR: Duration = Duration::from_secs(3600);

/// Wait until the moment that `next` gives for after now. Every hour it is asked again, because
/// the settings may have changed. None: never, as they are now.
pub async fn wait_for_the_next<Next>(clock: &dyn Clock, next: impl Fn(Timestamp) -> Next)
where
    Next: Future<Output = Option<Timestamp>>,
{
    let now = || Time::of(clock.now()).moment();
    let mut due = next(now()).await;
    loop {
        let left = due.map(|due| now().duration_until(due));
        // Now, if that has passed.
        let left = left.map(|left| Duration::try_from(left).unwrap_or_default());
        if left == Some(Duration::ZERO) {
            return;
        }
        let wait = left.unwrap_or(HOUR).min(HOUR);
        clock.wait_until(clock.running() + wait).await;
        if due.is_none_or(|due| now() < due) {
            due = next(now()).await;
        }
    }
}

/// On a day without that hour, it is as long after the one before as usual.
pub fn at_hour(day: Date, hour: i8, zone: &TimeZone) -> Result<Timestamp, jiff::Error> {
    let at = day.to_datetime(time(hour, 0, 0, 0));
    Ok(at.to_zoned_datetime(zone.clone())?.timestamp())
}
