//! What `--save` writes of a report: only its AMS and print job parts, with everything that
//! identifies a tag, a device, a job or a file replaced. The rest (network, camera, firmware) is
//! left out.

use hmac::{Hmac, KeyInit, Mac};
use regex::Regex;
use serde_json::{Map, Value};
use sha2::Sha256;

use crate::decoder::to_hex;
use crate::python::str;

/// Says what kind of report it is, so it isn't a reason to keep one.
const COMMAND: &str = "command";
/// The parts that are kept, in the order they are written.
const KEPT: [&str; 17] = [
    COMMAND,
    "ams",
    "vt_tray",
    "gcode_state",
    "mc_percent",
    "mc_remaining_time",
    "layer_num",
    "total_layer_num",
    "subtask_name",
    "gcode_file",
    "print_error",
    "task_id",
    "subtask_id",
    "job_id",
    "project_id",
    "profile_id",
    "gcode_start_time",
];
/// Fields in the kept parts whose values are never written.
const SENSITIVE: [&str; 10] = [
    "tray_uuid",
    "tag_uid",
    "chip_id",
    "ams_id",
    "xcam_info",
    "sn",
    "serial",
    "dev_id",
    "subtask_name",
    "gcode_file",
];
const IPV4: &str = r"\b\d{1,3}(?:\.\d{1,3}){3}\b";

pub struct Redactor {
    serial: String,
    /// Known only while the tool runs, so that nothing can be compared with another capture.
    key: [u8; 32],
    ipv4: Regex,
}

impl Redactor {
    pub fn new(serial: &str) -> Self {
        let mut key = [0; 32];
        getrandom::fill(&mut key).expect("the system gives random bytes");
        Self {
            serial: serial.to_owned(),
            key,
            ipv4: Regex::new(IPV4).expect("the pattern is right"),
        }
    }

    /// What may be saved of a message, or None if that is nothing.
    pub fn redact(&self, message: &Value) -> Option<Value> {
        let report = message["print"].as_object()?;
        let part = |name: &str| Some((name.to_owned(), report.get(name)?.clone()));
        let kept: Map<String, Value> = KEPT.into_iter().filter_map(part).collect();
        if kept.keys().all(|name| name == COMMAND) {
            return None;
        }
        let print = Map::from_iter([("print".to_owned(), Value::Object(kept))]);
        Some(self.without_ids(&Value::Object(print)))
    }

    fn without_ids(&self, value: &Value) -> Value {
        match value {
            Value::Object(fields) => {
                let field = |(name, value): (&String, &Value)| {
                    let is_id = SENSITIVE.contains(&name.as_str());
                    let is_empty = value.is_null() || value == "";
                    let value = if is_id && !is_empty {
                        Value::from(self.stand_in(&str(value)))
                    } else {
                        self.without_ids(value)
                    };
                    (name.clone(), value)
                };
                Value::Object(fields.iter().map(field).collect())
            }
            Value::Array(items) => items.iter().map(|item| self.without_ids(item)).collect(),
            Value::String(text) => {
                let text = if self.serial.is_empty() {
                    text.clone()
                } else {
                    text.replace(&self.serial, "SERIAL")
                };
                Value::from(self.ipv4.replace_all(&text, "192.0.2.0"))
            }
            other => other.clone(),
        }
    }

    /// The same for equal values in one capture.
    fn stand_in(&self, text: &str) -> String {
        let mut hash = Hmac::<Sha256>::new_from_slice(&self.key).expect("a key may have any size");
        hash.update(text.as_bytes());
        let hash = to_hex(&hash.finalize().into_bytes()).to_lowercase();
        format!("redacted-{}", &hash[..12])
    }
}
