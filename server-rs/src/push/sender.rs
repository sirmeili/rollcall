//! What sends phone notifications: in the background, so that nothing waits for a push service
//! or fails because of it, or at once for the test notification.
//!
//! A phone's registration is read when its message is sent, so a phone that was removed or
//! revoked meanwhile gets nothing. A log names the phone only, never where it is reached or what
//! it was sent.

use std::sync::Arc;

use reqwest::StatusCode;
use sqlx::query::Query;
use sqlx::sqlite::{Sqlite, SqliteArguments};
use tokio::task::JoinHandle;

use super::fcm::{AccessTokens, fcm_message};
use super::firebase::saved_firebase;
use super::keys::VapidKeys;
use super::stale::keep_dropping_stale;
use super::transport::{Message, NOT_SENT, Sentence, Transport};
use super::web_push::{Subscription, web_push};
use crate::answers::Failure;
use crate::clock::Clock;
use crate::database::Database;
use crate::queue::{Queue, Work};
use crate::settings::Settings;
use crate::times::Time;

/// A phone notification for one phone.
pub struct Push {
    /// The phone's device ID.
    pub phone: String,
    /// What it says (payload.rs).
    pub payload: String,
}

/// What became of one. The texts may be shown to anyone.
pub enum Outcome {
    Sent,
    /// The phone isn't registered, or may not get phone notifications.
    NotRegistered,
    /// It is registered for FCM, and Firebase is off.
    NoFirebase,
    /// The push service doesn't know the phone any more, so its registration was dropped.
    Gone,
    /// Trying again later may help.
    Failed(String),
    /// Trying again won't help.
    Refused(String),
}

impl From<Sentence> for Outcome {
    fn from(why: Sentence) -> Self {
        Self::Failed(why.to_owned())
    }
}

pub struct PushSender {
    pub keys: VapidKeys,
    database: Database,
    settings: Arc<Settings>,
    clock: Arc<dyn Clock>,
    transport: Transport,
    access_tokens: AccessTokens,
    queue: Queue<Push>,
    sweep: JoinHandle<()>,
}

/// Which way a phone gets its messages.
#[derive(Clone, Copy, PartialEq)]
enum Route {
    WebPush,
    Fcm,
}

impl PushSender {
    /// Start sending in the background, until `stop`. Also starts dropping the registrations
    /// that stopped working (stale.rs).
    pub fn start(
        keys: VapidKeys,
        database: Database,
        settings: Arc<Settings>,
        clock: Arc<dyn Clock>,
    ) -> Result<Arc<Self>, String> {
        let (queue, work) = Queue::new(clock.clone());
        let sweep = keep_dropping_stale(database.clone(), clock.clone());
        let sender = Arc::new(Self {
            keys,
            transport: Transport::new()?,
            access_tokens: AccessTokens::new(settings.oauth_url.clone()),
            queue,
            sweep: tokio::spawn(sweep),
            database,
            settings,
            clock,
        });
        sender.queue.run_by(tokio::spawn(sender.clone().work(work)));
        Ok(sender)
    }

    /// Send these in the background.
    pub fn send_later(&self, pushes: impl IntoIterator<Item = Push>) {
        self.queue.add(pushes);
    }

    /// Send this once, and wait until it is sent. If that fails, it isn't counted: nobody misses
    /// anything.
    pub async fn send_now(&self, push: &Push) -> Outcome {
        match self.send(push).await {
            Ok(outcome) => outcome,
            Err(why) => {
                eprintln!("rollcall: a phone notification couldn't be sent: {why:?}");
                NOT_SENT.into()
            }
        }
    }

    /// Stop. Those that wait are lost, but one that is just being sent is finished.
    pub async fn stop(&self) {
        self.sweep.abort();
        self.queue.stop().await;
    }

    async fn work(self: Arc<Self>, mut work: Work<Push>) {
        while let Some(waiting) = work.next().await {
            let phone = waiting.item.phone.clone();
            let (why, tries) = match self.send_now(&waiting.item).await {
                Outcome::Failed(why) => match work.again(waiting) {
                    Ok(()) => continue,
                    Err(tries) => (why, tries),
                },
                Outcome::Refused(why) => (why, waiting.tries()),
                _ => continue,
            };
            eprintln!(
                "rollcall: a phone notification to phone {phone} was given up after {tries} \
                 tries: {why}"
            );
            self.count_failure(&phone).await;
        }
    }

