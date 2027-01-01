//! What the environment and `.env` give the settings that can be saved in the app.

use std::fmt;

use super::{DEFINITIONS, Definition};
use crate::numbers::whole_number;
use crate::spaces::without_spaces;
use crate::variables::Variables;

/// The settings that are set there, and their values.
#[derive(Clone)]
pub struct Starting(Vec<(&'static str, String)>);

/// Never the values, some of which are secrets.
impl fmt::Debug for Starting {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        let names = self.0.iter().map(|(key, _)| key);
        formatter.debug_list().entries(names).finish()
    }
}

impl Starting {
    /// Or which one is wrong, without its value.
    pub fn read(variables: &Variables) -> Result<Self, String> {
        let mut set = Vec::new();
        for definition in DEFINITIONS {
            let Some(text) = variables.get(definition.key) else {
                continue;
            };
            let value = starting_value(definition, &text)
                .map_err(|rule| format!("{}: {rule}", definition.key.to_uppercase()))?;
            if let Some(value) = value {
                set.push((definition.key, value));
            }
        }
        Ok(Self(set))
    }

    /// None if it isn't set, or set to nothing.
    pub fn get(&self, key: &str) -> Option<&str> {
        let found = self.0.iter().find(|(name, _)| *name == key);
        found.map(|(_, value)| value.as_str())
    }
}

/// The value in the form that a saved one has, or what is wrong with it.
fn starting_value(definition: &Definition, text: &str) -> Result<Option<String>, &'static str> {
    let trimmed = without_spaces(text);
    let check = definition.check;
    let value = match definition.key {
        "tz" if trimmed.is_empty() => "UTC".to_owned(),
        "smtp_password" | "mqtt_password" => {
            return Ok(Some(text.to_owned()).filter(|text| !text.is_empty()));
        }
        _ if trimmed.is_empty() => {
            // What has a default can't be turned off.
            return definition
                .default
                .map_or(Ok(None), |_| Err("needs a value"));
        }
        // These may also be written like `465.0`.
        "session_days" | "smtp_port" => {
            let number = whole_number(text).map(|number| number.to_string());
            check(number.as_deref().unwrap_or(trimmed))?
        }
        "similarity_cutoff" => {
            check(trimmed)?;
            // `10` is shown as `10.0`, as the default is.
            let number = trimmed.replace('_', "").parse::<f64>();
            number.map_or(trimmed.to_owned(), |number| format!("{number:?}"))
        }
        // With a space it is another word.
        "catalog_sync" | "smtp_security" | "ha_discovery_prefix" => check(text)?,
        // A wrong one of these has never stopped the server. What it is for doesn't work.
        "cf_access_client_id"
        | "cf_access_client_secret"
        | "firebase_project_id"
        | "firebase_app_id"
        | "firebase_api_key"
        | "firebase_sender_id"
        | "firebase_service_account" => check(trimmed).unwrap_or(trimmed.to_owned()),
        _ => check(trimmed)?,
    };
    Ok(Some(value))
}
