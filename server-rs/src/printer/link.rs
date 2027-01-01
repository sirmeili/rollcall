//! One printer's link: pin its certificate, read its reports, keep its AMS slots, spools and print
//! jobs up to date, and connect again when the connection is lost, waiting longer each time.
//!
//! All it ever sends is `pushall`, when it connects and every 30 minutes, because a P1 printer
//! otherwise reports only what changed. The access code is never logged.

use std::sync::{Arc, Mutex};
use std::time::Duration;

use serde::Serialize;
use serde_json::Value;
use tokio::sync::watch;
use tokio::task::JoinHandle;
use tokio::time::timeout;

use super::ams::ingest;
use super::connection::{Connection, LONGEST_REPORT, PUSHALL, Printer, PrinterError};
use super::decode::decode;
use super::job::{Job, JobView, State};
use super::jobs::track;
use super::report::{AmsView, Slot, Tray};
use crate::answers::Failure;
use crate::app::App;
use crate::print_requests::print_jobs_changed;
use crate::stock::Change;
use crate::times::Time;

const PUSHALL_EVERY: Duration = Duration::from_secs(30 * 60);
/// A printer reports about once a second while it prints. That it was heard is saved at most this
/// often: it is online if it reported in the last 5 minutes.
const SEEN_EVERY: Duration = Duration::from_secs(60);
const FIRST_WAIT: Duration = Duration::from_secs(1);
const LONGEST_WAIT: Duration = Duration::from_secs(60);
/// How long stopping may take.
const STOP: Duration = Duration::from_secs(5);

#[derive(Clone, Copy, Debug, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum LinkState {
    Starting,
    Connected,
    Disconnected,
    /// The printer showed another certificate than the pinned one, so it got no access code.
    PinMismatch,
}

#[derive(Clone, Debug)]
pub struct LinkStatus {
    pub state: LinkState,
    pub since: Time,
    /// On a pin mismatch, the fingerprint of the certificate that the printer showed instead.
    pub presented: Option<String>,
}

/// What the pages read while the link runs.
struct Shared {
    status: Mutex<LinkStatus>,
    job: Mutex<Option<Job>>,
}

/// What the pages read of a link, which they can keep while it starts again.
#[derive(Clone)]
pub struct Seen(Arc<Shared>);

impl Seen {
    pub fn status(&self) -> LinkStatus {
        self.0.status.lock().unwrap().clone()
    }

    /// The printer's job as the link last heard it. None before it heard of one.
    pub fn job(&self) -> Option<Job> {
        self.0.job.lock().unwrap().clone()
    }
}

pub struct Link {
    shared: Arc<Shared>,
    stopping: watch::Sender<bool>,
    task: JoinHandle<()>,
}

impl Link {
    pub fn start(app: &App, id: i64, printer: Printer) -> Self {
        let status = LinkStatus {
            state: LinkState::Starting,
            since: app.now(),
            presented: None,
        };
        let shared = Arc::new(Shared {
            status: Mutex::new(status),
            job: Mutex::default(),
        });
        let (stopping, stop) = watch::channel(false);
        let running = Running {
            app: app.clone(),
            id,
            printer,
            shared: shared.clone(),
            stop,
            ams: AmsView::default(),
            ingested: None,
            jobs: JobView::default(),
            tracked: None,
            seen_at: None,
        };
        Self {
            shared,
            stopping,
            task: tokio::spawn(running.run()),
        }
    }

    pub fn seen(&self) -> Seen {
        Seen(self.shared.clone())
    }

    pub async fn stop(mut self, id: i64) {
        let _ = self.stopping.send(true);
        if timeout(STOP, &mut self.task).await.is_err() {
            eprintln!("rollcall: printer {id}: the old link did not stop in time");
            self.task.abort();
        }
    }
}

/// What print jobs were last brought up to date with: the task, the state and the slot.
type Tracked = (Option<String>, Option<State>, Option<Slot>);

struct Running {
    app: App,
    id: i64,
    printer: Printer,
    shared: Arc<Shared>,
    stop: watch::Receiver<bool>,
    ams: AmsView,
    /// What the slots were last brought up to date with.
    ingested: Option<Vec<(Slot, Tray)>>,
    jobs: JobView,
    tracked: Option<Tracked>,
    /// When it was last saved that the printer was heard, on the clock's `running`.
    seen_at: Option<Duration>,
}

/// Why a connection ended.
enum Ended {
    Printer(PrinterError),
    Database(Failure),
}

impl From<PrinterError> for Ended {
    fn from(error: PrinterError) -> Self {
        Self::Printer(error)
    }
}

impl From<crate::mqtt::MqttError> for Ended {
    fn from(error: crate::mqtt::MqttError) -> Self {
        Self::Printer(error.into())
    }
}

impl From<Failure> for Ended {
    fn from(failure: Failure) -> Self {
        Self::Database(failure)
    }
}

impl Running {
    fn is_stopping(&self) -> bool {
        *self.stop.borrow()
    }

    fn set(&self, state: LinkState, presented: Option<String>) {
        let mut status = self.shared.status.lock().unwrap();
        if status.state != state || status.presented != presented {
            *status = LinkStatus {
                state,
                since: self.app.now(),
                presented,
            };
        }
    }

