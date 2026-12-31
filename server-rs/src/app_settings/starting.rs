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
    pub fn read(variables: &Variables) -> Self {
        let set = DEFINITIONS.iter().filter_map(|definition| {
            let text = variables.get(definition.key)?;
            Some((definition.key, starting_value(definition, &text)?))
        });
        Self(set.collect())
    }

    /// None if it isn't set, or set to nothing.
    pub fn get(&self, key: &str) -> Option<&str> {
        let found = self.0.iter().find(|(name, _)| *name == key);
        found.map(|(_, value)| value.as_str())
    }
}

/// The value in the form that a saved one has. A wrong one is left as it is: the Python server
/// refuses it, and ends the program, when it starts.
fn starting_value(definition: &Definition, text: &str) -> Option<String> {
    let trimmed = without_spaces(text);
    match definition.key {
        "tz" if trimmed.is_empty() => return Some("UTC".to_owned()),
        "smtp_password" | "mqtt_password" => {
            return Some(text.to_owned()).filter(|text| !text.is_empty());
        }
        _ if trimmed.is_empty() => return None,
        // These may also be written like `465.0`.
        "session_days" | "smtp_port" => return whole_number(text).map(|number| number.to_string()),
        "similarity_cutoff" => {
            // `10` is shown as `10.0`, as the default is.
            let number = trimmed.replace('_', "").parse::<f64>().ok();
            return number.map(|number| format!("{number:?}"));
        }
        _ => {}
    }
    Some((definition.check)(trimmed).unwrap_or(trimmed.to_owned()))
}
