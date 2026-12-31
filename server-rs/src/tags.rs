//! What was read from a spool's tag.

use serde_json::{Map, Value};

use crate::answers::Failure;

/// The tag's fields by name, in the order the decoder gave them.
pub type Decoded = Map<String, Value>;

/// Read the column `decoded_json`. A tag that couldn't be read has nothing there, or a JSON null.
pub fn decoded(column: Option<&str>) -> Result<Option<Decoded>, Failure> {
    serde_json::from_str(column.unwrap_or("null"))
        .map_err(|error| Failure::broken("a tag's fields", error))
}
