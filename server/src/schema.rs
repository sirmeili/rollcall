//! The database's tables, which belong to the migrations in `migrations/`: making them for a new
//! install, taking them over from release 1.4.0, and bringing them up to date.
//!
//! Until 1.4.0 the server was in Python, and kept the tables, with Alembic, which notes in the database which
//! of its migrations was the last (the revision). Its last one ever is `LAST_REVISION`, and the
//! first migration here makes the same tables. A database at any other revision is refused, and
//! left exactly as it was, so that 1.4.0 can still open it and bring it to that one.
//!
//! The program may be killed at any point, and carries on from there the next time: SQLite does
//! each migration, and the note that it was done, as a whole or not at all.

use std::error::Error;
use std::fs;
use std::path::Path;

use sqlx::migrate::Migrator;
use sqlx::sqlite::SqliteConnectOptions;
use sqlx::{ConnectOptions, Connection};

use crate::database::{beside, options};
use crate::old_name::{is_half_moved, move_old_database, old_database};

/// Alembic's last revision, 1.4.0's. `migrations/0001_…` writes it into a new database too, so
/// that 1.4.0 still opens that.
const LAST_REVISION: &str = "3a7e1c5d9b42";
/// The migration that makes the tables a 1.4.0 database already has.
const TABLES_OF_1_4_0: i64 = 1;

static MIGRATIONS: Migrator = sqlx::migrate!();

/// What is in the database's file before anything is done to it.
#[derive(PartialEq)]
enum Found {
    /// No tables, or no file at all.
    Nothing,
    /// The tables 1.4.0 left, whether or not a later release has used them since.
    Tables,
}

/// Bring the database up to date, making it if there is none. When this fails because of what
/// is in the database, nothing has been changed.
pub async fn migrate(file: &Path) -> Result<(), Box<dyn Error>> {
    if let Some(folder) = file.parent() {
        fs::create_dir_all(folder)
            .map_err(|error| format!("could not make the folder {}: {error}", folder.display()))?;
    }
    if let Some(old) = old_database(file) {
        // Refused before it gets the new name, by which an old release wouldn't find it. When it
        // is half moved, that was done the last time.
        if !is_half_moved(file) {
            look(&old).await?;
        }
        move_old_database(&old, file)?;
    }
    let found = look(file).await?;
    bring_up_to_date(file, found).await.map_err(|error| {
        let file = file.display();
        format!("could not bring the database {file} up to date: {error}").into()
    })
}

async fn bring_up_to_date(file: &Path, found: Found) -> Result<(), Box<dyn Error>> {
    let mut database = options(file).create_if_missing(true).connect().await?;
    if found == Found::Tables {
        // Only notes that the first migration is done, unless it is noted already.
        MIGRATIONS
            .skip(&mut database, Some(TABLES_OF_1_4_0))
            .await?;
    }
    MIGRATIONS.run(&mut database).await?;
    database.close().await?;
    Ok(())
}

/// Look at what a database holds without changing it, and refuse one that can't be used.
async fn look(file: &Path) -> Result<Found, Box<dyn Error>> {
    // SQLite makes the file before it writes anything into it.
    if !has_content(file) {
        return Ok(Found::Nothing);
    }
    let name = file.display();
    let contents = read(file)
        .await
        .map_err(|error| format!("could not read the database {name}: {error}"))?;
    let found = contents.check().map_err(|problem| {
        format!("the database {name} can't be used: {problem}. Nothing in it was changed")
    })?;
    Ok(found)
}

struct Contents {
    tables: Vec<String>,
    /// Alembic's note of the last migration it did: one revision.
    revisions: Vec<String>,
}

async fn read(file: &Path) -> Result<Contents, sqlx::Error> {
    let mut database = options_to_look(file).connect().await?;
    // sqlx makes its own table first, so it can be there alone when the program was killed.
    let tables: Vec<String> = sqlx::query_scalar(
        "SELECT name FROM sqlite_master WHERE type = 'table' AND name <> '_sqlx_migrations'",
    )
    .fetch_all(&mut database)
    .await?;
    let mut revisions = Vec::new();
    if tables.iter().any(|table| table == "alembic_version") {
        revisions = sqlx::query_scalar("SELECT version_num FROM alembic_version")
            .fetch_all(&mut database)
            .await?;
    }
    database.close().await?;
    Ok(Contents { tables, revisions })
}

impl Contents {
    fn check(&self) -> Result<Found, String> {
        if self.tables.is_empty() {
            return Ok(Found::Nothing);
        }
        if self.revisions == [LAST_REVISION] {
            return Ok(Found::Tables);
        }
        let revision = if self.revisions.is_empty() {
            "none".to_owned()
        } else {
            self.revisions.join(", ")
        };
        Err(format!(
            "it is not from release 1.4.0 (its schema revision is {revision}, not \
             {LAST_REVISION}). If it is from an earlier release, start release 1.4.0 with it \
             once, which updates it, and then this release"
        ))
    }
}

/// How to open a database so that looking at it changes nothing.
fn options_to_look(file: &Path) -> SqliteConnectOptions {
    let options = SqliteConnectOptions::new().filename(file);
    if has_content(&beside(file, "-journal")) {
        // A change was cut short. SQLite can't read the database until it has undone that.
        options
    } else if has_content(&beside(file, "-wal")) {
        // The last changes are still in that file, which stays as it is.
        options.read_only(true)
    } else {
        // The file is whole. Read as one that never changes, it gets no files beside it.
        options.read_only(true).immutable(true)
    }
}

fn has_content(file: &Path) -> bool {
    fs::metadata(file).is_ok_and(|file| file.len() > 0)
}
