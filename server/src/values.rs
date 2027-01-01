//! More of what a body's field may hold (fields.rs): whole numbers, IDs, times and codes. Each is
//! read, and a mistake is told, as Python's Pydantic does it.

use jiff::civil::Date as Day;
use speedate::{
    Date, DateTime, DateTimeConfig, MicrosecondsPrecisionOverflowBehavior, ParseError, TimeConfig,
};
use strum::EnumMessage;
use uuid::Uuid;

use crate::dates::read_date;
use crate::fields::{Mistake, any_text, text};
use crate::json::Json;
use crate::numbers::whole_number;
use crate::spaces::without_spaces;
use crate::times::Given;

const NOT_WHOLE: &str = "Input should be a valid integer";
const NOT_A_TIME: &str = "Input should be a valid datetime";
const NOT_A_NUMBER: &str = "NaN values not permitted";

/// The highest price: 100,000 of a currency that has cents.
const HIGHEST_PRICE: i64 = 10_000_000;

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

/// A price in the currency's smallest unit. Only a whole number: a text or a point could mean
/// the whole currency.
pub fn price(value: Json) -> Result<i64, Mistake> {
    let whole = match value {
        Json::Number(number) if !number.contains(['.', 'e', 'E']) => whole_number(&number),
        _ => None,
    };
    let whole = whole.ok_or_else(|| ("int_type", NOT_WHOLE.to_owned()))?;
    within(whole, 0, HIGHEST_PRICE)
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

/// A text of so many hexadecimal digits, in upper case.
pub fn hex_digits(count: usize) -> impl Fn(Json) -> Result<String, Mistake> {
    move |value| {
        let text = any_text(value)?;
        if text.len() == count && text.bytes().all(|digit| digit.is_ascii_hexdigit()) {
            return Ok(text.to_uppercase());
        }
        Err(not_like(&format!("^[0-9A-Fa-f]{{{count}}}$")))
    }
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

/// A text of at most so many characters, without the spaces around it. None if nothing is left.
pub fn note(most: usize) -> impl FnOnce(Json) -> Result<Option<String>, Mistake> {
    move |value| {
        let text = text(0, most)(value)?;
        let text = without_spaces(&text);
        Ok((!text.is_empty()).then(|| text.to_owned()))
    }
}

pub fn uuid(value: Json) -> Result<Uuid, Mistake> {
    match value {
        Json::Text(text) => read_uuid(&text),
        Json::BrokenText => Err(broken_text()),
        _ => {
            let message = "UUID input should be a string, bytes or UUID object";
            Err(("uuid_type", message.to_owned()))
        }
    }
}

/// Also how an ID in a path is read.
pub fn read_uuid(text: &str) -> Result<Uuid, Mistake> {
    Uuid::parse_str(text).map_err(|error| {
        let message = format!("Input should be a valid UUID, {error}");
        ("uuid_parsing", message)
    })
}

/// A date and time with its time zone, such as `2026-11-01T10:00:00+01:00`, or the seconds or
/// milliseconds from 1970.
pub fn time(value: Json) -> Result<Given, Mistake> {
    let found = match value {
        Json::Text(text) => match read_time(&text) {
            Ok(time) => time,
            Err(_) => return Err(not_a_time(&text)),
        },
        Json::Number(number) => time_of_number(&number)?,
        Json::BrokenText => return Err(broken_text()),
        _ => return Err(("datetime_type", NOT_A_TIME.to_owned())),
    };
    if found.date.year == 0 {
        return Err(bad_time("year 0 is out of range"));
    }
    if found.time.tz_offset.is_none() {
        return Err(no_time_zone());
    }
    // Near the first or the last year, it can be in no year at all in UTC.
    Given::read(&found).ok_or_else(|| bad_time("it is out of range"))
}

/// A day such as `2026-11-01`, or anything else that `read_date` reads.
pub fn date(value: Json) -> Result<Day, Mistake> {
    let not_a_date = |why: &str| {
        let message = format!("Input should be a valid date or datetime, {why}");
        ("date_from_datetime_parsing", message)
    };
    match value {
        Json::Text(text) => read_date(&text).map_err(|mistake| (mistake.kind, mistake.message)),
        Json::Number(number) => {
            let number: f64 = number.parse().unwrap_or(f64::NAN);
            if number.is_nan() {
                return Err(not_a_date(NOT_A_NUMBER));
            }
            read_date(&format!("{number:.6}")).map_err(|mistake| {
                if mistake.kind == "date_from_datetime_inexact" {
                    (mistake.kind, mistake.message)
                } else {
                    not_a_date(outside_the_years(number))
                }
            })
        }
        Json::BrokenText => Err(broken_text()),
        _ => Err(("date_type", "Input should be a valid date".to_owned())),
    }
}

/// What is wrong with a text that is no date and time: that it is only a date, or else why it
/// isn't even that.
fn not_a_time(text: &str) -> Mistake {
    match Date::parse_str(text) {
        Ok(_) => no_time_zone(),
        Err(error) => {
            let why = error.get_documentation().unwrap_or_default();
            let message = format!("{NOT_A_TIME} or date, {why}");
            ("datetime_from_date_parsing", message)
        }
    }
}

fn no_time_zone() -> Mistake {
    let message = "Input should have timezone info".to_owned();
    ("timezone_aware", message)
}

fn time_of_number(number: &str) -> Result<DateTime, Mistake> {
    let number: f64 = number.parse().unwrap_or(f64::NAN);
    if number.is_nan() {
        return Err(bad_time(NOT_A_NUMBER));
    }
    // A text of a number means the same, to the microsecond.
    read_time(&format!("{number:.6}")).map_err(|_| bad_time(outside_the_years(number)))
}

fn outside_the_years(number: f64) -> &'static str {
    if number > 0.0 {
        "dates after 9999 are not supported as unix timestamps"
    } else {
        "dates before 0000 are not supported as unix timestamps"
    }
}

fn bad_time(why: &str) -> Mistake {
    ("datetime_parsing", format!("{NOT_A_TIME}, {why}"))
}

fn read_time(text: &str) -> Result<DateTime, ParseError> {
    // What is smaller than a microsecond is left out. A number has no time zone: it is in UTC.
    let times = TimeConfig::builder()
        .microseconds_precision_overflow_behavior(MicrosecondsPrecisionOverflowBehavior::Truncate)
        .unix_timestamp_offset(Some(0))
        .build();
    let config = DateTimeConfig::builder().time_config(times).build();
    DateTime::parse_str_with_config(text, &config)
}

#[cfg(test)]
mod tests {
    use rstest::rstest;

    use super::*;

    fn number_as(written: &str) -> Json {
        Json::Number(written.to_owned())
    }

    // What Pydantic answers to the same values.
    const NOT_FINITE: &str = "Input should be a finite number";
    const TOO_LARGE: &str = "Unable to parse input string as an integer, exceeded maximum size";

    #[rstest]
    #[case(Json::Flag(true), Ok(1))]
    #[case(number_as("3.0"), Ok(3))]
    #[case(number_as("1e3"), Ok(1000))]
    #[case(Json::Text(" 7 ".to_owned()), Ok(7))]
    #[case(Json::Text("7.0".to_owned()), Ok(7))]
    #[case(
        number_as("3.5"),
        Err("Input should be a valid integer, got a number with a fractional part")
    )]
    #[case(number_as("1e30"), Err(TOO_LARGE))]
    #[case(number_as("-1e30"), Err(TOO_LARGE))]
    #[case(number_as("NaN"), Err(NOT_FINITE))]
    #[case(number_as("Infinity"), Err(NOT_FINITE))]
    #[case(
        Json::Text("x".to_owned()),
        Err("Input should be a valid integer, unable to parse string as an integer")
    )]
    #[case(Json::Null, Err("Input should be a valid integer"))]
    fn a_number_is_read_as_pydantic_does(#[case] value: Json, #[case] expected: Result<i64, &str>) {
        let read = number(value).map_err(|(_, message)| message);
        assert_eq!(read, expected.map_err(str::to_owned));
    }

    #[rstest]
    #[case(number_as("1793523600"), "2026-11-01T09:00:00Z")]
    #[case(number_as("1793523600000"), "2026-11-01T09:00:00Z")]
    #[case(number_as("-62167219200"), "1968-01-12T11:19:40.800000Z")]
    fn a_time_can_be_a_number(#[case] value: Json, #[case] expected: &str) {
        assert_eq!(time(value).unwrap().time.shown(), expected);
    }

    #[rstest]
    #[case(number_as("NaN"), "NaN values not permitted")]
    #[case(
        number_as("1e300"),
        "dates after 9999 are not supported as unix timestamps"
    )]
    #[case(
        number_as("Infinity"),
        "dates after 9999 are not supported as unix timestamps"
    )]
    #[case(
        number_as("-1e300"),
        "dates before 0000 are not supported as unix timestamps"
    )]
    #[case(
        number_as("-Infinity"),
        "dates before 0000 are not supported as unix timestamps"
    )]
    #[case(Json::Text("0000-01-01T00:00:00Z".to_owned()), "year 0 is out of range")]
    fn a_time_that_can_t_be_is_refused_as_pydantic_does(#[case] value: Json, #[case] why: &str) {
        let (kind, message) = time(value).unwrap_err();
        assert_eq!(kind, "datetime_parsing");
        assert_eq!(message, format!("Input should be a valid datetime, {why}"));
    }

    #[test]
    fn half_a_character_is_no_value() {
        let mistake = any_text(Json::BrokenText).unwrap_err();
        assert_eq!(number(Json::BrokenText).unwrap_err(), mistake);
        assert_eq!(uuid(Json::BrokenText).unwrap_err(), mistake);
        assert_eq!(time(Json::BrokenText).unwrap_err(), mistake);
    }
}
