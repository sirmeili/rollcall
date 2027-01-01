//! The SQLite database.
//!
//! schema.rs brings it up to date before anything here opens it.
//!
//! Two processes can use it at once, such as the server and `rc-admin`, because of write-ahead
//! logging, which lets one read while the other writes, and the busy timeout: only one can write
//! at a time, and the other waits for it.
//! Keep every write short, and never hold a transaction open while waiting for anything else.

use std::path::{Path, PathBuf};
use std::time::Duration;

use sqlx::sqlite::{SqliteConnectOptions, SqliteJournalMode, SqlitePool, SqlitePoolOptions};
use sqlx::{Sqlite, Transaction};

/// How long one that wants to write waits for the other.
const BUSY_TIMEOUT: Duration = Duration::from_secs(5);
/// SQLite answers in well under a millisecond, so a few connections serve many clients.
const CONNECTIONS: u32 = 4;

/// How to open the database.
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

    /// A transaction that changes something. Nothing is changed until it is committed.
    ///
    /// It waits for its turn to write before it reads anything, so what it reads is still true
    /// when it writes. One that read first could find that something else had written since,
    /// and SQLite would refuse it at once: waiting doesn't help then.
    ///
    /// Until it is committed, run every query on it, and none on `connections()`: those who wait
    /// for their turn may have every other connection, so it would wait for them.
    ///
    /// A change of one statement needs no transaction.
    pub async fn write(&self) -> Result<Transaction<'static, Sqlite>, sqlx::Error> {
        self.pool.begin_with("BEGIN IMMEDIATE").await
    }

    /// Close every connection. The last one to close, in any process, moves what is in the
    /// `-wal` file into the database and deletes it.
    pub async fn close(&self) {
        self.pool.close().await;
    }
}
