//! The database poll (ADR-0009): every 5 seconds, read what stock looks like, and tell whoever acts
//! on what changed since the last poll: people (`notifications/stock.rs`), and Home Assistant.
//!
//! It always runs, whether or not Home Assistant is set up, and in this process only. The first
//! poll after the start only learns where things stand, so a restart tells nobody about what was
//! already so.
//!
//! ```ignore
//! let poll = DatabasePoll::new(&app).start();
//! poll.stop().await;
//! ```

use std::collections::HashSet;
use std::sync::Arc;
use std::time::Duration;

use sqlx::SqliteConnection;
use tokio::sync::{Mutex, watch};
use tokio::task::JoinHandle;

use crate::answers::Failure;
use crate::app::App;
use crate::inventory::{self, Summary};
use crate::notifications;
use crate::printer::report::Slot;
use crate::times::Time;

const POLL: Duration = Duration::from_secs(5);
/// After Nearly out or Almost gone tells of a spool, how long that level stays quiet about it,
/// however its reading moves.
const QUIET_FOR: time::Duration = time::Duration::hours(24);

/// A spool in an AMS that became nearly out or almost gone.
pub struct AmsSpool {
    pub id: i64,
    pub product: String,
    /// Where it is loaded: "AMS 1, slot 2 on P1S".
    pub slot: String,
    pub remaining_pct: i64,
}

/// What changed since the last poll.
#[derive(Default)]
pub struct Changes {
    /// Products that went from not low to low on stock.
    pub became_low: Vec<Summary>,
    /// Spools in an AMS that went from not nearly out to nearly out.
    pub became_nearly_out: Vec<AmsSpool>,
    /// Spools in an AMS that went from not almost gone to almost gone. None of them is also in
    /// `became_nearly_out`: the deeper level wins.
    pub became_almost_gone: Vec<AmsSpool>,
}

impl Changes {
    fn is_empty(&self) -> bool {
        self.became_low.is_empty()
            && self.became_nearly_out.is_empty()
            && self.became_almost_gone.is_empty()
    }
}

/// An open spool in an AMS, at or below its product's nearly-out %.
struct NearlyOut {
    id: i64,
    product: String,
    almost_gone_pct: i64,
    remaining_pct: i64,
    nearly_out_notified_at: Option<Time>,
    almost_gone_notified_at: Option<Time>,
    printer: String,
    ams_index: i64,
    tray_index: i64,
}

impl NearlyOut {
    /// The almost-gone % is lower than the nearly-out %, so it is nearly out too. 0 is off.
    fn is_almost_gone(&self) -> bool {
        self.almost_gone_pct > 0 && self.remaining_pct <= self.almost_gone_pct
    }

    fn told(&self) -> AmsSpool {
        let slot = Slot {
            unit: self.ams_index,
            tray: self.tray_index,
        };
        AmsSpool {
            id: self.id,
            product: self.product.clone(),
            slot: format!("{slot} on {}", self.printer),
            remaining_pct: self.remaining_pct,
        }
    }
}

/// The spools loaded in an AMS that are nearly out. If a stale slot lingers, the one reported
/// last counts.
async fn nearly_out_in_ams(database: &mut SqliteConnection) -> Result<Vec<NearlyOut>, Failure> {
    let rows = sqlx::query_as!(
        NearlyOut,
        r#"SELECT spool.id AS "id!", product.display_name AS product, almost_gone_pct,
                  spool.remaining_pct AS "remaining_pct!",
                  nearly_out_notified_at AS "nearly_out_notified_at: Time",
                  almost_gone_notified_at AS "almost_gone_notified_at: Time",
                  printer.name AS printer, slot.ams_index, slot.tray_index
           FROM spool
           JOIN product ON product.id = spool.product_id
           JOIN printer_slot AS slot ON slot.id = (
               SELECT id FROM printer_slot WHERE spool_id = spool.id
               ORDER BY updated_at DESC, id LIMIT 1)
           JOIN printer ON printer.id = slot.printer_id
           WHERE spool.state = 'open' AND spool.remaining_pct IS NOT NULL
             AND spool.remaining_pct <= product.nearly_out_pct
           ORDER BY spool.id"#
    )
    .fetch_all(database)
    .await?;
    Ok(rows)
}

/// Whether a level that last told at `told_at` may tell again.
fn may_tell(told_at: Option<Time>, now: Time) -> bool {
    told_at.is_none_or(|told_at| now.since(told_at) > QUIET_FOR)
}

/// Where things stood at the last poll, to tell what changed.
#[derive(Default)]
struct StockWatch {
    /// The products low at the last poll. None before the first, which only records them.
    low: Option<HashSet<i64>>,
    nearly_out: HashSet<i64>,
    almost_gone: HashSet<i64>,
}

