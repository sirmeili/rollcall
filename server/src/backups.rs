//! Backups of the database: a copy taken while the server goes on using it, and the newest 14
//! kept. `nightly_backups.rs` takes one every night, and `rc-admin backup` takes one now.
//!
//! File names use UTC, like `rollcall-20261110T080000Z.db`, so they sort in order whatever the
//! time zone. Backups from before the rename, `filament-<time>.db`, are listed and removed with
//! them, by time.
//!
//! The settings key is never copied: a backup holds the saved secrets only sealed.

use std::fs::{self, Permissions};
use std::io;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::sync::LazyLock;
use std::time::Duration;

use regex::Regex;
use sqlx::sqlite::{SqliteConnectOptions, SqliteJournalMode};
use sqlx::{ConnectOptions, Connection};
use time::macros::format_description;
use time::{OffsetDateTime, UtcOffset};
use tokio::task::spawn_blocking;

use crate::database::beside;
use crate::python::file_error;

/// How many are kept.
const KEEP: usize = 14;
/// As long as the server waits for the database (`database.rs`).
const BUSY_TIMEOUT: Duration = Duration::from_secs(5);

static NAME: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"^(?:rollcall|filament)-(?P<time>\d{8}T\d{6}Z)\.db$").expect("a valid pattern")
});

/// The name of a backup taken at `now`.
pub fn name(now: OffsetDateTime) -> String {
    let format = format_description!("rollcall-[year][month][day]T[hour][minute][second]Z.db");
    now.to_offset(UtcOffset::UTC)
        .format(format)
        .expect("a time has every part of the name")
}

/// Copy the database into `folder` while it stays in use. The copy is written under another name
/// and renamed once it is whole, so a backup is never half written. It holds password hashes and
/// sealed secrets, so only the server's user may read it.
///
/// What goes wrong is told as Python told it, since Admins are told (`notifications/backup.rs`).
pub async fn back_up(source: &Path, folder: &Path, now: OffsetDateTime) -> Result<PathBuf, String> {
    let target = folder.join(name(now));
    let partial = beside(&target, ".partial");
    let (new_folder, old_partial) = (folder.to_owned(), partial.clone());
    away_from_the_runtime(move || {
        fs::create_dir_all(&new_folder).map_err(|error| file_error(&error, &new_folder))?;
        remove_if_there(&old_partial)
    })
    .await?;
    // Without a journal mode, so the source is left in its own.
    let options = SqliteConnectOptions::new()
        .filename(source)
        .busy_timeout(BUSY_TIMEOUT);
    let copy = async {
        let mut database = options.connect().await?;
        // One read transaction: what was committed when it started, the -wal file's part too.
        sqlx::query("VACUUM INTO ?")
            .bind(partial.to_string_lossy().into_owned())
            .execute(&mut database)
            .await?;
        database.close().await?;
        // In WAL mode, as the live database is, which the copy isn't.
        let copy = SqliteConnectOptions::new()
            .filename(&partial)
            .journal_mode(SqliteJournalMode::Wal);
        copy.connect().await?.close().await
    };
    copy.await.map_err(|error| match error {
        sqlx::Error::Database(error) => error.message().to_owned(),
        error => error.to_string(),
    })?;
    away_from_the_runtime(move || {
        let only_the_server = Permissions::from_mode(0o600);
        fs::set_permissions(&partial, only_the_server)
            .map_err(|error| file_error(&error, &partial))?;
        fs::rename(&partial, &target).map_err(|error| file_error(&error, &target))?;
        Ok(target)
    })
    .await
}

/// Work on files where it may take its time: a backup folder can be a slow disk.
async fn away_from_the_runtime<T: Send + 'static>(
    work: impl FnOnce() -> Result<T, String> + Send + 'static,
) -> Result<T, String> {
    spawn_blocking(work)
        .await
        .map_err(|error| error.to_string())?
}

fn remove_if_there(file: &Path) -> Result<(), String> {
    match fs::remove_file(file) {
        Err(error) if error.kind() != io::ErrorKind::NotFound => Err(file_error(&error, file)),
        _ => Ok(()),
    }
}

/// The backups in `folder`, oldest first. Other files are left alone.
pub fn backups(folder: &Path) -> Vec<PathBuf> {
    let Ok(entries) = fs::read_dir(folder) else {
        return vec![];
    };
    let mut timed: Vec<(String, PathBuf)> = entries
        .filter_map(|entry| {
            let path = entry.ok()?.path();
            let name = path.file_name()?.to_str()?;
            let time = NAME.captures(name)?["time"].to_owned();
            path.is_file().then_some((time, path))
        })
        .collect();
    timed.sort();
    timed.into_iter().map(|(_, path)| path).collect()
}

