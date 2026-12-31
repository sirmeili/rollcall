//! Syncing the catalog by itself: at 04:00 every day, or on Mondays, in the server's time zone.
//! Turned off, only Refresh now syncs it. A new install syncs a minute after it starts.
//!
//! A sync that fails is tried again at the next time, and not sooner. Only this process does
//! this, not the Python server.

use std::sync::Arc;
use std::time::Duration;

use jiff::civil::{Weekday, time};
use jiff::tz::TimeZone;
use jiff::{Timestamp, ToSpan};
use tokio::task::JoinHandle;

use super::read::CATALOG;
use super::sync::CatalogSync;
use crate::answers::Failure;
use crate::app::App;
use crate::app_settings::read_group;
use crate::{dates, saved};

const OFF: &str = "off";
const WEEKLY: &str = "weekly";
const BEFORE_THE_FIRST: Duration = Duration::from_secs(60);
/// The settings are read again this often, so a change to them counts without a restart.
const HOUR: Duration = Duration::from_secs(3600);

pub struct CatalogSchedule(JoinHandle<()>);

impl CatalogSchedule {
    /// Start it, until `stop`.
    pub fn start(app: &App) -> Self {
        Self(tokio::spawn(keep_syncing(app.catalog.clone())))
    }

    /// A sync that is running isn't stopped by this, but ends with the program. What it was
    /// about to store is then not stored.
    pub fn stop(&self) {
        self.0.abort();
    }
}

async fn keep_syncing(catalog: Arc<CatalogSync>) {
    let wait = async |time| {
        let clock = &catalog.clock;
        clock.wait_until(clock.running() + time).await;
    };
    match catalog.first_sync_is_due().await {
        Ok(true) => {
            wait(BEFORE_THE_FIRST).await;
            // It may have been turned off meanwhile.
            if catalog.schedule().await.is_ok_and(|it| it != OFF) {
                catalog.sync_by_itself().await;
            }
        }
        Ok(false) => {}
        Err(failure) => told(&failure),
    }
    loop {
        let mut due = catalog.next_or_none().await;
        loop {
            let left = due.map(|due| catalog.moment().duration_until(due));
            // Now, if that has passed.
            let left = left.map(|left| Duration::try_from(left).unwrap_or_default());
            if left == Some(Duration::ZERO) {
                break;
            }
            wait(left.unwrap_or(HOUR).min(HOUR)).await;
            if due.is_none_or(|due| catalog.moment() < due) {
                due = catalog.next_or_none().await;
            }
        }
        catalog.sync_by_itself().await;
    }
}

fn told(failure: &Failure) {
    eprintln!("rollcall: a catalog sync of the schedule: {failure:?}");
}

impl CatalogSync {
    fn moment(&self) -> Timestamp {
        self.now().moment()
    }

    /// Whether syncing is on, but one of the files was never synced. Says in the log what the
    /// schedule is.
    async fn first_sync_is_due(&self) -> Result<bool, Failure> {
        let schedule = self.schedule().await?;
        let connections = self.database.connections();
        let zone = saved::time_zone(connections, &self.settings).await?;
        eprintln!("rollcall: catalog sync: {schedule} at 04:00 ({zone})");
        Ok(schedule != OFF && self.is_missing_a_file().await?)
    }

    /// What doesn't work is logged, and tried again the next time.
    async fn sync_by_itself(self: &Arc<Self>) {
        if let Err(failure) = self.sync().await {
            told(&failure);
        }
    }

    async fn schedule(&self) -> Result<String, Failure> {
        let settings = read_group(CATALOG, &self.database, &self.settings).await?;
        let mut settings = settings.into_iter();
        let schedule = settings.find(|setting| setting.definition.key == "catalog_sync");
        let schedule = schedule.and_then(|setting| setting.value);
        Ok(schedule.unwrap_or(OFF.to_owned()))
    }

    /// When the next sync after `now` is, by the settings as they are now.
    async fn next(&self, now: Timestamp) -> Result<Option<Timestamp>, Failure> {
        let schedule = self.schedule().await?;
        let mut database = self.database.connections().acquire().await?;
        let zone = dates::time_zone(&mut database, &self.settings).await?;
        next_sync(now, &zone, &schedule)
            .map_err(|error| Failure::broken("the next catalog sync", error))
    }

    async fn next_or_none(&self) -> Option<Timestamp> {
        self.next(self.moment()).await.unwrap_or_else(|failure| {
            told(&failure);
            None
        })
    }
}

/// The first 04:00 after `now` on a day that is the schedule's. None: it is off.
fn next_sync(
    now: Timestamp,
    zone: &TimeZone,
    schedule: &str,
) -> Result<Option<Timestamp>, jiff::Error> {
    if schedule == OFF {
        return Ok(None);
    }
    let mut day = now.to_zoned_datetime(zone.clone()).date();
    loop {
        // On a day without a 04:00, it is as long after 03:00 as usual.
        let due = day
            .to_datetime(time(4, 0, 0, 0))
            .to_zoned_datetime(zone.clone())?;
        let is_its_day = schedule != WEEKLY || day.weekday() == Weekday::Monday;
        if is_its_day && due.timestamp() > now {
            return Ok(Some(due.timestamp()));
        }
        day = day.checked_add(1.day())?;
    }
}

#[cfg(test)]
mod tests {
    use rstest::rstest;

    use super::*;

    const NEW_YORK: &str = "America/New_York";

    #[rstest]
    // Before 04:00 it is that day, and from then on the next.
    #[case("2026-11-10T08:00:00Z", NEW_YORK, "daily", "2026-11-10T09:00:00Z")]
    #[case("2026-11-10T09:00:00Z", NEW_YORK, "daily", "2026-11-11T09:00:00Z")]
    #[case("2026-11-10T12:00:00Z", "UTC", "daily", "2026-11-11T04:00:00Z")]
    // Daylight saving time ends on November 1st, and starts on March 8th.
    #[case("2026-10-31T12:00:00Z", NEW_YORK, "daily", "2026-11-01T09:00:00Z")]
    #[case("2026-03-07T12:00:00Z", NEW_YORK, "daily", "2026-03-08T08:00:00Z")]
    // A Tuesday, a Monday before and at 04:00, and a Sunday.
    #[case("2026-11-10T12:00:00Z", "UTC", "weekly", "2026-11-16T04:00:00Z")]
    #[case("2026-11-16T03:59:00Z", "UTC", "weekly", "2026-11-16T04:00:00Z")]
    #[case("2026-11-16T04:00:00Z", "UTC", "weekly", "2026-11-23T04:00:00Z")]
    #[case("2026-11-15T23:00:00Z", "UTC", "weekly", "2026-11-16T04:00:00Z")]
    // Monday in UTC, but still Sunday there.
    #[case("2026-11-16T02:00:00Z", NEW_YORK, "weekly", "2026-11-16T09:00:00Z")]
    fn a_sync_is_at_four_in_the_time_zone(
        #[case] now: Timestamp,
        #[case] zone: &str,
        #[case] schedule: &str,
        #[case] next: Timestamp,
    ) {
        let zone = TimeZone::get(zone).unwrap();
        assert_eq!(next_sync(now, &zone, schedule).unwrap(), Some(next));
        assert_eq!(next_sync(now, &zone, "off").unwrap(), None);
    }
}
