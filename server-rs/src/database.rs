//! The SQLite database, which the Python server also uses (ADR-0034).
//!
//! The Python server owns the schema: it creates the file and runs the migrations when it starts.
//! So nothing here touches the database until that has happened once. After that it can be used
//! even while the Python server restarts.
//!
//! Two processes can use it at once because of write-ahead logging, which lets one read while the
//! other writes, and the busy timeout: only one can write at a time, and the other waits for it.
//! Keep every write short, and never hold a transaction open while waiting for anything else.

use std::path::Path;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use sqlx::sqlite::{SqliteConnectOptions, SqliteJournalMode, SqlitePool, SqlitePoolOptions};

use crate::answers::Failure;

/// The same as the Python server's (`db/engine.py`).
const BUSY_TIMEOUT: Duration = Duration::from_secs(5);
/// SQLite answers in well under a millisecond, so a few connections serve many clients.
const CONNECTIONS: u32 = 4;

#[derive(Clone)]
pub struct Database {
    pool: SqlitePool,
    migrated: Arc<AtomicBool>,
}

impl Database {
    /// Nothing is opened yet.
    pub fn new(file: &Path) -> Self {
        let options = SqliteConnectOptions::new()
            .filename(file)
            .create_if_missing(false)
            .journal_mode(SqliteJournalMode::Wal)
            .busy_timeout(BUSY_TIMEOUT)
            .foreign_keys(true);
        Self {
            pool: SqlitePoolOptions::new()
                .max_connections(CONNECTIONS)
                .connect_lazy_with(options),
            migrated: Arc::new(AtomicBool::new(false)),
        }
    }

    /// The Python server is ready, so it has migrated the database.
    pub fn set_migrated(&self) {
        self.migrated.store(true, Ordering::Release);
    }

    /// The connections to run queries on.
    pub fn connections(&self) -> Result<&SqlitePool, Failure> {
        if self.migrated.load(Ordering::Acquire) {
            Ok(&self.pool)
        } else {
            Err(Failure::Starting)
        }
    }

    /// Close every connection. The last one to close, in either process, moves what is in the
    /// `-wal` file into the database and deletes it.
    pub async fn close(&self) {
        self.pool.close().await;
    }
}
