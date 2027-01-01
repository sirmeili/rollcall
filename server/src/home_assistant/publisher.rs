//! Keep Home Assistant's entities in step with the database, over MQTT.
//!
//! Every 5 seconds the publisher reads a snapshot and publishes only what changed, so every way
//! stock changes (scanners, the phone, the web app, the printer) reaches Home Assistant without
//! hooking each one. It connects again, waiting longer each time, when the broker goes away.
//!
//! The broker is told to publish "offline" if the connection drops (the MQTT will), and the
//! publisher sends "offline" itself when it stops, so the entities show as unavailable while the
//! server is down. When Home Assistant restarts, everything is published again.

use std::collections::BTreeSet;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use serde::Serialize;
use tokio::sync::watch;
use tokio::task::JoinHandle;
use tokio::time::timeout;

use super::broker::{self, Session};
use super::config::Broker;
use super::entities::{
    self, AVAILABILITY_TOPIC, Messages, OFFLINE, ONLINE, birth_topic, is_owned, owned_topics,
};
use super::snapshot;
use crate::answers::Failure;
use crate::app::App;
use crate::app_settings::{EMAIL, read_group};
use crate::mqtt::MqttError;

const POLL: Duration = Duration::from_secs(5);
const FIRST_WAIT: Duration = Duration::from_secs(1);
const LONGEST_WAIT: Duration = Duration::from_secs(60);
/// How long stopping may take.
const STOP: Duration = Duration::from_secs(5);

#[derive(Clone, Copy, Debug, PartialEq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum MqttStatus {
    Off,
    Connecting,
    Connected,
    Disconnected,
}

pub struct Publisher {
    status: Arc<Mutex<MqttStatus>>,
    stopping: watch::Sender<bool>,
    task: Option<JoinHandle<()>>,
}

impl Publisher {
    /// Without a broker, it is off.
    pub fn start(broker: Option<Broker>, prefix: String, app: &App) -> Self {
        let (stopping, stop) = watch::channel(false);
        let Some(broker) = broker else {
            let status = Arc::new(Mutex::new(MqttStatus::Off));
            return Self {
                status,
                stopping,
                task: None,
            };
        };
        let status = Arc::new(Mutex::new(MqttStatus::Connecting));
        let address = &broker.address;
        let (host, port) = (&address.host, address.port);
        eprintln!("rollcall: publishing Home Assistant entities to {host}:{port}");
        let link = Link {
            broker,
            prefix,
            app: app.clone(),
            status: status.clone(),
            stop,
        };
        Self {
            status,
            stopping,
            task: Some(tokio::spawn(link.run())),
        }
    }

    pub fn status(&self) -> MqttStatus {
        *self.status.lock().unwrap()
    }

    pub async fn stop(mut self) {
        let _ = self.stopping.send(true);
        if let Some(task) = self.task.take() {
            let _ = timeout(STOP, task).await;
        }
    }
}

struct Link {
    broker: Broker,
    prefix: String,
    app: App,
    status: Arc<Mutex<MqttStatus>>,
    stop: watch::Receiver<bool>,
}

impl Link {
    fn set(&self, status: MqttStatus) {
        *self.status.lock().unwrap() = status;
    }

    fn is_stopping(&self) -> bool {
        *self.stop.borrow()
    }

    /// Stay connected and publishing until told to stop. As in Python, the wait before the next
    /// try only grows: a connection that is lost counts as one that failed.
    async fn run(mut self) {
        let mut wait = FIRST_WAIT;
        while !self.is_stopping() {
            if let Err(error) = self.session().await {
                // It names the problem, such as a refusal; never the password.
                let failure = broker::failure(&error);
                eprintln!("rollcall: Home Assistant MQTT: connection failed: {failure}");
            }
            if self.is_stopping() {
                break;
            }
            self.set(MqttStatus::Disconnected);
            let clock = self.app.clock();
            let mut stop = self.stop.clone();
            tokio::select! {
                () = clock.wait_until(clock.running() + wait) => {}
                _ = stop.wait_for(|stopping| *stopping) => {}
            }
            wait = (wait * 2).min(LONGEST_WAIT);
        }
        self.set(MqttStatus::Off);
    }

