//! The settings in use, for the tools that run beside the server: what is saved in the app wins
//! over `.env`, as in the server.
//!
//! The server's database and key are only read. Nothing is made or brought up to date, and
//! without the key, saved secrets count as unreadable.

use std::collections::HashMap;
use std::path::PathBuf;

use serde_json::from_str;
use sqlx::{Connection, FromRow, SqliteConnection};

use crate::app_settings::{Current, Starting, current_settings};
use crate::database::options;
use crate::decoder::read_salt;
use crate::printer::connection::Printer;
use crate::sealed::SettingsKey;
use crate::settings::{DATABASE_URL, database_file};
use crate::variables::Variables;

const SALT: &str = "bambu_kdf_salt";

pub struct Saved {
    variables: Variables,
    /// The server's database, if it has been made.
    database: Option<PathBuf>,
    key: Option<SettingsKey>,
}

/// The tag key constant.
pub enum Salt {
    Set(Vec<u8>),
    NotSet,
    /// One is saved in the app, and its key is missing or another.
    Unreadable,
}

#[derive(FromRow)]
struct SavedPrinter {
    id: i64,
    name: String,
    host: String,
    port: i64,
    serial: String,
    access_code: Option<String>,
}

impl Saved {
    pub fn read() -> Result<Self, String> {
        let variables = Variables::read();
        let file = database_file(&variables.get_or("DATABASE_URL", DATABASE_URL))?;
        let setting = variables.get("SETTINGS_KEY");
        Ok(Self {
            key: SettingsKey::read(setting.as_deref(), &file)?,
            database: Some(file).filter(|file| file.exists()),
            variables,
        })
    }

    pub async fn salt(&self) -> Result<Salt, String> {
        let from_env = self.variables.get("BAMBU_KDF_SALT").unwrap_or_default();
        let from_env = salt(from_env.trim())?;
        let Some(mut database) = self.open("setting").await? else {
            return Ok(from_env);
        };
        let row: Option<(String, bool)> =
            sqlx::query_as("SELECT value, secret FROM setting WHERE key = ?")
                .bind(SALT)
                .fetch_optional(&mut database)
                .await
                .map_err(unusable)?;
        match row {
            None => Ok(from_env),
            // Turned off in the app.
            Some((value, _)) if value.is_empty() => Ok(Salt::NotSet),
            Some((value, false)) => salt(&value),
            Some((value, true)) => match self.unseal(SALT, &value) {
                Some(value) => salt(&value),
                None => Ok(Salt::Unreadable),
            },
        }
    }

    /// Every setting of a group, and whether the server's database was found. Without it, only
    /// `.env` and the defaults count.
    pub async fn group(&self, name: &str) -> Result<(Vec<Current>, bool), String> {
        let starting = Starting::read(&self.variables);
        let open = |key: &str, sealed: &str| self.unseal(key, sealed);
        let Some(mut database) = self.open("setting").await? else {
            let found = current_settings(name, HashMap::new(), &starting, open);
            return Ok((found, false));
        };
        let rows: Vec<(String, String, bool)> =
            sqlx::query_as("SELECT key, value, secret FROM setting")
                .fetch_all(&mut database)
                .await
                .map_err(unusable)?;
        let saved = rows
            .into_iter()
            .map(|(key, value, secret)| (key, (value, secret)))
            .collect();
        Ok((current_settings(name, saved, &starting, open), true))
    }

    /// The printers saved in the app, then those in PRINTERS that aren't saved yet.
    pub async fn printers(&self) -> Result<Vec<Printer>, String> {
        let from_env = printers(&self.variables.get_or("PRINTERS", "[]"))?;
        let mut found = self.saved_printers().await?;
        let new = |printer: &Printer| found.iter().all(|saved| saved.serial != printer.serial);
        let mut from_env: Vec<Printer> = from_env.into_iter().filter(new).collect();
        found.append(&mut from_env);
        Ok(found)
    }

    async fn saved_printers(&self) -> Result<Vec<Printer>, String> {
        // Without this table the database is from before printers were saved in the app.
        let Some(mut database) = self.open("seeded_printer").await? else {
            return Ok(vec![]);
        };
        let rows: Vec<SavedPrinter> = sqlx::query_as(
            "SELECT id, name, host, port, serial, access_code FROM printer ORDER BY id",
        )
        .fetch_all(&mut database)
        .await
        .map_err(unusable)?;
        Ok(rows
            .into_iter()
            .filter_map(|row| self.printer(row))
            .collect())
    }

    /// None without an access code that can be read.
    fn printer(&self, row: SavedPrinter) -> Option<Printer> {
        let purpose = format!("printer:{}:access_code", row.id);
        let printer = Printer {
            name: row.name,
            host: row.host,
            port: u16::try_from(row.port).unwrap_or(0),
            serial: row.serial,
            access_code: self.unseal(&purpose, &row.access_code?)?,
        };
        if !printer.is_valid() {
            eprintln!(
                "printer {}: saved values are not usable; not connecting",
                row.id
            );
            return None;
        }
        Some(printer)
    }

    fn unseal(&self, purpose: &str, sealed: &str) -> Option<String> {
        self.key.as_ref()?.open(purpose, sealed)
    }

    /// The database, if it is new enough to have `table`.
    async fn open(&self, table: &str) -> Result<Option<SqliteConnection>, String> {
        let Some(file) = &self.database else {
            return Ok(None);
        };
        let options = options(file);
        let connecting = SqliteConnection::connect_with(&options);
        let mut database = connecting.await.map_err(unusable)?;
        let found: i64 = sqlx::query_scalar(
            "SELECT count(*) FROM sqlite_master WHERE type = 'table' AND name = ?",
        )
        .bind(table)
        .fetch_one(&mut database)
        .await
        .map_err(unusable)?;
        Ok((found > 0).then_some(database))
    }
}

fn unusable(error: sqlx::Error) -> String {
    format!("could not read the server's database: {error}")
}

/// The messages never repeat the value.
fn salt(hex: &str) -> Result<Salt, String> {
    if hex.is_empty() {
        return Ok(Salt::NotSet);
    }
    read_salt(hex)
        .map(Salt::Set)
        .ok_or("BAMBU_KDF_SALT must be hex (an even number of digits, at most 128)".to_owned())
}

/// The messages never repeat the value, which holds access codes.
fn printers(json: &str) -> Result<Vec<Printer>, String> {
    let printers: Vec<Printer> = from_str(json).map_err(|error| {
        let (line, column) = (error.line(), error.column());
        format!("PRINTERS is not a list of printers: line {line}, column {column}")
    })?;
    for (number, printer) in printers.iter().enumerate() {
        if !printer.is_valid() {
            return Err(format!("PRINTERS: printer {} is not usable", number + 1));
        }
        if printers[..number]
            .iter()
            .any(|other| other.serial == printer.serial)
        {
            return Err("PRINTERS: each printer needs its own serial".to_owned());
        }
    }
    Ok(printers)
}