/// Delete all but the newest backups that are kept, and return how many were deleted.
pub async fn remove_old(folder: &Path) -> Result<usize, String> {
    let folder = folder.to_owned();
    away_from_the_runtime(move || Ok(prune(&folder, KEEP)?.len())).await
}

/// Delete all but the newest `keep` backups, and return those deleted.
fn prune(folder: &Path, keep: usize) -> Result<Vec<PathBuf>, String> {
    let mut old = backups(folder);
    old.truncate(old.len().saturating_sub(keep));
    for path in &old {
        fs::remove_file(path).map_err(|error| file_error(&error, path))?;
    }
    Ok(old)
}

#[cfg(test)]
mod tests {
    use time::macros::datetime;

    use super::*;

    fn write(folder: &Path, names: &[&str]) {
        for name in names {
            fs::write(folder.join(name), "x").unwrap();
        }
    }

    fn names(paths: &[PathBuf]) -> Vec<&str> {
        let names = paths.iter().map(|path| path.file_name().unwrap());
        names.map(|name| name.to_str().unwrap()).collect()
    }

    #[test]
    fn a_backup_is_named_by_its_time_in_utc() {
        assert_eq!(
            name(datetime!(2026-11-10 03:00:00 -06:00)),
            "rollcall-20261110T090000Z.db"
        );
    }

    #[test]
    fn old_backups_are_listed_and_removed_with_new_ones_by_time() {
        let folder = tempfile::tempdir().unwrap();
        let backups = [
            "filament-20261101T090000Z.db",
            "rollcall-20261102T090000Z.db",
            "filament-20261103T090000Z.db",
            "rollcall-20261104T090000Z.db",
        ];
        write(folder.path(), &backups);
        write(
            folder.path(),
            &["notes.txt", "filament-old.db", "rollcall-x.db"],
        );
        fs::create_dir(folder.path().join("rollcall-20261105T090000Z.db")).unwrap();

        assert_eq!(names(&super::backups(folder.path())), backups);

        let removed = prune(folder.path(), 2).unwrap();

        assert_eq!(names(&removed), backups[..2]);
        assert_eq!(names(&super::backups(folder.path())), backups[2..]);
        assert!(folder.path().join("notes.txt").exists());
    }

    #[test]
    fn a_missing_folder_has_none_and_none_may_be_kept() {
        let folder = tempfile::tempdir().unwrap();
        assert!(
            prune(&folder.path().join("missing"), KEEP)
                .unwrap()
                .is_empty()
        );
        write(folder.path(), &["rollcall-20261101T090000Z.db"]);

        assert_eq!(prune(folder.path(), 0).unwrap().len(), 1);
    }

    #[tokio::test]
    async fn one_left_half_written_is_replaced() {
        let folder = tempfile::tempdir().unwrap();
        let source = folder.path().join("rollcall.db");
        let options = SqliteConnectOptions::new()
            .filename(&source)
            .create_if_missing(true);
        let mut database = options.connect().await.unwrap();
        sqlx::raw_sql(
            "CREATE TABLE spool (id INTEGER PRIMARY KEY); INSERT INTO spool DEFAULT VALUES",
        )
        .execute(&mut database)
        .await
        .unwrap();
        database.close().await.unwrap();
        let backups = folder.path().join("backups");
        fs::create_dir(&backups).unwrap();
        let now = datetime!(2026-11-10 09:00:00 UTC);
        write(&backups, &["rollcall-20261110T090000Z.db.partial"]);

        let backup = back_up(&source, &backups, now).await.unwrap();

        assert_eq!(
            names(std::slice::from_ref(&backup)),
            ["rollcall-20261110T090000Z.db"]
        );
        assert_eq!(fs::read_dir(&backups).unwrap().count(), 1);
        let options = SqliteConnectOptions::new().filename(&backup);
        let mut copy = options.connect().await.unwrap();
        let count: i64 = sqlx::query_scalar("SELECT count(*) FROM spool")
            .fetch_one(&mut copy)
            .await
            .unwrap();
        assert_eq!(count, 1);
    }

    #[tokio::test]
    async fn what_cannot_be_copied_is_told() {
        let folder = tempfile::tempdir().unwrap();
        let source = folder.path().join("rollcall.db");
        fs::write(&source, "not a database\nat all").unwrap();

        let error = back_up(&source, folder.path(), OffsetDateTime::now_utc()).await;

        assert_eq!(error.unwrap_err(), "file is not a database");
    }
}
