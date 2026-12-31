//! What sends every email: one at a time, in the background, so that nothing waits for the mail
//! server or fails because of it.
//!
//! The list of those to send is in queue.rs. A restart loses it, and forgets when the last one
//! went well or didn't.

use std::borrow::Cow;
use std::fmt;
use std::sync::{Arc, Mutex, PoisonError};

use super::address::Mailbox;
use super::message::Email;
use super::settings::{MailServer, saved_server};
use super::smtp;
use crate::answers::Failure;
use crate::clock::Clock;
use crate::database::Database;
use crate::queue::{Queue, Work};
use crate::settings::Settings;
use crate::times::Time;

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
    queue: Queue<Email>,
}

impl MailSender {
    /// Start sending in the background, until `stop`.
    pub fn start(database: Database, settings: Arc<Settings>, clock: Arc<dyn Clock>) -> Arc<Self> {
        let (queue, work) = Queue::new(clock.clone());
        let sender = Arc::new(Self {
            database,
            settings,
            clock,
            last: Mutex::default(),
            queue,
        });
        sender.queue.run_by(tokio::spawn(sender.clone().work(work)));
        sender
    }

    /// Send these in the background. If email is off, they are dropped.
    pub fn send_later(&self, emails: impl IntoIterator<Item = Email>) {
        self.queue.add(emails);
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
        self.queue.stop().await;
    }

    async fn work(self: Arc<Self>, mut work: Work<Email>) {
        while let Some(waiting) = work.next().await {
            let sent = match self.server().await {
                Ok(Some(server)) => self.deliver(&server, &waiting.item).await,
                Ok(None) => continue,
                Err(error) => Err(error),
            };
            if let Err(error) = sent
                && let Err(tries) = work.again(waiting)
            {
                eprintln!("rollcall: an email was dropped after {tries} tries: {error}");
            }
        }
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
