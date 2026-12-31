//! What was read from a model file when it was uploaded: its plates, filaments and parts. It is
//! stored as JSON. `model_reader/` reads it from the file.

use std::collections::HashSet;

use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::answers::Failure;
use crate::catalog::{Similar, Stock};
use crate::python;

/// Raise this when the reader reads something else than before, so that what an older one read can
/// be found.
pub const READER_VERSION: i64 = 1;

#[derive(Deserialize, Serialize)]
pub struct ModelDetails {
    /// Which version of the reader read them.
    pub parser_version: i64,
    pub slicer: Option<Slicer>,
    /// Whether the slicer's grams and time are in the file.
    pub sliced: bool,
    pub plates: Vec<Plate>,
    pub model_filaments: Vec<ModelFilament>,
    pub parts: Vec<Part>,
    /// What couldn't be read, or isn't in the file.
    pub warnings: Vec<String>,
}

#[derive(Deserialize, Serialize)]
pub struct Slicer {
    pub name: String,
    pub version: Option<String>,
}

#[derive(Deserialize, Serialize)]
pub struct Plate {
    pub number: i64,
    pub seconds: Option<i64>,
    pub grams: Option<i64>,
    pub objects: Vec<String>,
}

#[derive(Deserialize, Serialize)]
pub struct ModelFilament {
    /// What the file calls it, from 1.
    pub number: i64,
    #[serde(rename = "type")]
    pub material: Option<String>,
    /// RRGGBB.
    pub color: Option<String>,
    pub grams: Option<i64>,
    /// The products in stock that look like it. Not stored.
    #[serde(default, skip_deserializing)]
    pub similar: Vec<Similar>,
}

#[derive(Deserialize, Serialize)]
pub struct Part {
    pub name: String,
    pub plate: i64,
    pub model_filament: i64,
}

impl ModelDetails {
    /// None: there is no file, it is an STL, or it was saved before files were read.
    pub fn read(stored: Option<&str>) -> Result<Option<Self>, Failure> {
        from_json(stored)
    }

    /// As it is stored: as the Python server writes it, and without what is in stock now.
    pub fn to_stored(&self) -> Result<String, Failure> {
        let unlikely = |error| Failure::broken("a model file's details", error);
        let mut stored = serde_json::to_value(self).map_err(unlikely)?;
        if let Some(filaments) = stored["model_filaments"].as_array_mut() {
            for filament in filaments.iter_mut().filter_map(Value::as_object_mut) {
                filament.shift_remove("similar");
            }
        }
        if let Some(fields) = stored.as_object_mut()
            && let Some(version) = fields.shift_remove("parser_version")
        {
            fields.insert("parser_version".to_owned(), version);
        }
        Ok(python::json(&stored))
    }

    pub fn filament_numbers(&self) -> HashSet<i64> {
        self.model_filaments.iter().map(|it| it.number).collect()
    }

    /// The grams of one of its filaments, if the file says.
    pub fn grams_of(&self, number: i64) -> Option<i64> {
        let found = self.model_filaments.iter().find(|it| it.number == number);
        found?.grams
    }

    /// Find what is in stock that looks like each filament.
    pub fn suggest(&mut self, stock: &Stock, cutoff: f64) {
        for filament in &mut self.model_filaments {
            if let Some(color) = filament.color.as_deref().filter(|it| !it.is_empty()) {
                let material = filament.material.as_deref().unwrap_or_default();
                filament.similar = stock.similar_to(color, material, cutoff);
            }
        }
    }
}

/// What a JSON column holds. The Python server can write `null` in one that is empty.
pub fn from_json<T: DeserializeOwned>(stored: Option<&str>) -> Result<Option<T>, Failure> {
    serde_json::from_str(stored.unwrap_or("null"))
        .map_err(|error| Failure::broken("a print request's JSON", error))
}
