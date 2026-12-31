//! Catalog syncs that start by themselves: at 04:00, daily or on Mondays, or never, and soon after
//! a new install starts. The examples of when 04:00 is are in `src/catalog/schedule.rs`.
//!
//! The clock starts on Sunday, November 1st, 2026 at 09:00 UTC.

mod support;

use axum::body::Body;
use axum::http::Request;
use rollcall::clock::Clock;
use rstest::rstest;
use support::fake_catalog::{FakeCatalog, Reply};
use support::in_process::InProcess;
use support::program::{ADMIN_TOKEN, Program};
use support::waiting::wait_until;
use time::Duration;

/// The schedule, and what drops the phones that stopped working (push/stale.rs), which looks
/// every hour.
const WAITING: usize = 2;

struct Schedule {
    app: InProcess,
    catalog: FakeCatalog,
}

impl Schedule {
    async fn start(schedule: &str) -> Self {
        let app = Self::before_it_starts(schedule).await;
        app.go().await;
        app
    }

    /// One whose catalog was synced already.
    async fn start_synced(schedule: &str) -> Self {
        let app = Self::before_it_starts(schedule).await;
        app.synced().await;
        app.go().await;
        app
    }

    async fn synced(&self) {
        let synced = "INSERT INTO catalog_sync (source, started_at, finished_at, result) VALUES
            ('ofdb', '2026-10-31 04:00:00.000000', '2026-10-31 04:00:01.000000', 'updated'),
            ('bambustudio', '2026-10-31 04:00:00.000000', '2026-10-31 04:00:01.000000', 'updated')";
        self.app.sql(synced).await;
    }

    async fn before_it_starts(schedule: &str) -> Self {
        let catalog = FakeCatalog::start();
        let mut settings = catalog.settings();
        settings.extend([("CATALOG_SYNC", schedule), ("ADMIN_TOKEN", ADMIN_TOKEN)]);
        let app = InProcess::start_with(&settings).await;
        Self { app, catalog }
    }

    async fn go(&self) {
        self.app.sync_by_schedule();
        self.settled().await;
    }

    /// Wait until the server has done everything that it had to do by now.
    async fn settled(&self) {
        wait_until("the server waits", || self.app.clock.waiting() == WAITING).await;
    }

    async fn pass_days(&self, days: i64) {
        let clock = &self.app.clock;
        let end = clock.now() + Duration::days(days);
        while clock.now() < end {
            clock.pass_to_the_next_moment();
            self.settled().await;
        }
    }

    async fn save(&self, schedule: &str) {
        let sql = format!(
            "INSERT OR REPLACE INTO setting (key, value, secret, updated_at)
             VALUES ('catalog_sync', '{schedule}', 0, '2026-11-01 09:00:00.000000')"
        );
        self.app.sql(&sql).await;
    }

    /// When each sync began since the start, to the minute.
    async fn syncs(&self) -> Vec<String> {
        let query = "SELECT group_concat(substr(started_at, 6, 11), ',') FROM catalog_sync
                     WHERE source = 'ofdb' AND started_at > '2026-11-01'";
        let syncs = self.app.value(query).await.unwrap_or_default();
        let syncs = syncs.split(',').filter(|sync| !sync.is_empty());
        syncs.map(str::to_owned).collect()
    }
}

#[tokio::test]
async fn a_new_install_syncs_after_a_minute_and_then_every_morning() {
    let schedule = Schedule::start("daily").await;
    assert!(schedule.syncs().await.is_empty());

    schedule.pass_days(2).await;

    assert_eq!(
        schedule.syncs().await,
        ["11-01 09:01", "11-02 04:00", "11-03 04:00"]
    );
}

#[tokio::test]
async fn a_catalog_that_was_synced_waits_for_the_next_morning() {
    let schedule = Schedule::start_synced("daily").await;

    schedule.pass_days(1).await;

    assert_eq!(schedule.syncs().await, ["11-02 04:00"]);
}

/// As after an update from a version that didn't download BambuStudio's list, or after its first
/// sync failed.
#[rstest]
#[case::the_list("source = 'bambustudio'")]
#[case::the_export("source = 'ofdb'")]
#[tokio::test]
async fn an_install_with_a_file_that_was_never_synced_is_new(#[case] missing: &str) {
    let schedule = Schedule::before_it_starts("daily").await;
    schedule.synced().await;
    let failed = format!("UPDATE catalog_sync SET result = 'failed' WHERE {missing}");
    schedule.app.sql(&failed).await;
    schedule.go().await;

    schedule.pass_days(1).await;

    assert_eq!(schedule.syncs().await, ["11-01 09:01", "11-02 04:00"]);
}

