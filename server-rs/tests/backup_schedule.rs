//! The nightly backups over several nights. What a backup is, and who is told that one failed, is
//! in nightly_backups.rs.
//!
//! The clock starts on Sunday, November 1st, 2026 at 09:00 UTC.

mod support;

use std::fs;
use std::path::Path;

use rollcall::clock::Clock;
use rollcall::nightly_backups::NightlyBackups;
use support::callers::new_user;
use support::fake_mail::{FakeMail, Refuse};
use support::in_process::InProcess;
use support::waiting::wait_until;
use tempfile::TempDir;
use time::Duration;

/// The backups, and what drops the phones that stopped working (push/stale.rs).
const WAITING: usize = 2;

struct Nights {
    app: InProcess,
    folder: TempDir,
    backups: NightlyBackups,
}

impl Nights {
    async fn start(zone: &str) -> Self {
        Self::start_with(zone, &[], tempfile::tempdir().unwrap()).await
    }

    async fn start_with(zone: &str, settings: &[(&str, &str)], folder: TempDir) -> Self {
        let backups = folder.path().join("backups");
        let mut settings = settings.to_vec();
        settings.extend([("TZ", zone), ("BACKUP_DIR", backups.to_str().unwrap())]);
        let app = InProcess::start_with(&settings).await;
        let backups = app.back_up_nightly().unwrap();
        let nights = Self {
            app,
            folder,
            backups,
        };
        nights.settled().await;
        nights
    }

    /// Wait until the server has done everything that it had to do by now.
    async fn settled(&self) {
        self.waits_for(WAITING).await;
    }

    async fn waits_for(&self, moments: usize) {
        wait_until("the server waits", || self.app.clock.waiting() == moments).await;
    }

    async fn pass(&self, time: Duration) {
        let clock = &self.app.clock;
        let end = clock.now() + time;
        while clock.now() < end {
            clock.pass_to_the_next_moment();
            self.settled().await;
        }
    }

    fn taken(&self) -> Vec<String> {
        names(&self.folder.path().join("backups"))
    }
}

fn names(folder: &Path) -> Vec<String> {
    let Ok(files) = fs::read_dir(folder) else {
        return Vec::new();
    };
    let names = files.map(|file| file.unwrap().file_name().into_string().unwrap());
    let mut names: Vec<_> = names.collect();
    names.sort();
    names
}

#[tokio::test]
async fn a_backup_is_taken_every_night_and_the_newest_14_are_kept() {
    let nights = Nights::start("America/Chicago").await;
    assert!(nights.taken().is_empty());

    nights.pass(Duration::hours(23)).await;
    assert!(nights.taken().is_empty());
    nights.pass(Duration::hours(1)).await;
    assert_eq!(nights.taken(), ["rollcall-20261102T090000Z.db"]);
    nights.pass(Duration::days(15)).await;

    // 03:00 there. The first two of the 16 are gone.
    let kept = 4..=17;
    let kept: Vec<String> = kept
        .map(|day| format!("rollcall-202611{day:02}T090000Z.db"))
        .collect();
    assert_eq!(nights.taken(), kept);
}

/// Saved on the Settings page while the server waits.
#[tokio::test]
async fn a_new_time_zone_moves_the_next_backup() {
    let nights = Nights::start("America/Chicago").await;

    let save = "INSERT INTO setting (key, value, secret, updated_at)
                VALUES ('tz', 'UTC', 0, '2026-11-01 09:00:00.000000')";
    nights.app.sql(save).await;
    nights.pass(Duration::days(1)).await;

    assert_eq!(nights.taken(), ["rollcall-20261102T030000Z.db"]);
}

/// Telling of it goes wrong too. Neither stops the next one.
#[tokio::test]
async fn after_a_failed_backup_the_next_night_is_as_any_other() {
    let mail = FakeMail::start();
    mail.refuse(Refuse::Login, 4);
    let folder = tempfile::tempdir().unwrap();
    let file = folder.path().join("backups");
    fs::write(&file, "a file where the folder should be").unwrap();
    let nights = Nights::start_with("UTC", &mail.settings(), folder).await;
    nights.app.sql(&new_user("boss", "admin")).await;
    let chose = r#"UPDATE user SET email = 'boss@example.com';
                   INSERT INTO notification_choice (user_id, kind, channel, "on")
                   SELECT id, 'backup_failed', 'email', 1 FROM user"#;
    nights.app.sql(chose).await;

    // At 03:00 it fails, and the email too, which then waits for its next try.
    nights.pass(Duration::hours(17)).await;
    let clock = &nights.app.clock;
    clock.pass(Duration::hours(1));
    nights.waits_for(WAITING + 1).await;
    fs::remove_file(&file).unwrap();
    for _ in 2..=3 {
        clock.pass_to_the_next_moment();
        nights.waits_for(WAITING + 1).await;
    }
    clock.pass_to_the_next_moment();
    wait_until("the last try", || mail.attempts() == 4).await;
    nights.pass(Duration::days(1)).await;

    assert_eq!(nights.taken(), ["rollcall-20261103T030000Z.db"]);
}

#[tokio::test]
async fn without_a_folder_for_them_there_are_none() {
    let app = InProcess::start().await;

    assert!(app.back_up_nightly().is_none());
}

/// As the server stops.
#[tokio::test]
async fn none_is_taken_once_they_are_stopped() {
    let nights = Nights::start("UTC").await;
    let Nights {
        app,
        folder,
        backups,
    } = nights;

    backups.stop().await;
    app.clock.pass(Duration::days(2));
    tokio::time::sleep(std::time::Duration::from_millis(200)).await;

    assert!(names(&folder.path().join("backups")).is_empty());
}
