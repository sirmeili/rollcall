//! More of what a body's field may hold (fields.rs): whole numbers and IDs. Each is read, and a
//! mistake is told, as Python's Pydantic does it.

use crate::fields::{Mistake, any_text};
use crate::json::Json;
use crate::numbers::whole_number;

const NOT_WHOLE: &str = "Input should be a valid integer";

/// A whole number, also as a text (`"5"`), with a point (`5.0`), or as yes or no. One too large
/// for the type is the largest there is.
pub fn number(value: Json) -> Result<i64, Mistake> {
    let cannot_read = |kind, why: &str| Err((kind, format!("{NOT_WHOLE}, {why}")));
    match value {
        Json::Flag(flag) => Ok(i64::from(flag)),
        Json::Number(number) => match whole_number(&number) {
            Some(whole) => Ok(whole),
            None => from_decimal(&number),
        },
        Json::Text(text) => match whole_number(&text) {
            Some(number) => Ok(number),
            None => cannot_read("int_parsing", "unable to parse string as an integer"),
        },
        Json::BrokenText => Err(broken_text()),
        _ => Err(("int_type", NOT_WHOLE.to_owned())),
    }
}

/// A number written with a point or an exponent, or `NaN` or an infinity.
fn from_decimal(number: &str) -> Result<i64, Mistake> {
    let number: f64 = number.parse().unwrap_or(f64::NAN);
    if !number.is_finite() {
        let message = "Input should be a finite number".to_owned();
        return Err(("finite_number", message));
    }
    if number.fract() != 0.0 {
        let message = format!("{NOT_WHOLE}, got a number with a fractional part");
        return Err(("int_from_float", message));
    }
    // Every whole number up to here is exactly a float.
    if number.abs() >= i64::MAX as f64 {
        let message = "Unable to parse input string as an integer, exceeded maximum size";
        return Err(("int_parsing_size", message.to_owned()));
    }
    Ok(number as i64)
}

pub fn number_between(least: i64, most: i64) -> impl FnOnce(Json) -> Result<i64, Mistake> {
    move |value| within(number(value)?, least, most)
}

fn within(number: i64, least: i64, most: i64) -> Result<i64, Mistake> {
    if number < least {
        let message = format!("Input should be greater than or equal to {least}");
        return Err(("greater_than_equal", message));
    }
    if number > most {
        let message = format!("Input should be less than or equal to {most}");
        return Err(("less_than_equal", message));
    }
    Ok(number)
}

fn broken_text() -> Mistake {
    // Read as a text, it says the same.
    any_text(Json::BrokenText).unwrap_err()
}

/// A scanner's ID: up to 64 small letters, digits and hyphens, not starting with a hyphen.
pub fn device_id(value: Json) -> Result<String, Mistake> {
    let id = any_text(value)?;
    let allowed = |c: u8| c.is_ascii_lowercase() || c.is_ascii_digit() || c == b'-';
    if (1..=64).contains(&id.len()) && !id.starts_with('-') && id.bytes().all(allowed) {
        return Ok(id);
    }
    Err(not_like("^[a-z0-9][a-z0-9-]{0,63}$"))
}

pub fn not_like(pattern: &str) -> Mistake {
    let message = format!("String should match pattern '{pattern}'");
    ("string_pattern_mismatch", message)
}
