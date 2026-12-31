//! `Metadata/project_settings.config`: the settings of the project as JSON. Only the type and the
//! color of each filament are read.

use std::fmt;
use std::io::{Read, Seek};

use serde::de::{Deserializer, IgnoredAny, MapAccess, SeqAccess, Visitor};
use serde::{Deserialize, de};

use super::limits::{LARGEST_CONFIG, Limits, Unreadable};
use super::values::{color, text};
use super::{Archive, PROJECT_SETTINGS};

/// The rest of a longer list is passed over. A printer has a few dozen filaments at most.
const LONGEST_LIST: usize = 10_000;

/// What the project says about each filament, in the order of their numbers.
#[derive(Default)]
pub struct ProjectFilaments {
    materials: List,
    colors: List,
}

impl ProjectFilaments {
    pub fn material(&self, number: i64) -> Option<String> {
        text(self.materials.get(number)?)
    }

    pub fn color(&self, number: i64) -> Option<String> {
        color(self.colors.get(number)?)
    }
}

/// Without any if the file has none.
pub fn read<F: Read + Seek>(
    archive: &mut Archive<F>,
    limits: &Limits,
) -> Result<ProjectFilaments, Unreadable> {
    if !archive.has(PROJECT_SETTINGS) {
        return Ok(ProjectFilaments::default());
    }
    let mut content = Vec::new();
    let mut entry = archive.unpack(PROJECT_SETTINGS, LARGEST_CONFIG, limits)?;
    entry.read_to_end(&mut content).map_err(|_| Unreadable)?;
    let content = content.strip_prefix(b"\xEF\xBB\xBF").unwrap_or(&content);
    serde_json::from_slice(content).map_err(|_| Unreadable)
}

/// The texts of a list. What isn't a text is None, and what isn't a list is an empty one.
#[derive(Default)]
struct List(Vec<Option<String>>);

impl List {
    /// The filaments count from 1.
    fn get(&self, number: i64) -> Option<&str> {
        let place = usize::try_from(number).ok()?.checked_sub(1)?;
        self.0.get(place)?.as_deref()
    }
}

impl<'de> Deserialize<'de> for ProjectFilaments {
    fn deserialize<D: Deserializer<'de>>(json: D) -> Result<Self, D::Error> {
        struct Settings;

        impl<'de> Visitor<'de> for Settings {
            type Value = ProjectFilaments;

            fn expecting(&self, formatter: &mut fmt::Formatter) -> fmt::Result {
                formatter.write_str("the project's settings")
            }

            fn visit_map<A: MapAccess<'de>>(
                self,
                mut settings: A,
            ) -> Result<ProjectFilaments, A::Error> {
                let mut found = ProjectFilaments::default();
                // The last of several with one name counts.
                while let Some(name) = settings.next_key::<String>()? {
                    match name.as_str() {
                        "filament_type" => found.materials = settings.next_value()?,
                        "filament_colour" => found.colors = settings.next_value()?,
                        _ => {
                            settings.next_value::<IgnoredAny>()?;
                        }
                    }
                }
                Ok(found)
            }
        }

        json.deserialize_map(Settings)
    }
}

impl<'de> Deserialize<'de> for List {
    fn deserialize<D: Deserializer<'de>>(json: D) -> Result<Self, D::Error> {
        match Setting::deserialize(json)? {
            Setting::List(list) => Ok(list),
            _ => Ok(Self::default()),
        }
    }
}

/// Any value there can be. serde_json's own type for that would take ten times the memory of the
/// file.
enum Setting {
    Text(String),
    List(List),
    Another,
}

impl<'de> Deserialize<'de> for Setting {
    fn deserialize<D: Deserializer<'de>>(json: D) -> Result<Self, D::Error> {
        json.deserialize_any(AnySetting)
    }
}

struct AnySetting;

impl<'de> Visitor<'de> for AnySetting {
    type Value = Setting;

    fn expecting(&self, formatter: &mut fmt::Formatter) -> fmt::Result {
        formatter.write_str("a setting")
    }

    fn visit_str<E: de::Error>(self, text: &str) -> Result<Setting, E> {
        Ok(Setting::Text(text.to_owned()))
    }

    fn visit_seq<A: SeqAccess<'de>>(self, mut values: A) -> Result<Setting, A::Error> {
        let mut list = Vec::new();
        while list.len() < LONGEST_LIST {
            let Some(value) = values.next_element()? else {
                return Ok(Setting::List(List(list)));
            };
            list.push(match value {
                Setting::Text(text) => Some(text),
                _ => None,
            });
        }
        while values.next_element::<IgnoredAny>()?.is_some() {}
        Ok(Setting::List(List(list)))
    }

    fn visit_map<A: MapAccess<'de>>(self, mut values: A) -> Result<Setting, A::Error> {
        while values.next_entry::<IgnoredAny, IgnoredAny>()?.is_some() {}
        Ok(Setting::Another)
    }

    fn visit_bool<E: de::Error>(self, _: bool) -> Result<Setting, E> {
        Ok(Setting::Another)
    }

    fn visit_i64<E: de::Error>(self, _: i64) -> Result<Setting, E> {
        Ok(Setting::Another)
    }

    fn visit_u64<E: de::Error>(self, _: u64) -> Result<Setting, E> {
        Ok(Setting::Another)
    }

    fn visit_f64<E: de::Error>(self, _: f64) -> Result<Setting, E> {
        Ok(Setting::Another)
    }

    fn visit_unit<E: de::Error>(self) -> Result<Setting, E> {
        Ok(Setting::Another)
    }
}
