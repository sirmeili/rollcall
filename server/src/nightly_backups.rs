//! A backup of the database at 03:00 every night, in the server's time zone, if BACKUP_DIR is set.
//! `backups.rs` takes it, and keeps the newest 14.
//!
//! One that fails is logged, told to the Admins who chose to hear of it, and tried again the next
//! night.

use std::path::PathBuf;
use std::time::Duration;

use jiff::tz::TimeZone;
use jiff::{Timestamp, ToSpan};
use tokio::sync::watch;
use tokio::task::JoinHandle;
use tokio::time::timeout;

use crate::answers::Failure;
use crate::app::App;
use crate::backups::{back_up, remove_old};
use crate::daily::{at_hour, wait_for_the_next};
use crate::{dates, notifications, saved};

const HOUR_OF_THE_NIGHT: i8 = 3;
/// How long the server waits for a backup that is being taken when it stops. One that is cut off
/// leaves only a file that doesn't count as a backup.
const PATIENCE: Duration = Duration::from_secs(5);

pub struct NightlyBackups {
    stopping: watch::Sender<bool>,
    task: JoinHandle<()>,
}

impl NightlyBackups {
    /// Start them, until `stop`. None: there is no folder for them.
    pub fn start(app: &App) -> Option<Self> {
        let folder = app.settings.backup_dir.clone()?;
        let (stopping, mut stop) = watch::channel(false);
        let nights = Nights {
            app: app.clone(),
            folder,
        };
        let task = tokio::spawn(async move {
            nights.say_when().await;
            loop {
                tokio::select! {
                    () = nights.wait() => {}
                    _ = stop.wait_for(|stopping| *stopping) => return,
                }
                nights.back_up().await;
            }
        });
        Some(Self { stopping, task })
    }

    pub async fn stop(self) {
        // Either fails only when the task has ended already, which is what is wanted.
        let _ = self.stopping.send(true);
        let _ = timeout(PATIENCE, self.task).await;
    }
}

struct Nights {
    app: App,
    folder: PathBuf,
}

impl Nights {
    async fn say_when(&self) {
        let connections = self.app.database.connections();
        match saved::time_zone(connections, &self.app.settings).await {
            Ok(zone) => {
                let folder = self.folder.display();
                eprintln!(
                    "rollcall: nightly backups at {HOUR_OF_THE_NIGHT:02}:00 ({zone}) to {folder}"
                );
            }
            Err(error) => eprintln!("rollcall: nightly backups: {error}"),
        }
    }

    async fn wait(&self) {
        wait_for_the_next(self.app.clock().as_ref(), |now| self.next_or_none(now)).await;
    }

    async fn next_or_none(&self, now: Timestamp) -> Option<Timestamp> {
        let next = self.next(now).await;
        next.inspect_err(|failure| {
            eprintln!("rollcall: when the next nightly backup is: {failure:?}");
        })
        .ok()
    }

    async fn next(&self, now: Timestamp) -> Result<Timestamp, Failure> {
        let mut database = self.app.database.connections().acquire().await?;
        let zone = dates::time_zone(&mut database, &self.app.settings).await?;
        next_backup(now, &zone).map_err(|error| Failure::broken("the next nightly backup", error))
    }

    async fn back_up(&self) {
        match self.try_to_back_up().await {
            Ok(said) => eprintln!("rollcall: {said}"),
            Err(why) => {
                eprintln!("rollcall: nightly backup failed: {why}");
                let notification = notifications::backup_failed(one_line(&why));
                notifications::send(&self.app, &notification).await;
            }
        }
    }

    async fn try_to_back_up(&self) -> Result<String, String> {
        let now = self.app.clock().now();
        let written = back_up(&self.app.settings.database, &self.folder, now).await?;
        let removed = remove_old(&self.folder).await?;
        let written = written.display();
        Ok(format!("backup written: {written} ({removed} old removed)"))
    }
}

/// The first 03:00 after `now`.
fn next_backup(now: Timestamp, zone: &TimeZone) -> Result<Timestamp, jiff::Error> {
    let today = now.to_zoned_datetime(zone.clone()).date();
    let due = at_hour(today, HOUR_OF_THE_NIGHT, zone)?;
    if due > now {
        return Ok(due);
    }
    at_hour(today.checked_add(1.day())?, HOUR_OF_THE_NIGHT, zone)
}

/// The first line of an error, without a full stop: the sentence it goes into has its own.
fn one_line(error: &str) -> &str {
    let line = error.trim().lines().next().unwrap_or_default();
    line.trim_end_matches('.')
}

#[cfg(test)]
mod tests {
    use rstest::rstest;

    use super::*;

    #[rstest]
    #[case::a_minute_before("2026-11-10T08:59:00Z", "America/Chicago", "2026-11-10T09:00:00Z")]
    #[case::exactly_then("2026-11-10T09:00:00Z", "America/Chicago", "2026-11-11T09:00:00Z")]
    #[case("2026-11-10T12:00:00Z", "UTC", "2026-11-11T03:00:00Z")]
    #[case("2026-11-10T01:00:00Z", "UTC", "2026-11-10T03:00:00Z")]
    #[case("2026-11-10T12:00:00Z", "Asia/Tokyo", "2026-11-10T18:00:00Z")]
    // Daylight saving time ends on November 1st, and starts on March 8th.
    #[case("2026-10-31T12:00:00Z", "America/Chicago", "2026-11-01T09:00:00Z")]
    #[case("2026-10-30T12:00:00Z", "America/Chicago", "2026-10-31T08:00:00Z")]
    #[case("2026-03-07T12:00:00Z", "America/Chicago", "2026-03-08T08:00:00Z")]
    fn a_backup_is_at_three_in_the_time_zone(
        #[case] now: Timestamp,
        #[case] zone: &str,
        #[case] next: Timestamp,
    ) {
        let zone = TimeZone::get(zone).unwrap();
        assert_eq!(next_backup(now, &zone).unwrap(), next);
    }

    #[test]
    fn the_reason_is_the_first_line_without_a_full_stop() {
        assert_eq!(one_line("Disk full.\nTry again"), "Disk full");
        assert_eq!(one_line("disk full"), "disk full");
    }
}
