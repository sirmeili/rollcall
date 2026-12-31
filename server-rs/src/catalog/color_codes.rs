//! Reading BambuStudio's list of color codes, `{"data": [...]}`: for each color that Bambu Lab
//! sells, the code it is sold under (10101), and the filament (GFA00) and color (K0) that its tags
//! have. Only these three are kept.

use crate::fields::{Mistake, text};
use crate::json::{self, Json};
use crate::values::not_like;

const LONGEST: usize = 16;

#[derive(Debug, PartialEq)]
pub struct ColorCode {
    pub bambu_code: String,
    pub filament_id: String,
    pub color_code: String,
}

/// The list, or what is wrong with it: a short sentence that an Admin sees.
pub fn read_color_codes(file: &[u8]) -> Result<Vec<ColorCode>, String> {
    let file = json::parse(file).map_err(|_| "the file is not valid JSON")?;
    let data = match file {
        Json::Object(fields) => fields.into_iter().find(|(name, _)| name == "data"),
        _ => None,
    };
    let Some((_, Json::List(entries))) = data else {
        return Err("the file's format changed".to_owned());
    };
    let entries: Option<Vec<_>> = entries.into_iter().map(object).collect();
    let entries = entries.ok_or("the file's format changed")?;
    if entries.is_empty() {
        return Err("the file has no entries".to_owned());
    }
    entries.into_iter().map(read_entry).collect()
}

fn object(value: Json) -> Option<Vec<(String, Json)>> {
    match value {
        Json::Object(fields) => Some(fields),
        _ => None,
    }
}

fn read_entry(mut entry: Vec<(String, Json)>) -> Result<ColorCode, String> {
    let mut field = |name: &str, allowed: fn(&u8) -> bool, pattern: &str| {
        let at = entry.iter().position(|(known, _)| known == name);
        let at = at.ok_or_else(|| format!("the file has a missing field: {name}"))?;
        code(entry.swap_remove(at).1, allowed, pattern)
            .map_err(|_| format!("the file has a field that is not valid: {name}"))
    };
    Ok(ColorCode {
        bambu_code: field("fila_color_code", u8::is_ascii_digit, "^[0-9]+$")?,
        filament_id: field("fila_id", u8::is_ascii_alphanumeric, "^[A-Za-z0-9]+$")?,
        color_code: field("color_code", u8::is_ascii_alphanumeric, "^[A-Za-z0-9]+$")?,
    })
}

fn code(value: Json, allowed: fn(&u8) -> bool, pattern: &str) -> Result<String, Mistake> {
    let code = text(1, LONGEST)(value)?;
    if code.bytes().all(|character| allowed(&character)) {
        Ok(code)
    } else {
        Err(not_like(pattern))
    }
}
