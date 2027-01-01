//! The reports heard on one connection, and what they say about each slot.

use std::collections::BTreeMap;

use serde_json::{Map, Value};

use crate::printer::connection::LONGEST_REPORT;
use crate::printer::report::{AmsView, Slot};
use crate::python::str;

/// A tag's IDs, and what to call it. Only the label is ever printed.
pub struct TagIds {
    pub label: String,
    pub tag_uid: String,
    pub tray_uid: String,
}

#[derive(Default)]
pub struct Capture {
    pub messages: Vec<Value>,
    view: AmsView,
    /// Every field of each tray as last reported, by its unit and tray.
    raw: BTreeMap<(String, String), Map<String, Value>>,
}

impl Capture {
    pub fn add(&mut self, payload: &[u8]) {
        if payload.len() > LONGEST_REPORT {
            return;
        }
        let Ok(message) = serde_json::from_str(&String::from_utf8_lossy(payload)) else {
            return;
        };
        self.view.apply(&message);
        self.add_raw(&message);
        self.messages.push(message);
    }

    fn add_raw(&mut self, message: &Value) {
        let units = message["print"]["ams"]["ams"].as_array();
        for unit in units.into_iter().flatten() {
            for tray in unit["tray"].as_array().into_iter().flatten() {
                let (Some(tray_id), Some(fields)) = (id(tray), tray.as_object()) else {
                    continue;
                };
                let Some(unit_id) = id(unit) else {
                    continue;
                };
                let known = self.raw.entry((unit_id, tray_id)).or_default();
                known.extend(fields.clone());
            }
        }
    }

    fn raw_of(&self, slot: Slot) -> Option<&Map<String, Value>> {
        let key = (slot.unit.to_string(), slot.tray.to_string());
        self.raw.get(&key)
    }

    /// What each slot reports, and which tags are in it. No ID is in the text.
    pub fn describe(&self, tags: &[TagIds]) -> Vec<String> {
        let trays = self.view.trays();
        if trays.is_empty() {
            return vec!["No AMS in the report.".to_owned()];
        }
        let mut lines = Vec::new();
        let nothing = Map::new();
        for (slot, tray) in trays {
            if !tray.is_loaded() {
                lines.push(format!("{slot}: empty"));
                continue;
            }
            let raw = self.raw_of(slot).unwrap_or(&nothing);
            let known =
                |value: Option<String>, otherwise: &str| value.unwrap_or(otherwise.to_owned());
            lines.push(format!(
                "{slot}: {} / {} / material {} / color {} / remain {} -> {}",
                known(tray.filament_type, "?"),
                known(tray.sub_brand, "-"),
                known(tray.material_id, "-"),
                known(tray.color_rgba, "-"),
                known(raw.get("remain").map(str), "-"),
                known(
                    tray.remaining_pct.map(|percent| format!("{percent}%")),
                    "unknown"
                ),
            ));
            lines.push(format!(
                "    tray_uuid: {}; tag_uid: {}",
                state_of_id(raw.get("tray_uuid")),
                state_of_id(raw.get("tag_uid"))
            ));
            for tag in tags {
                let label = &tag.label;
                if upper(raw, "tray_uuid") == tag.tray_uid {
                    lines.push(format!("    {label}: tray_uuid equals the tag's tray UID"));
                }
                if upper(raw, "tag_uid") == tag.tag_uid {
                    lines.push(format!("    {label}: tag_uid equals the tag's UID"));
                }
            }
        }
        for tag in tags {
            let is_in = |raw: &Map<String, Value>| {
                upper(raw, "tray_uuid") == tag.tray_uid || upper(raw, "tag_uid") == tag.tag_uid
            };
            if !self.raw.values().any(is_in) {
                lines.push(format!("{}: matches no slot", tag.label));
            }
        }
        lines
    }
}

/// The `id` of a unit or a tray, if it is a number. It may be written as text.
fn id(part: &Value) -> Option<String> {
    let text = str(part.get("id")?);
    let is_number = !text.is_empty() && text.bytes().all(|byte| byte.is_ascii_digit());
    let number: u32 = text.parse().ok().filter(|_| is_number)?;
    Some(number.to_string())
}

fn upper(raw: &Map<String, Value>, field: &str) -> String {
    raw.get(field).map(str).unwrap_or_default().to_uppercase()
}

fn state_of_id(id: Option<&Value>) -> String {
    let id = id.and_then(Value::as_str).unwrap_or_default();
    if id.trim().is_empty() {
        "missing".to_owned()
    } else if id.bytes().all(|byte| byte == b'0') {
        "all zeros".to_owned()
    } else {
        format!("{} hex digits", id.chars().count())
    }
}
