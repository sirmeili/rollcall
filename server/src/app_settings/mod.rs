//! The settings that can be saved in the app (ADR-0007): their groups, which are secrets, and
//! how each is checked. docs/configuration.md says what they are for.
//!
//! What is saved in the app wins over the environment and `.env`, which win over the default.
//! No answer or log has a secret, or repeats a value that was refused: it may be one.

mod checks;
mod routes;
mod starting;
mod stored;

pub use checks::service_account;
pub use routes::{get_group, reset_setting, save_group, test_home_assistant};
pub use starting::Starting;
pub use stored::{Current, Source, current_settings, read_group};

use crate::spaces::without_spaces;

const LONGEST: usize = 1024;
/// Firebase's key files are about 2,400 characters.
const LONGEST_KEY_FILE: usize = 8192;

pub const EMAIL: &str = "email";
pub const HOME_ASSISTANT: &str = "home-assistant";
pub const SCANNERS: &str = "scanners";

pub struct Definition {
    /// Its name in the app. The environment's is the same, in capitals.
    pub key: &'static str,
    group: &'static str,
    pub is_secret: bool,
    /// A setting without one may be empty, which turns off what it is for.
    default: Option<&'static str>,
    longest: usize,
    /// The value to store, or what is wrong with it.
    check: fn(&str) -> Result<String, &'static str>,
}

const fn define(
    group: &'static str,
    key: &'static str,
    default: Option<&'static str>,
    check: fn(&str) -> Result<String, &'static str>,
) -> Definition {
    Definition {
        key,
        group,
        is_secret: false,
        default,
        longest: LONGEST,
        check,
    }
}

impl Definition {
    const fn secret(self) -> Self {
        Self {
            is_secret: true,
            ..self
        }
    }

    const fn at_most(self, longest: usize) -> Self {
        Self { longest, ..self }
    }

    /// The value to store, which is empty for one that is turned off, or what is wrong with it.
    fn clean(&self, value: &str) -> Result<String, String> {
        let value = without_spaces(value);
        if value.chars().count() > self.longest {
            return Err(format!("at most {} characters", self.longest));
        }
        if !value.is_empty() {
            return (self.check)(value).map_err(str::to_owned);
        }
        match self.default {
            Some(_) => Err("needs a value".to_owned()),
            None => Ok(String::new()),
        }
    }
}

/// In the order in which the Settings page gets them.
const DEFINITIONS: &[Definition] = &[
    define("general", "tz", Some("UTC"), checks::time_zone),
    define("general", "session_days", Some("30"), checks::session_days),
    define("general", "currency", Some("USD"), checks::currency),
    define(SCANNERS, "bambu_kdf_salt", None, checks::tag_key_constant).secret(),
    define(SCANNERS, "cf_access_client_id", None, checks::access_id),
    define(
        SCANNERS,
        "cf_access_client_secret",
        None,
        checks::access_secret,
    )
    .secret(),
    define(
        "catalog",
        "catalog_sync",
        Some("daily"),
        checks::catalog_sync,
    ),
    define("catalog", "similarity_cutoff", Some("10.0"), checks::cutoff),
    define(
        "catalog",
        "store_address",
        Some("https://us.store.bambulab.com"),
        checks::store_address,
    ),
    define(EMAIL, "smtp_host", None, checks::smtp_host),
    define(EMAIL, "smtp_port", Some("587"), checks::smtp_port),
    define(
        EMAIL,
        "smtp_security",
        Some("starttls"),
        checks::smtp_security,
    ),
    define(EMAIL, "smtp_user", None, checks::anything),
    define(EMAIL, "smtp_password", None, checks::anything).secret(),
    define(EMAIL, "smtp_from", None, checks::smtp_from),
    define(EMAIL, "public_url", None, checks::public_url),
    define(
        PHONES,
        "firebase_project_id",
        None,
        checks::firebase_project,
    ),
    define(PHONES, "firebase_app_id", None, checks::firebase_app),
    define(PHONES, "firebase_api_key", None, checks::firebase_api_key),
    define(PHONES, "firebase_sender_id", None, checks::firebase_sender),
    define(
        PHONES,
        "firebase_service_account",
        None,
        checks::firebase_key_file,
    )
    .secret()
    .at_most(LONGEST_KEY_FILE),
    define(HOME_ASSISTANT, "mqtt_url", None, checks::mqtt_url),
    define(HOME_ASSISTANT, "mqtt_user", None, checks::anything),
    define(HOME_ASSISTANT, "mqtt_password", None, checks::anything).secret(),
    define(
        HOME_ASSISTANT,
        "ha_discovery_prefix",
        Some("homeassistant"),
        checks::discovery_prefix,
    ),
    define(HOME_ASSISTANT, "ha_url", None, checks::ha_url),
    define(HOME_ASSISTANT, "ha_token", None, checks::anything).secret(),
];

pub const PHONES: &str = "phone-notifications";

/// The settings of a group. There are none if there is no such group.
pub fn group(name: &str) -> impl Iterator<Item = &'static Definition> {
    DEFINITIONS.iter().filter(move |it| it.group == name)
}
