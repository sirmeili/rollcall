//! The SQLite database, which the Python server also uses (ADR-0034).
//!
//! schema.rs brings it up to date before anything here opens it, and before the Python server
//! starts.
//!
//! Two processes can use it at once because of write-ahead logging, which lets one read while the
//! other writes, and the busy timeout: only one can write at a time, and the other waits for it.
//! Keep every write short, and never hold a transaction open while waiting for anything else.

use std::path::{Path, PathBuf};
use std::time::Duration;

use sqlx::sqlite::{SqliteConnectOptions, SqliteJournalMode, SqlitePool, SqlitePoolOptions};

/// The same as the Python server's (`db/engine.py`).
const BUSY_TIMEOUT: Duration = Duration::from_secs(5);
/// SQLite answers in well under a millisecond, so a few connections serve many clients.
const CONNECTIONS: u32 = 4;

/// How to open the database, as the Python server does.
pub fn options(file: &Path) -> SqliteConnectOptions {
    SqliteConnectOptions::new()
        .filename(file)
        .create_if_missing(false)
        .journal_mode(SqliteJournalMode::Wal)
        .busy_timeout(BUSY_TIMEOUT)
        .foreign_keys(true)
}

/// A file that SQLite keeps beside the database, such as `rollcall.db-wal`.
pub fn beside(file: &Path, suffix: &str) -> PathBuf {
    let mut name = file.as_os_str().to_owned();
    name.push(suffix);
    PathBuf::from(name)
}

#[derive(Clone)]
pub struct Database {
    pool: SqlitePool,
}

impl Database {
    /// Nothing is opened yet.
    pub fn new(file: &Path) -> Self {
        Self {
            pool: SqlitePoolOptions::new()
                .max_connections(CONNECTIONS)
                .connect_lazy_with(options(file)),
        }
    }

    /// The connections to run queries on.
    pub fn connections(&self) -> &SqlitePool {
        &self.pool
    }

    /// Close every connection. The last one to close, in either process, moves what is in the
    /// `-wal` file into the database and deletes it.
    pub async fn close(&self) {
        self.pool.close().await;
    }
}
