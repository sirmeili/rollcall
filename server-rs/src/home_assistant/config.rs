//! The Home Assistant settings in use: saved in the app, else from the environment or `.env`.

use super::address::{BrokerAddress, api_address, broker_address};
use super::rest::Rest;
use crate::app_settings::Current;

const DEFAULT_PREFIX: &str = "homeassistant";

/// Where the broker is, and how to log in. It has no `Debug`, so the password can't be logged.
#[derive(Clone)]
pub struct Broker {
    pub address: BrokerAddress,
    pub user: Option<String>,
    pub password: Option<String>,
}

#[derive(Clone)]
pub struct Config {
    /// None: the entities are off.
    pub broker: Option<Broker>,
    pub prefix: String,
    /// None: the events are off.
    pub rest: Option<Rest>,
}

/// Values entered on the Settings page and not saved, which its Test tries.
#[derive(Default)]
pub struct Entered {
    /// Checked values, by key. An empty secret is the saved one.
    pub values: Vec<(String, String)>,
    /// Secrets to leave out.
    pub cleared: Vec<String>,
}

impl Config {
    /// From the group's settings, with what was entered on top. `warn` is told of a setting that
    /// can't be used.
    pub fn of(settings: Vec<Current>, entered: &Entered, warn: impl Fn(&str)) -> Self {
        let value = |key: &str| -> Option<String> {
            let setting = settings
                .iter()
                .find(|setting| setting.definition.key == key)?;
            if entered.cleared.iter().any(|cleared| cleared == key) {
                return None;
            }
            let given = entered.values.iter().find(|(name, _)| name == key);
            match given {
                Some((_, value)) if !value.is_empty() || !setting.definition.is_secret => {
                    Some(value.clone()).filter(|value| !value.is_empty())
                }
                _ => setting.value.clone(),
            }
        };
        let broker = value("mqtt_url").and_then(|url| match broker_address(&url) {
            Ok(address) => Some(Broker {
                address,
                user: value("mqtt_user"),
                password: value("mqtt_password"),
            }),
            Err(_) => {
                warn("Home Assistant MQTT: the broker URL is not usable; entities are off");
                None
            }
        });
        let rest = match (value("ha_url"), value("ha_token")) {
            (Some(url), Some(token)) => match api_address(&url) {
                Ok(url) => Some(Rest::new(url, token)),
                Err(_) => {
                    warn("Home Assistant events: the HA URL is not usable; events are off");
                    None
                }
            },
            _ => None,
        };
        let prefix = value("ha_discovery_prefix").unwrap_or_else(|| DEFAULT_PREFIX.to_owned());
        Self {
            broker,
            prefix,
            rest,
        }
    }
}
