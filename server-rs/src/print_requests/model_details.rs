//! What was read from a model file when it was uploaded: its plates, filaments and parts. It is
//! stored as JSON.

use std::collections::HashSet;

use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};

use crate::answers::Failure;
use crate::catalog::{Similar, Stock};

#[derive(Deserialize, Serialize)]
pub struct ModelDetails {
    /// Which version of the reader read them.
    parser_version: i64,
    slicer: Option<Slicer>,
    /// Whether the slicer's grams and time are in the file.
    sliced: bool,
    plates: Vec<Plate>,
    model_filaments: Vec<ModelFilament>,
    parts: Vec<Part>,
    /// What couldn't be read, or isn't in the file.
    warnings: Vec<String>,
}

#[derive(Deserialize, Serialize)]
struct Slicer {
    name: String,
    version: Option<String>,
}

#[derive(Deserialize, Serialize)]
struct Plate {
    number: i64,
    seconds: Option<i64>,
    grams: Option<i64>,
    objects: Vec<String>,
}

#[derive(Deserialize, Serialize)]
struct ModelFilament {
    /// What the file calls it, from 1.
    number: i64,
    #[serde(rename = "type")]
    material: Option<String>,
    /// RRGGBB.
    color: Option<String>,
    grams: Option<i64>,
    /// The products in stock that look like it. Not stored.
    #[serde(default, skip_deserializing)]
    similar: Vec<Similar>,
}

#[derive(Deserialize, Serialize)]
struct Part {
    name: String,
    plate: i64,
    model_filament: i64,
}

impl ModelDetails {
    /// None: there is no file, it is an STL, or it was saved before files were read.
    pub fn read(stored: Option<&str>) -> Result<Option<Self>, Failure> {
        from_json(stored)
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
