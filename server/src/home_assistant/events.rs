//! Fire Home Assistant events for automations (ADR-0009):
//!
//! - `rollcall_spool_received`, `_spool_opened` and `_spool_emptied`, for each such event recorded
//!   while the server runs, from any source (scanner, phone, web app, printer);
//! - `rollcall_low_stock`, when a product goes from not low to low.
//!
//! Every 5 seconds the sender reads what is new and fires it through Home Assistant's REST API. Low
//! stock comes from the database poll (`poll.rs`), which tells the sender what it saw. Only events
//! recorded after the sender started are fired, so a restart never replays history into
//! automations. An event undone before it is fired is skipped; one undone later stays fired. A
//! failed request is tried again a few times, and then dropped with a warning.

use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use serde::Serialize;
use serde_json::{Value, json};
use sqlx::SqliteConnection;
use time::Duration as Span;
use tokio::sync::watch;
use tokio::task::JoinHandle;
use tokio::time::timeout;
use uuid::Uuid;

use super::entities::color;
use super::rest::{Problem, Rest};
use crate::answers::Failure;
use crate::app::App;
use crate::inventory::Summary;
use crate::times::Time;

const POLL: Duration = Duration::from_secs(5);
/// How far back each poll looks, so an event committed a little after it was stamped is still
/// seen. Events already fired are remembered for this long.
const LOOK_BACK: Span = Span::minutes(2);
const TRIES_AGAIN_AFTER: [Duration; 3] = [
    Duration::from_secs(1),
    Duration::from_secs(4),
    Duration::from_secs(15),
];
const STOP: Duration = Duration::from_secs(5);

#[derive(Clone, Copy, Debug, PartialEq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum EventsStatus {
    Off,
    /// The last request worked, or nothing has been sent yet.
    Ready,
    /// The last request failed after its tries.
    Failing,
}

struct Event {
    event_type: &'static str,
    data: Value,
}

/// A product that went low on stock.
fn low_stock(product: &Summary) -> Event {
    let data = json!({
        "product_id": product.product.id,
        "product": product.product.display_name,
        "filament_type": product.product.filament_type,
        "color": color(&product.product.color_rgba),
        "sealed": product.counts.sealed,
        "threshold": product.product.low_stock_threshold,
        "on_order": product.on_order,
    });
    Event {
        event_type: "rollcall_low_stock",
        data,
    }
}

/// What is new since the last poll.
struct Feed {
    started_at: Time,
    /// When each event already fired was recorded.
    fired: HashMap<String, Time>,
}

impl Feed {
    async fn poll(
        &mut self,
        database: &mut SqliteConnection,
        now: Time,
    ) -> Result<Vec<Event>, Failure> {
        let long_ago = now.plus(-LOOK_BACK);
        let since = if self.started_at > long_ago {
            self.started_at
        } else {
            long_ago
        };
        self.fired.retain(|_, recorded_at| *recorded_at >= long_ago);
        let since = since.stored();
        let rows = sqlx::query!(
            r#"SELECT event.id AS "id!", type AS "kind!", recorded_at AS "recorded_at: Time",
                      spool.id AS "spool_id!", spool.state AS "state?", source, flagged,
                      occurred_at AS "occurred_at: Time", product.id AS "product_id!",
                      display_name, filament_type, color_rgba
               FROM event
               JOIN spool ON spool.id = event.spool_id
               JOIN product ON product.id = spool.product_id
               WHERE recorded_at >= ? AND type IN ('received', 'opened', 'empty')
                 AND reverted_by IS NULL
               ORDER BY recorded_at, event.id"#,
            since
        )
        .fetch_all(database)
        .await?;
        let mut found = Vec::new();
        for row in rows {
            if self.fired.contains_key(&row.id) {
                continue;
            }
            self.fired.insert(row.id.clone(), row.recorded_at);
            let event_type = match row.kind.as_str() {
                "received" => "rollcall_spool_received",
                "opened" => "rollcall_spool_opened",
                _ => "rollcall_spool_emptied",
            };
            let id =
                Uuid::try_parse(&row.id).map_err(|error| Failure::broken("an event", error))?;
            let data = json!({
                "event_id": id.hyphenated().to_string(),
                "spool_id": row.spool_id,
                "product_id": row.product_id,
                "product": row.display_name,
                "filament_type": row.filament_type,
                "color": color(&row.color_rgba),
                "state": row.state,
                "source": row.source,
                "flagged": row.flagged,
                "occurred_at": row.occurred_at.isoformat(),
            });
            found.push(Event { event_type, data });
        }
        Ok(found)
    }
}

