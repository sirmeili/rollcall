//! The links to Home Assistant: entities over MQTT (`publisher.rs`), and events through its REST
//! API (`events.rs`). Both are built from the settings in use. Saving those starts both again with
//! the new values, so a change applies without restarting the server.
//!
//! ```ignore
//! HomeAssistant::start(&app).await;      // as the program starts
//! app.home_assistant.reload(&app).await; // its settings changed
//! ```

pub mod address;
pub mod broker;
mod config;
mod entities;
mod events;
mod publisher;
mod rest;
mod snapshot;

use serde::Serialize;
use tokio::sync::Mutex as AsyncMutex;

pub use config::{Broker, Config, Entered};
pub use entities::{
    AVAILABILITY_TOPIC, DEVICE_NAME, LOW_FILAMENT, LOW_STOCK_TOPIC, NODE, ONLINE, TOTALS,
    TOTALS_TOPIC, config_topic,
};
use events::{EventsStatus, Sender};
use publisher::{MqttStatus, Publisher};
pub use rest::{Problem, Rest};

use crate::app::App;
use crate::app_settings::{Current, HOME_ASSISTANT, read_group};
use crate::inventory::Summary;

struct Links {
    publisher: Publisher,
    sender: Sender,
}

/// The links, once they have started.
#[derive(Default)]
pub struct HomeAssistant {
    links: AsyncMutex<Option<Links>>,
    /// What the health check shows, which doesn't wait while the links start again.
    status: std::sync::Mutex<Option<(MqttStatus, EventsStatus)>>,
}

/// The state of the links.
#[derive(Serialize)]
pub struct Status {
    mqtt: MqttStatus,
    events: EventsStatus,
}

impl HomeAssistant {
    /// Start the links with the settings in use.
    pub async fn start(app: &App) {
        let mut links = app.home_assistant.links.lock().await;
        *links = Some(start_links(app).await);
    }

    /// Stop the links, if they have started, and start them with the settings in use now.
    pub async fn reload(&self, app: &App) {
        let mut links = self.links.lock().await;
        let Some(old) = links.take() else {
            return;
        };
        old.publisher.stop().await;
        old.sender.stop().await;
        *links = Some(start_links(app).await);
        eprintln!("rollcall: Home Assistant settings applied");
    }

    /// Stop the links: the entities show as unavailable.
    pub async fn stop(&self) {
        let Some(old) = self.links.lock().await.take() else {
            return;
        };
        old.publisher.stop().await;
        old.sender.stop().await;
    }

    pub fn status(&self) -> Status {
        let off = (MqttStatus::Off, EventsStatus::Off);
        let found = match self.links.try_lock() {
            Ok(links) => links.as_ref().map_or(off, |links| {
                (links.publisher.status(), links.sender.status())
            }),
            // They are starting again: as they were.
            Err(_) => self.status.lock().unwrap().unwrap_or(off),
        };
        let (mqtt, events) = found;
        *self.status.lock().unwrap() = Some((mqtt, events));
        Status { mqtt, events }
    }

    /// The database poll saw these products go low: fire an event for each, if events are on.
    pub async fn became_low(&self, products: &[Summary]) {
        if let Some(links) = self.links.lock().await.as_ref() {
            links.sender.became_low(products);
        }
    }
}

async fn start_links(app: &App) -> Links {
    let config = match read_group(HOME_ASSISTANT, &app.database, &app.settings).await {
        Ok(settings) => Config::of(settings, &Entered::default(), log),
        Err(failure) => {
            eprintln!("rollcall: Home Assistant: could not read its settings: {failure:?}");
            Config {
                broker: None,
                prefix: String::new(),
                rest: None,
            }
        }
    };
    Links {
        publisher: Publisher::start(config.broker, config.prefix, app),
        sender: Sender::start(config.rest, app),
    }
}

/// The server's warnings.
fn log(warning: &str) {
    eprintln!("rollcall: {warning}");
}

/// What the Settings page's Test found, for each link.
#[derive(Serialize)]
pub struct Tried {
    mqtt: Outcome,
    events: Outcome,
}

#[derive(Serialize)]
#[serde(rename_all = "lowercase")]
enum Outcome {
    Ok,
    /// Not set, so there is nothing to try.
    Off,
    Unreachable,
    Refused,
    Error,
}

impl From<broker::Outcome> for Outcome {
    fn from(outcome: broker::Outcome) -> Self {
        match outcome {
            broker::Outcome::Unreachable => Self::Unreachable,
            broker::Outcome::Refused => Self::Refused,
            broker::Outcome::Error => Self::Error,
        }
    }
}

impl From<Problem> for Outcome {
    fn from(problem: Problem) -> Self {
        match problem {
            Problem::Unreachable => Self::Unreachable,
            Problem::Refused => Self::Refused,
            Problem::Error => Self::Error,
        }
    }
}

/// Connect to the broker once and say goodbye, and ask Home Assistant once.
pub async fn test(settings: Vec<Current>, entered: &Entered) -> Tried {
    let config = Config::of(settings, entered, log);
    let mqtt = match &config.broker {
        None => Outcome::Off,
        Some(broker) => match try_broker(broker).await {
            Ok(()) => Outcome::Ok,
            Err(outcome) => outcome.into(),
        },
    };
    let events = match &config.rest {
        None => Outcome::Off,
        Some(rest) => match rest.check().await {
            Ok(()) => Outcome::Ok,
            Err(error) => error.problem.into(),
        },
    };
    Tried { mqtt, events }
}

async fn try_broker(broker: &Broker) -> Result<(), broker::Outcome> {
    let failed = |error| broker::Outcome::of(&error);
    let id = broker::client_id("rollcall-test").map_err(failed)?;
    let session = broker::open(broker, id, false).await.map_err(failed)?;
    session.disconnect().await;
    Ok(())
}