    async fn send(&self, push: &Push) -> Result<Outcome, Failure> {
        let (route, message) = match self.message(push).await? {
            Ok(message) => message,
            Err(outcome) => return Ok(outcome),
        };
        let status = match self.transport.post(message).await {
            Ok(status) => status,
            Err(why) => return Ok(why.into()),
        };
        if status.is_success() {
            self.save_success(&push.phone).await;
            return Ok(Outcome::Sent);
        }
        if [StatusCode::NOT_FOUND, StatusCode::GONE].contains(&status) {
            self.drop_registration(&push.phone).await;
            return Ok(Outcome::Gone);
        }
        if route == Route::Fcm && status == StatusCode::UNAUTHORIZED {
            self.access_tokens.forget().await;
            let why = "Firebase refused the access token; a new one is asked for.";
            return Ok(why.into());
        }
        let why = format!("The push service answered {}.", status.as_u16());
        let may_help = status.is_server_error() || status == StatusCode::TOO_MANY_REQUESTS;
        Ok(if may_help {
            Outcome::Failed(why)
        } else {
            Outcome::Refused(why)
        })
    }

    /// The message to send, by the phone's own route, or why there is none.
    async fn message(&self, push: &Push) -> Result<Result<(Route, Message), Outcome>, Failure> {
        // Only a user's phone gets them, while it isn't revoked nor the user disabled.
        let found = sqlx::query!(
            r#"SELECT route, endpoint, p256dh, auth
               FROM push_endpoint
               JOIN device ON device.id = push_endpoint.device_id
               JOIN user ON user.id = device.user_id
               WHERE device_id = ? AND revoked_at IS NULL AND disabled_at IS NULL"#,
            push.phone
        )
        .fetch_optional(self.database.connections())
        .await?;
        let Some(found) = found else {
            return Ok(Err(Outcome::NotRegistered));
        };
        if found.route == "web_push" {
            let to = Subscription {
                endpoint: found.endpoint,
                public_key: found.p256dh.unwrap_or_default(),
                auth: found.auth.unwrap_or_default(),
            };
            let message = web_push(to, &push.payload, &self.keys, self.clock.now());
            let message = message.ok_or(broken("it can't be encrypted with the phone's keys"))?;
            return Ok(Ok((Route::WebPush, message)));
        }
        let Some(firebase) = saved_firebase(&self.database, &self.settings).await? else {
            return Ok(Err(Outcome::NoFirebase));
        };
        let account = &firebase.account;
        let now = self.clock.now();
        let token = self.access_tokens.get(account, &self.transport, now).await;
        let token = match token {
            Ok(token) => token,
            Err(why) => return Ok(Err(why.into())),
        };
        let project = &firebase.client.project_id;
        let url = &self.settings.fcm_url;
        let message = fcm_message(url, project, &found.endpoint, &push.payload, &token);
        let message = message.ok_or(broken("its payload isn't JSON"))?;
        Ok(Ok((Route::Fcm, message)))
    }

    // --- What is saved about a registration ----------------------------------------------------
    //
    // The Python server saves the same while it still sends too. Each is one statement, so
    // neither can write between the other's reading and writing.

    async fn save_success(&self, phone: &str) {
        let now = self.now();
        let update = sqlx::query!(
            "UPDATE push_endpoint SET last_success_at = ?, failures = 0, failing_since = NULL
             WHERE device_id = ?",
            now,
            phone
        );
        self.save(phone, update).await;
    }

    async fn count_failure(&self, phone: &str) {
        let now = self.now();
        let update = sqlx::query!(
            "UPDATE push_endpoint
             SET failures = failures + 1, failing_since = coalesce(failing_since, ?)
             WHERE device_id = ?",
            now,
            phone
        );
        self.save(phone, update).await;
    }

    async fn drop_registration(&self, phone: &str) {
        let delete = sqlx::query!("DELETE FROM push_endpoint WHERE device_id = ?", phone);
        self.save(phone, delete).await;
    }

    /// A mistake here is only logged. The message was sent or not, whatever is saved about it,
    /// and must not be sent again because of this.
    async fn save(&self, phone: &str, change: Query<'_, Sqlite, SqliteArguments>) {
        let saved = change.execute(self.database.connections()).await;
        if let Err(error) = saved {
            eprintln!("rollcall: could not save how phone {phone} is doing: {error}");
        }
    }

    fn now(&self) -> String {
        Time::of(self.clock.now()).stored()
    }
}

fn broken(why: &'static str) -> Failure {
    Failure::broken("a message", why)
}