pub struct Sender {
    status: Arc<Mutex<EventsStatus>>,
    /// Low stock events from the database poll, waiting to be fired. None while it is off.
    low_stock: Option<Arc<Mutex<Vec<Event>>>>,
    stopping: watch::Sender<bool>,
    task: Option<JoinHandle<()>>,
}

impl Sender {
    /// Without Home Assistant's address and token, it is off.
    pub fn start(rest: Option<Rest>, app: &App) -> Self {
        let (stopping, stop) = watch::channel(false);
        let Some(rest) = rest else {
            return Self {
                status: Arc::new(Mutex::new(EventsStatus::Off)),
                low_stock: None,
                stopping,
                task: None,
            };
        };
        eprintln!("rollcall: firing Home Assistant events at {}", rest.url);
        let status = Arc::new(Mutex::new(EventsStatus::Ready));
        let low_stock = Arc::<Mutex<Vec<Event>>>::default();
        let firing = Firing {
            rest,
            app: app.clone(),
            feed: Feed {
                started_at: app.now(),
                fired: HashMap::new(),
            },
            status: status.clone(),
            low_stock: low_stock.clone(),
            stop,
        };
        Self {
            status,
            low_stock: Some(low_stock),
            stopping,
            task: Some(tokio::spawn(firing.run())),
        }
    }

    pub fn status(&self) -> EventsStatus {
        *self.status.lock().unwrap()
    }

    /// Products that became low, to fire on the next poll, while Home Assistant is set up.
    pub fn became_low(&self, products: &[Summary]) {
        if let Some(waiting) = &self.low_stock {
            waiting
                .lock()
                .unwrap()
                .extend(products.iter().map(low_stock));
        }
    }

    pub async fn stop(mut self) {
        let _ = self.stopping.send(true);
        if let Some(task) = self.task.take() {
            let _ = timeout(STOP, task).await;
        }
    }
}

struct Firing {
    rest: Rest,
    app: App,
    feed: Feed,
    status: Arc<Mutex<EventsStatus>>,
    low_stock: Arc<Mutex<Vec<Event>>>,
    stop: watch::Receiver<bool>,
}

impl Firing {
    fn is_stopping(&self) -> bool {
        *self.stop.borrow()
    }

    async fn run(mut self) {
        while !self.is_stopping() {
            self.step().await;
            if !self.pause(POLL).await {
                break;
            }
        }
    }

    /// Wait, unless told to stop: then false.
    async fn pause(&self, length: Duration) -> bool {
        let clock = self.app.clock();
        let mut stop = self.stop.clone();
        tokio::select! {
            () = clock.wait_until(clock.running() + length) => !self.is_stopping(),
            _ = stop.wait_for(|stopping| *stopping) => false,
        }
    }

    /// Read what is new and fire it, then the low stock events waiting.
    async fn step(&mut self) {
        let now = self.app.now();
        let read = async {
            let mut database = self.app.database.connections().acquire().await?;
            self.feed.poll(&mut database, now).await
        };
        let mut events = match read.await {
            Ok(events) => events,
            Err(failure) => {
                eprintln!(
                    "rollcall: Home Assistant events: could not read the database: {failure:?}"
                );
                return;
            }
        };
        events.append(&mut self.low_stock.lock().unwrap());
        for event in events {
            if self.is_stopping() {
                return;
            }
            self.send(&event).await;
        }
    }

    async fn send(&self, event: &Event) {
        let mut tries = TRIES_AGAIN_AFTER.iter();
        loop {
            let Err(error) = self.rest.fire(event.event_type, &event.data).await else {
                *self.status.lock().unwrap() = EventsStatus::Ready;
                return;
            };
            let next = tries.next().filter(|_| error.problem != Problem::Refused);
            let Some(pause) = next else {
                *self.status.lock().unwrap() = EventsStatus::Failing;
                let name = event.event_type;
                eprintln!("rollcall: Home Assistant events: {name} not sent: {error}");
                return;
            };
            if !self.pause(*pause).await {
                return;
            }
        }
    }
}
