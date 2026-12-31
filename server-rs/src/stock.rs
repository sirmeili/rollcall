//! Changes to the stock, and what reacts to them (ADR-0020).
//!
//! When grams may have come or gone, a print request that waits for filament may get some at
//! once. It does so in the transaction of the change itself, just before it is committed: both
//! are saved, or neither is. The stock doesn't know what reacts: it only says that it changed.
//!
//! The Python server has the same in `services/stock_changes.py`, for the changes that its routes
//! and the printers make. A change to one is made in both.

use std::ops::{Deref, DerefMut};

use sqlx::{Sqlite, SqliteConnection, Transaction};

use crate::answers::Failure;
use crate::app::App;
use crate::database::Database;
use crate::print_requests;
use crate::times::Time;

/// A transaction that may change the stock. Run the queries on it as on a connection.
pub struct Change {
    database: Transaction<'static, Sqlite>,
    /// When it is made: the time to store.
    pub now: Time,
    stock_changed: bool,
}

impl Change {
    /// Waits for its turn to write (`Database::write`).
    pub async fn start(app: &App) -> Result<Self, Failure> {
        Self::start_at(&app.database, app.now()).await
    }

    /// The same, for what the server does by itself.
    pub async fn start_at(database: &Database, now: Time) -> Result<Self, Failure> {
        Ok(Self {
            database: database.write().await?,
            now,
            stock_changed: false,
        })
    }

    /// Say that grams may have come or gone: an event or its undoing, grams set, a link to a
    /// catalog color changed, or a hold released.
    pub fn stock_changed(&mut self) {
        self.stock_changed = true;
    }

    /// Let the print requests react. What this returns is still to be committed: read the answer
    /// from it first, so it shows what the reaction did.
    pub async fn finish(mut self) -> Result<Transaction<'static, Sqlite>, Failure> {
        if self.stock_changed {
            print_requests::stock_changed(&mut self.database, self.now).await?;
        }
        Ok(self.database)
    }

    /// The same, for when the answer needs nothing from the database.
    pub async fn commit(self) -> Result<(), Failure> {
        self.finish().await?.commit().await?;
        Ok(())
    }
}

impl Deref for Change {
    type Target = SqliteConnection;

    fn deref(&self) -> &SqliteConnection {
        &self.database
    }
}

impl DerefMut for Change {
    fn deref_mut(&mut self) -> &mut SqliteConnection {
        &mut self.database
    }
}