impl StockWatch {
    /// What changed since the last poll. A spool that crossed a level is told of only if that
    /// level hasn't told of it in the last 24 hours. When it is, `now` is saved on the spool as
    /// when that level last did (for Almost gone, as when Nearly out did too), before it is told.
    async fn changes(&mut self, app: &App, now: Time) -> Result<Changes, Failure> {
        let mut database = app.database.connections().begin().await?;
        let low_now: Vec<Summary> = inventory::stock(&mut database).await?;
        let low_now: Vec<Summary> = low_now.into_iter().filter(|item| item.low_stock).collect();
        let nearly_out_now = nearly_out_in_ams(&mut database).await?;
        database.commit().await?;
        let almost_gone_now: HashSet<i64> = nearly_out_now
            .iter()
            .filter(|spool| spool.is_almost_gone())
            .map(|spool| spool.id)
            .collect();

        let mut changes = Changes::default();
        let low_now_ids: HashSet<i64> = low_now.iter().map(|item| item.product.id).collect();
        if let Some(low_before) = &self.low {
            let crossed_almost_gone = |spool: &&NearlyOut| {
                almost_gone_now.contains(&spool.id) && !self.almost_gone.contains(&spool.id)
            };
            let to_tell_almost_gone: Vec<&NearlyOut> = nearly_out_now
                .iter()
                .filter(crossed_almost_gone)
                .filter(|spool| may_tell(spool.almost_gone_notified_at, now))
                .collect();
            let to_tell_nearly_out: Vec<&NearlyOut> = nearly_out_now
                .iter()
                .filter(|spool| !self.nearly_out.contains(&spool.id))
                .filter(|spool| !crossed_almost_gone(spool))
                .filter(|spool| may_tell(spool.nearly_out_notified_at, now))
                .collect();
            if !to_tell_almost_gone.is_empty() || !to_tell_nearly_out.is_empty() {
                let mut database = app.database.write().await?;
                let now = now.stored();
                for spool in &to_tell_almost_gone {
                    sqlx::query!(
                        "UPDATE spool SET almost_gone_notified_at = ?, nearly_out_notified_at = ?
                         WHERE id = ?",
                        now,
                        now,
                        spool.id
                    )
                    .execute(&mut *database)
                    .await?;
                }
                for spool in &to_tell_nearly_out {
                    sqlx::query!(
                        "UPDATE spool SET nearly_out_notified_at = ? WHERE id = ?",
                        now,
                        spool.id
                    )
                    .execute(&mut *database)
                    .await?;
                }
                database.commit().await?;
            }
            changes.became_nearly_out = to_tell_nearly_out
                .iter()
                .map(|spool| spool.told())
                .collect();
            changes.became_almost_gone = to_tell_almost_gone
                .iter()
                .map(|spool| spool.told())
                .collect();
            changes.became_low = low_now
                .into_iter()
                .filter(|item| !low_before.contains(&item.product.id))
                .collect();
        }
        self.low = Some(low_now_ids);
        self.nearly_out = nearly_out_now.iter().map(|spool| spool.id).collect();
        self.almost_gone = almost_gone_now;
        Ok(changes)
    }
}

pub struct DatabasePoll {
    app: App,
    watch: Mutex<StockWatch>,
}

impl DatabasePoll {
    pub fn new(app: &App) -> Arc<Self> {
        Arc::new(Self {
            app: app.clone(),
            watch: Mutex::default(),
        })
    }

    /// Poll now, and then every 5 seconds.
    pub fn start(self: Arc<Self>) -> Polling {
        let (stopping, mut stop) = watch::channel(false);
        let task = tokio::spawn(async move {
            let clock = self.app.clock();
            loop {
                self.step().await;
                tokio::select! {
                    () = clock.wait_until(clock.running() + POLL) => {}
                    _ = stop.wait_for(|stopping| *stopping) => return,
                }
            }
        });
        Polling { stopping, task }
    }

    /// One poll: see what changed, and tell of it. One at a time.
    pub async fn step(&self) {
        let mut watch = self.watch.lock().await;
        let changes = match watch.changes(&self.app, self.app.now()).await {
            Ok(changes) => changes,
            Err(failure) => {
                eprintln!("rollcall: database poll: could not read the database: {failure:?}");
                return;
            }
        };
        if changes.is_empty() {
            return;
        }
        let app = &self.app;
        for product in &changes.became_low {
            notifications::send(app, &notifications::low_stock(product)).await;
        }
        for spool in &changes.became_nearly_out {
            notifications::send(app, &notifications::nearly_out(spool)).await;
        }
        for spool in &changes.became_almost_gone {
            notifications::send(app, &notifications::almost_gone(spool)).await;
        }
        app.home_assistant.became_low(&changes.became_low).await;
    }
}

/// The poll, running.
pub struct Polling {
    stopping: watch::Sender<bool>,
    task: JoinHandle<()>,
}

impl Polling {
    /// After the poll that is under way, if one is.
    pub async fn stop(self) {
        let _ = self.stopping.send(true);
        let _ = self.task.await;
    }
}
