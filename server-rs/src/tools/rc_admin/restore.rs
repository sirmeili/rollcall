//! A test server's database: the newest live backup, scrubbed so it can't reach the household (no
//! email, Home Assistant or printers, and no device, machine token or push registration that
//! works).
//!
//! It never brings the database up to date: a backup of an older release keeps its tables, so
//! that release starts on it, and the candidate's migrations run at the upgrade. So it uses only
//! tables and columns that every release has had, and leaves out a table that an older one lacks.

use std::fmt;
use std::fs::{self, File};
use std::io;
use std::path::{Path, PathBuf};

use sqlx::{ConnectOptions, Connection, SqliteConnection};
use time::OffsetDateTime;

use super::{Stop, move_old_database};
use crate::backups::backups;
use crate::database::{beside, options};
use crate::python;
use crate::random;
use crate::times::Time;

/// SQLite's files beside a database: a stale one would be replayed into the restored copy.
const SIDE_FILES: [&str; 3] = ["-wal", "-shm", "-journal"];

/// The settings for email (SMTP), and for Home Assistant's MQTT broker and REST events. Firebase's
/// stay, so that notifications work on a test phone.
const SETTINGS: [&str; 11] = [
    "smtp_host",
    "smtp_port",
    "smtp_security",
    "smtp_user",
    "smtp_password",
    "smtp_from",
    "mqtt_url",
    "mqtt_user",
    "mqtt_password",
    "ha_url",
    "ha_token",
];

/// How much was removed.
struct Scrubbed {
    settings: u64,
    printers: u64,
    machine_tokens: u64,
    push_registrations: u64,
    devices_deleted: u64,
    devices_revoked: u64,
}

impl fmt::Display for Scrubbed {
    fn fmt(&self, formatter: &mut fmt::Formatter) -> fmt::Result {
        write!(
            formatter,
            "{}, {}, {}, {}; {} deleted, {} revoked",
            count(self.settings, "setting"),
            count(self.printers, "printer"),
            count(self.machine_tokens, "machine token"),
            count(self.push_registrations, "push registration"),
            count(self.devices_deleted, "device"),
            self.devices_revoked
        )
    }
}

fn count(number: u64, noun: &str) -> String {
    if number == 1 {
        format!("{number} {noun}")
    } else {
        format!("{number} {noun}s")
    }
}

/// Restore and scrub, and say what was restored and removed.
pub async fn restore(folder: &Path, database: Option<PathBuf>) -> Result<String, Stop> {
    let found = backups(folder);
    let Some(newest) = found.last() else {
        return Err(format!("no backup in {}", python::path(folder)).into());
    };
    let target = database.ok_or("DATABASE_URL must be a SQLite file")?;
    copy(newest, &target).map_err(|error| error.to_string())?;
    move_old_database(&target)?;
    let scrubbed = scrub(&target).await?;
    let name = newest.file_name().unwrap_or_default().to_string_lossy();
    Ok(format!("restored {name}; removed {scrubbed}"))
}

/// Replace the database with a copy of the backup's bytes. The backups stay as they are: a copy
/// of the bytes opens nothing in their folder.
fn copy(backup: &Path, target: &Path) -> io::Result<()> {
    if let Some(folder) = target.parent() {
        fs::create_dir_all(folder)?;
    }
    for suffix in SIDE_FILES {
        match fs::remove_file(beside(target, suffix)) {
            Err(error) if error.kind() != io::ErrorKind::NotFound => return Err(error),
            _ => {}
        }
    }
    let partial = beside(target, ".partial");
    // Made as any new file is, with the umask: the backup's own permissions aren't copied.
    io::copy(&mut File::open(backup)?, &mut File::create(&partial)?)?;
    fs::rename(partial, target)
}

async fn scrub(target: &Path) -> Result<Scrubbed, Stop> {
    let mut database = options(target).connect().await?;
    let mut transaction = database.begin_with("BEGIN IMMEDIATE").await?;
    let tables: Vec<String> =
        sqlx::query_scalar("SELECT name FROM sqlite_master WHERE type = 'table'")
            .fetch_all(&mut *transaction)
            .await?;
    let has = |table: &str| tables.iter().any(|name| name == table);
    let mut scrubbed = Scrubbed {
        settings: 0,
        printers: 0,
        machine_tokens: 0,
        push_registrations: 0,
        devices_deleted: 0,
        devices_revoked: 0,
    };
    if has("push_endpoint") {
        let deleted = sqlx::query!("DELETE FROM push_endpoint")
            .execute(&mut *transaction)
            .await?;
        scrubbed.push_registrations = deleted.rows_affected();
    }
    if has("printer_slot") {
        sqlx::query!("DELETE FROM printer_slot")
            .execute(&mut *transaction)
            .await?;
    }
    if has("printer") {
        let deleted = sqlx::query!("DELETE FROM printer")
            .execute(&mut *transaction)
            .await?;
        scrubbed.printers = deleted.rows_affected();
    }
    if has("machine_token") {
        let deleted = sqlx::query!("DELETE FROM machine_token")
            .execute(&mut *transaction)
            .await?;
        scrubbed.machine_tokens = deleted.rows_affected();
    }
    if has("setting") {
        let keys = serde_json::to_string(&SETTINGS).unwrap_or_default();
        let deleted = sqlx::query!(
            "DELETE FROM setting WHERE key IN (SELECT value FROM json_each(?))",
            keys
        )
        .execute(&mut *transaction)
        .await?;
        scrubbed.settings = deleted.rows_affected();
    }
    (scrubbed.devices_deleted, scrubbed.devices_revoked) = devices(&mut transaction).await?;
    transaction.commit().await?;
    database.close().await?;
    Ok(scrubbed)
}

/// Delete the devices that no event names. The rest keep their history, so they are revoked, with
/// a token hash that no token has. Every release has had the device and event tables.
async fn devices(database: &mut SqliteConnection) -> Result<(u64, u64), Stop> {
    let deleted = sqlx::query!(
        "DELETE FROM device
         WHERE id NOT IN (SELECT device_id FROM event WHERE device_id IS NOT NULL)"
    )
    .execute(&mut *database)
    .await?
    .rows_affected();
    let kept = sqlx::query_scalar!("SELECT id FROM device")
        .fetch_all(&mut *database)
        .await?;
    let now = Time::of(OffsetDateTime::now_utc()).stored();
    for id in &kept {
        let bytes = random::bytes::<32>().map_err(|error| error.to_string())?;
        let hash: String = bytes.iter().map(|byte| format!("{byte:02x}")).collect();
        sqlx::query!(
            "UPDATE device SET token_hash = ?, revoked_at = coalesce(revoked_at, ?) WHERE id = ?",
            hash,
            now,
            id
        )
        .execute(&mut *database)
        .await?;
    }
    Ok((deleted, kept.len() as u64))
}
