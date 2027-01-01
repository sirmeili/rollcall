//! The printers saved in the app. Each one's access code is sealed with the settings key, for that
//! printer only, and opened only to connect to it. A sealed code moved to another printer's row
//! can't be opened.

use sqlx::SqliteConnection;

use super::connection::Printer;
use crate::answers::Failure;
use crate::sealed::SettingsKey;

fn purpose(printer: i64) -> String {
    format!("printer:{printer}:access_code")
}

pub async fn seal_access_code(
    database: &mut SqliteConnection,
    key: &SettingsKey,
    printer: i64,
    code: &str,
) -> Result<(), Failure> {
    let sealed = key.seal(&purpose(printer), code)?;
    sqlx::query!(
        "UPDATE printer SET access_code = ? WHERE id = ?",
        sealed,
        printer
    )
    .execute(database)
    .await?;
    Ok(())
}

/// The plain access code. None: there is none, or this key doesn't open it.
pub fn open_access_code(key: &SettingsKey, printer: i64, sealed: Option<&str>) -> Option<String> {
    key.open(&purpose(printer), sealed?)
}

/// What connecting to a printer needs. None: it is gone, it has no access code that can be
/// opened, or a value is one that no printer can have.
pub async fn usable(
    database: &mut SqliteConnection,
    key: &SettingsKey,
    id: i64,
) -> Result<Option<Printer>, Failure> {
    let found = sqlx::query!(
        "SELECT name, host, port, serial, access_code FROM printer WHERE id = ?",
        id
    )
    .fetch_optional(database)
    .await?;
    let Some(found) = found else { return Ok(None) };
    let Some(access_code) = open_access_code(key, id, found.access_code.as_deref()) else {
        return Ok(None);
    };
    let printer = Printer {
        name: found.name,
        host: found.host,
        port: u16::try_from(found.port).unwrap_or(0),
        serial: found.serial,
        access_code,
    };
    if !printer.is_valid() {
        eprintln!("rollcall: printer {id}: saved values are not usable; not connecting");
        return Ok(None);
    }
    Ok(Some(printer))
}