    /// Stay connected until told to stop.
    async fn run(mut self) {
        let mut wait = FIRST_WAIT;
        let name = self.printer.name.clone();
        while !self.is_stopping() {
            let mut connected = false;
            let ended = self.session(&mut connected).await;
            if self.is_stopping() {
                break;
            }
            match ended {
                Ok(()) => self.set(LinkState::Disconnected, None),
                Err(Ended::Printer(PrinterError::OtherCertificate(presented))) => {
                    self.set(LinkState::PinMismatch, Some(presented));
                    eprintln!(
                        "rollcall: {name}: certificate does not match the pin; not connecting"
                    );
                }
                Err(Ended::Printer(error)) => {
                    self.set(LinkState::Disconnected, None);
                    eprintln!("rollcall: {name}: connection failed: {error}");
                }
                Err(Ended::Database(failure)) => {
                    self.set(LinkState::Disconnected, None);
                    eprintln!("rollcall: {name}: connection failed: {failure:?}");
                }
            }
            if connected {
                // A session ends with an error when the connection drops: start again soon.
                wait = FIRST_WAIT;
            }
            let clock = self.app.clock();
            let mut stop = self.stop.clone();
            tokio::select! {
                () = clock.wait_until(clock.running() + wait) => {}
                _ = stop.wait_for(|stopping| *stopping) => {}
            }
            wait = (wait * 2).min(LONGEST_WAIT);
        }
    }

    /// One connection, until it is lost or the link stops.
    async fn session(&mut self, connected: &mut bool) -> Result<(), Ended> {
        let pin = self.pin().await?;
        let mut connection = self.printer.connect("rollcall", &pin).await?;
        *connected = true;
        self.set(LinkState::Connected, None);
        eprintln!("rollcall: {}: connected", self.printer.name);
        let ended = self.listen(&mut connection).await;
        if self.is_stopping() {
            connection.disconnect().await;
        }
        ended
    }

    async fn listen(&mut self, connection: &mut Connection) -> Result<(), Ended> {
        connection
            .subscribe_and_wait(&self.printer.report_topic())
            .await?;
        let clock = self.app.clock();
        let request_topic = self.printer.request_topic();
        let mut next_pushall = clock.running();
        let mut stop = self.stop.clone();
        loop {
            if clock.running() >= next_pushall {
                connection.publish(&request_topic, PUSHALL).await?;
                next_pushall = clock.running() + PUSHALL_EVERY;
            }
            let message = tokio::select! {
                _ = stop.wait_for(|stopping| *stopping) => return Ok(()),
                () = clock.wait_until(next_pushall) => continue,
                message = connection.next() => message?,
            };
            self.handle(&message.payload).await;
        }
    }

    /// The pinned certificate's fingerprint. The first time, the one the printer shows is pinned.
    async fn pin(&self) -> Result<String, Ended> {
        let pinned = sqlx::query_scalar!("SELECT cert_sha256 FROM printer WHERE id = ?", self.id)
            .fetch_one(self.app.database.connections())
            .await
            .map_err(Failure::from)?;
        if let Some(pinned) = pinned.filter(|pinned| !pinned.is_empty()) {
            return Ok(pinned);
        }
        let found = self.printer.fingerprint().await?;
        sqlx::query!(
            "UPDATE printer SET cert_sha256 = ? WHERE id = ?",
            found,
            self.id
        )
        .execute(self.app.database.connections())
        .await
        .map_err(Failure::from)?;
        eprintln!(
            "rollcall: {}: pinned certificate {found}",
            self.printer.name
        );
        Ok(found)
    }

    /// Add a report to what is known, and save what changed. One that can't be saved is logged,
    /// and doesn't end the connection: the next report that changes the slots or the job saves
    /// them whole.
    async fn handle(&mut self, payload: &[u8]) {
        let text = String::from_utf8_lossy(&payload[..payload.len().min(LONGEST_REPORT + 1)]);
        if text.chars().count() > LONGEST_REPORT {
            return;
        }
        let Some(report) = decode(&text) else {
            return;
        };
        if let Err(failure) = self.apply(&report).await {
            eprintln!(
                "rollcall: {}: could not apply a report: {failure:?}",
                self.printer.name
            );
            self.ingested = None;
            self.tracked = None;
        }
    }

    async fn apply(&mut self, report: &Value) -> Result<(), Failure> {
        let ams_changed = self.ams.apply(report);
        let job_changed = self.jobs.apply(report);
        let job = self.jobs.job();
        self.shared.job.lock().unwrap().clone_from(&job);
        // Progress alone is only what the printer does now: the task, state or slot changes the
        // print jobs.
        let job = job.filter(|_| job_changed);
        let tracked = job
            .as_ref()
            .map(|job| (job.task_id.clone(), job.state, job.slot));
        let new_job = tracked.is_some() && tracked != self.tracked;
        let trays = ams_changed.then(|| self.ams.trays());
        let new_trays = trays.is_some() && trays != self.ingested;
        let running = self.app.clock().running();
        let seen_due = self
            .seen_at
            .is_none_or(|seen_at| running.saturating_sub(seen_at) >= SEEN_EVERY);
        if !(new_trays || new_job || seen_due) {
            return Ok(());
        }
        let mut change = Change::start_at(&self.app.database, self.app.now()).await?;
        if seen_due {
            let now = change.now.stored();
            sqlx::query!(
                "UPDATE printer SET last_report_at = ? WHERE id = ?",
                now,
                self.id
            )
            .execute(&mut *change)
            .await?;
            self.seen_at = Some(running);
        }
        let name = &self.printer.name;
        if new_trays && let Some(trays) = &trays {
            ingest(&mut change, self.id, name, trays).await?;
        }
        let mut changed = Vec::new();
        if new_job && let Some(job) = &job {
            // After the AMS, so that a slot is of the spool in it now.
            changed = track(&mut change, self.id, name, job).await?;
        }
        let moves = print_jobs_changed(&mut change, &changed).await?;
        change.commit().await?;
        if new_trays {
            self.ingested = trays;
        }
        if new_job {
            self.tracked = tracked;
        }
        moves.tell(&self.app).await;
        Ok(())
    }
}
