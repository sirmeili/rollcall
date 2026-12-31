//! What sends every email: one at a time, in the background, so that nothing waits for the mail
//! server or fails because of it.
//!
//! One that fails is tried 3 more times over 15 minutes, then dropped. The others don't wait for
//! it. Those still to be sent are only kept in memory, so a restart loses them, and forgets when
//! the last one went well or didn't.

use std::borrow::Cow;
use std::fmt;
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use tokio::sync::Notify;
use tokio::sync::mpsc::{UnboundedReceiver, UnboundedSender, unbounded_channel};
use tokio::task::JoinHandle;
use tokio::time::timeout;

use super::address::Mailbox;
use super::message::Email;
use super::settings::{MailServer, saved_server};
use super::smtp;
use crate::answers::Failure;
use crate::clock::Clock;
use crate::database::Database;
use crate::settings::Settings;
use crate::times::Time;

/// The wait before each further try.
const WAITS: [Duration; 3] = [
    Duration::from_secs(60),
    Duration::from_secs(4 * 60),
    Duration::from_secs(10 * 60),
];
/// How long the program waits for an email that is just being sent when it stops.
const PATIENCE_AT_THE_END: Duration = Duration::from_secs(5);

/// Why an email wasn't sent, as a sentence that anyone may see.
#[derive(Clone, Debug)]
pub struct MailError(Cow<'static, str>);

impl MailError {
    pub(super) fn new(why: impl Into<Cow<'static, str>>) -> Self {
        Self(why.into())
    }
}

impl fmt::Display for MailError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(&self.0)
    }
}

/// When an email last went well, and when one last didn't.
#[derive(Clone, Default)]
pub struct Last {
    pub success: Option<Time>,
    pub failure: Option<(Time, MailError)>,
}

pub struct MailSender {
    database: Database,
    settings: Arc<Settings>,
    clock: Arc<dyn Clock>,
    last: Mutex<Last>,
    list: UnboundedSender<Email>,
    worker: Mutex<Option<JoinHandle<()>>>,
    stopping: Notify,
}

/// An email to send, once it is time.
struct Waiting {
    email: Email,
    failures: usize,
    due: Duration,
}

impl MailSender {
    /// Start sending in the background, until `stop`.
    pub fn start(database: Database, settings: Arc<Settings>, clock: Arc<dyn Clock>) -> Arc<Self> {
        let (list, new) = unbounded_channel();
        let sender = Arc::new(Self {
            database,
            settings,
            clock,
            last: Mutex::default(),
            list,
            worker: Mutex::default(),
            stopping: Notify::new(),
        });
        let worker = tokio::spawn(sender.clone().work(new));
        *sender.worker.lock().unwrap_or_else(PoisonError::into_inner) = Some(worker);
        sender
    }

    /// Send these in the background. If email is off, they are dropped.
    pub fn send_later(&self, emails: impl IntoIterator<Item = Email>) {
        for email in emails {
            // An error means that the program is stopping.
            let _ = self.list.send(email);
        }
    }

    /// Send this once, and wait until it is sent. It is an error if email is off.
    pub async fn send_now(&self, email: &Email) -> Result<(), MailError> {
        match self.server().await? {
            Some(server) => self.deliver(&server, email).await,
            None => Err(MailError::new("Email is off: no SMTP host is set.")),
        }
    }

    pub fn last(&self) -> Last {
        self.last
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
    }

    /// Whether email is set up.
    pub(super) async fn is_on(&self) -> Result<bool, Failure> {
        let server = saved_server(&self.database, &self.settings).await?;
        Ok(server.is_some())
    }

    /// Stop. The emails that wait are lost, but one that is just being sent is finished.
    pub async fn stop(&self) {
        let worker = self
            .worker
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .take();
        self.stopping.notify_one();
        if let Some(mut worker) = worker
            && timeout(PATIENCE_AT_THE_END, &mut worker).await.is_err()
        {
            worker.abort();
        }
    }

    async fn work(self: Arc<Self>, mut new: UnboundedReceiver<Email>) {
        let mut list: Vec<Waiting> = Vec::new();
        loop {
            // Of those due at the same time, the first in the list.
            let next = (0..list.len()).min_by_key(|at| list[*at].due);
            let due = next.map_or(Duration::MAX, |at| list[at].due);
            tokio::select! {
                biased;
                () = self.stopping.notified() => return,
                Some(email) = new.recv() => {
                    let (failures, due) = (0, self.clock.running());
                    list.push(Waiting { email, failures, due });
                }
                () = self.clock.wait_until(due) => {
                    let Some(at) = next else { continue };
                    let email = list.remove(at);
                    list.extend(self.attempt(email).await);
                }
            }
        }
    }

    /// Try to send one. Gives it back if it is to be tried again.
    async fn attempt(&self, mut waiting: Waiting) -> Option<Waiting> {
        let result = match self.server().await {
            Ok(Some(server)) => self.deliver(&server, &waiting.email).await,
            Ok(None) => return None,
            Err(error) => Err(error),
        };
        let error = result.err()?;
        let Some(wait) = WAITS.get(waiting.failures) else {
            let tries = waiting.failures + 1;
            eprintln!("rollcall: an email was dropped after {tries} tries: {error}");
            return None;
        };
        waiting.failures += 1;
        waiting.due = self.clock.running() + *wait;
        Some(waiting)
    }

    /// The saved mail server, which is read again for each email.
    async fn server(&self) -> Result<Option<MailServer>, MailError> {
        let server = saved_server(&self.database, &self.settings).await;
        server.map_err(|failure| {
            // It is about the database or the key file, and never has a setting's value.
            eprintln!("rollcall: could not read the email settings: {failure:?}");
            let error = MailError::new("The email settings couldn't be read.");
            self.failed(&error);
            error
        })
    }

    async fn deliver(&self, server: &MailServer, email: &Email) -> Result<(), MailError> {
        let sent = self.hand_over(server, email).await;
        match &sent {
            Ok(()) => self.change_last(|last, now| last.success = Some(now)),
            Err(error) => self.failed(error),
        }
        sent
    }

    async fn hand_over(&self, server: &MailServer, email: &Email) -> Result<(), MailError> {
        let from = server.from.as_deref();
        let from = from.ok_or(MailError::new("No from address is set."))?;
        let from = Mailbox::read(from);
        let message = from.and_then(|from| {
            let message = email.message(&from, self.clock.now())?;
            Some((from.address, message))
        });
        let (from, message) = message.ok_or(MailError::new("The email couldn't be sent."))?;
        smtp::send(server, &from, &email.to, &message).await
    }

    fn failed(&self, error: &MailError) {
        self.change_last(|last, now| last.failure = Some((now, error.clone())));
    }

    fn change_last(&self, change: impl FnOnce(&mut Last, Time)) {
        let now = Time::of(self.clock.now());
        let mut last = self.last.lock().unwrap_or_else(PoisonError::into_inner);
        change(&mut last, now);
    }
}