/// November 2nd is a Monday.
#[tokio::test]
async fn weekly_syncs_are_on_mondays() {
    let schedule = Schedule::start_synced("weekly").await;

    schedule.pass_days(9).await;

    assert_eq!(schedule.syncs().await, ["11-02 04:00", "11-09 04:00"]);
}

#[tokio::test]
async fn turned_off_nothing_is_downloaded_until_it_is_turned_on() {
    let schedule = Schedule::start("off").await;
    schedule.pass_days(2).await;
    assert!(schedule.syncs().await.is_empty());
    assert!(schedule.catalog.ofdb.requests().is_empty());

    // Without a restart.
    schedule.save("daily").await;
    schedule.pass_days(1).await;

    assert_eq!(schedule.syncs().await, ["11-04 04:00"]);
}

#[tokio::test]
async fn the_first_sync_can_still_be_turned_off() {
    let schedule = Schedule::start("daily").await;

    schedule.save("off").await;
    schedule.pass_days(1).await;

    assert!(schedule.syncs().await.is_empty());
}

#[tokio::test]
async fn a_changed_time_zone_counts_without_a_restart() {
    let schedule = Schedule::start_synced("daily").await;
    schedule
        .app
        .sql(
            "INSERT INTO setting (key, value, secret, updated_at)
             VALUES ('tz', 'America/New_York', 0, '2026-11-01 09:00:00.000000')",
        )
        .await;

    schedule.pass_days(1).await;

    assert_eq!(schedule.syncs().await, ["11-02 09:00"]);
}

#[tokio::test]
async fn a_failed_sync_is_tried_again_the_next_morning() {
    let schedule = Schedule::start_synced("daily").await;
    let works = schedule.catalog.ofdb.answers_now();
    let fails = Reply::Status(500);
    schedule.catalog.ofdb.serve(&[fails, works]);

    schedule.pass_days(2).await;

    assert_eq!(schedule.syncs().await, ["11-02 04:00", "11-03 04:00"]);
    let results = "SELECT group_concat(result, ' ') FROM catalog_sync WHERE source = 'ofdb'";
    let results = schedule.app.value(results).await;
    assert_eq!(results.as_deref(), Some("updated failed updated"));
}

/// Only one runs at a time, also when an Admin started the other.
#[tokio::test]
async fn while_a_sync_runs_the_schedule_starts_none() {
    let schedule = Schedule::start_synced("daily").await;
    let refresh = Request::post("/api/v1/catalog/sync")
        .header("Authorization", format!("Bearer {ADMIN_TOKEN}"))
        .body(Body::empty())
        .unwrap();
    schedule.catalog.ofdb.hold();

    let meanwhile = async {
        let ofdb = &schedule.catalog.ofdb;
        wait_until("the download starts", || !ofdb.requests().is_empty()).await;
        schedule.pass_days(1).await;
        assert_eq!(ofdb.requests().len(), 1);
        ofdb.release();
    };
    let (answer, ()) = tokio::join!(schedule.app.send(refresh), meanwhile);

    assert_eq!(answer.status, 200, "{}", answer.text);
    assert_eq!(schedule.syncs().await, ["11-01 09:00"]);
    schedule.pass_days(1).await;
    assert_eq!(schedule.syncs().await, ["11-01 09:00", "11-03 04:00"]);
}

#[tokio::test]
async fn an_error_does_not_stop_the_schedule() {
    let schedule = Schedule::start_synced("daily").await;

    schedule
        .app
        .sql("ALTER TABLE catalog_sync RENAME TO gone")
        .await;
    schedule.pass_days(1).await;
    schedule
        .app
        .sql("ALTER TABLE gone RENAME TO catalog_sync")
        .await;
    assert!(schedule.syncs().await.is_empty());
    schedule.pass_days(1).await;

    assert_eq!(schedule.syncs().await, ["11-03 04:00"]);
}

/// Of the two servers, only one may.
#[test]
fn the_program_has_one_schedule() {
    let catalog = FakeCatalog::start();
    let mut settings = catalog.settings();
    settings.extend([("CATALOG_SYNC", "weekly"), ("TZ", "Europe/Berlin")]);

    let program = Program::start_with(&["--listen", "127.0.0.1:0"], &settings);
    program.wait_until_ready();

    let says = "catalog sync: weekly at 04:00 (Europe/Berlin)";
    program.wait_for_log(says, 1);
    assert_eq!(program.log().matches("catalog sync: ").count(), 1);
}