    /// Ends without an error only when told to stop.
    async fn session(&mut self) -> Result<(), MqttError> {
        let id = broker::client_id("rollcall")?;
        let mut session = broker::open(&self.broker, id, true).await?;
        self.set(MqttStatus::Connected);
        eprintln!("rollcall: Home Assistant MQTT: connected");
        session
            .subscribe_and_wait(&birth_topic(&self.prefix))
            .await?;
        // The retained messages on the server's own topics come once, after subscribing. Those
        // that this version no longer publishes, such as the products' entities of earlier
        // versions, are cleared, which removes them from Home Assistant.
        for topic in owned_topics(&self.prefix) {
            session.subscribe_and_wait(&topic).await?;
        }
        let mut stale = BTreeSet::<String>::new();
        let mut published = Messages::new();
        session
            .publish_and_wait(AVAILABILITY_TOPIC, ONLINE, true)
            .await?;
        let mut resend = false;
        while !self.is_stopping() {
            if resend {
                published.clear();
                session
                    .publish_and_wait(AVAILABILITY_TOPIC, ONLINE, true)
                    .await?;
            }
            match self.read().await {
                Ok(current) => {
                    for (topic, payload) in entities::changes(&published, &current) {
                        session.publish_and_wait(&topic, &payload, true).await?;
                    }
                    published = current;
                    // Only a look that read the database knows what is still published. The
                    // stale ones wait for the next that does.
                    for topic in std::mem::take(&mut stale) {
                        if published.iter().all(|(current, _)| *current != topic) {
                            session.publish_and_wait(&topic, "", true).await?;
                        }
                    }
                }
                Err(failure) => {
                    eprintln!(
                        "rollcall: Home Assistant MQTT: could not read the database: {failure:?}"
                    );
                }
            }
            resend = self.wait(&mut session, &mut stale).await?;
        }
        session
            .publish_and_wait(AVAILABILITY_TOPIC, OFFLINE, true)
            .await?;
        session.disconnect().await;
        Ok(())
    }

    /// Wait for the next poll, a stop, or Home Assistant starting again, which is true. Meanwhile
    /// note the retained messages on the server's topics, so stale ones can be cleared.
    async fn wait(
        &mut self,
        session: &mut Session,
        stale: &mut BTreeSet<String>,
    ) -> Result<bool, MqttError> {
        let clock = self.app.clock();
        let poll = clock.running() + POLL;
        let mut stop = self.stop.clone();
        loop {
            let message = tokio::select! {
                () = clock.wait_until(poll) => return Ok(false),
                _ = stop.wait_for(|stopping| *stopping) => return Ok(false),
                message = session.next() => message?,
            };
            if is_owned(&message.topic, &self.prefix) {
                if message.retain
                    && !message.payload.is_empty()
                    && message.topic != AVAILABILITY_TOPIC
                {
                    stale.insert(message.topic);
                }
                continue;
            }
            // Its first 16 bytes, as Python read them.
            let start = &message.payload[..message.payload.len().min(16)];
            if String::from_utf8_lossy(start).trim() == ONLINE {
                return Ok(true);
            }
        }
    }

    async fn read(&self) -> Result<Messages, Failure> {
        let app = &self.app;
        // Read each time, for the requests' links.
        let email = read_group(EMAIL, &app.database, &app.settings).await?;
        let public_url = email
            .into_iter()
            .find(|setting| setting.definition.key == "public_url")
            .and_then(|setting| setting.value);
        let mut database = app.database.connections().begin().await?;
        let snapshot = snapshot::take(&mut database, public_url.as_deref()).await?;
        database.commit().await?;
        Ok(entities::messages(&snapshot, &self.prefix))
    }
}
