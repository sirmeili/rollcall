//! Calendar days, which depend on the time zone.

use jiff::civil::Date;
use jiff::tz::TimeZone;
use speedate::{
    Date as GivenDate, DateTime, DateTimeConfig, MicrosecondsPrecisionOverflowBehavior, Time,
    TimeConfig,
};
use sqlx::SqliteConnection;
use strum::EnumMessage;

use crate::answers::Failure;
use crate::settings::Settings;
use crate::times::Time as Moment;

/// When the time zone has been cleared in the app.
const DEFAULT_TIME_ZONE: &str = "UTC";

/// The time zone whose days count: the one saved in the app, or else the setting.
pub async fn time_zone(
    database: &mut SqliteConnection,
    settings: &Settings,
) -> Result<TimeZone, Failure> {
    let saved = sqlx::query_scalar!("SELECT value FROM setting WHERE key = 'tz'")
        .fetch_optional(database)
        .await?;
    let name = match saved.as_deref() {
        None => &settings.time_zone,
        Some("") => DEFAULT_TIME_ZONE,
        Some(name) => name,
    };
    TimeZone::get(name).map_err(|error| Failure::broken("the time zone", error))
}

/// The day it is there at that moment.
pub fn day_at(moment: Moment, zone: &TimeZone) -> Date {
    moment.moment().to_zoned_datetime(zone.clone()).date()
}

/// When a day starts there.
pub fn start_of(day: Date, zone: &TimeZone) -> Result<Moment, Failure> {
    let start = day
        .to_zoned_datetime(zone.clone())
        .map_err(|error| Failure::broken("the start of a day", error))?;
    Moment::at(start.timestamp())
}

/// How many days `later` is after `earlier`. Negative if it is before.
pub fn days_between(earlier: Date, later: Date) -> i64 {
    // Both are midnights without a time zone, so they are whole days apart.
    earlier.duration_until(later).as_hours() / 24
}

/// What is wrong with a date, as Pydantic says it.
pub struct Mistake {
    pub kind: &'static str,
    pub message: String,
}

/// The day a text gives, in each of the ways Python's Pydantic reads one: `2026-11-01`, that with
/// a time of midnight, or the seconds or milliseconds from 1970 to midnight.
pub fn read_date(text: &str) -> Result<Date, Mistake> {
    let found = match GivenDate::parse_str(text) {
        Ok(date) => date,
        Err(_) => day_of_midnight(text)?,
    };
    if found.year == 0 {
        let message =
            "Input should be a valid date in the format YYYY-MM-DD, year 0 is out of range";
        return Err(Mistake {
            kind: "date_parsing",
            message: message.to_owned(),
        });
    }
    match (
        i16::try_from(found.year),
        i8::try_from(found.month),
        i8::try_from(found.day),
    ) {
        (Ok(year), Ok(month), Ok(day)) => Date::new(year, month, day).map_err(not_a_date),
        _ => Err(not_a_date("it is out of range")),
    }
}

fn day_of_midnight(text: &str) -> Result<GivenDate, Mistake> {
    // Pydantic leaves out what is smaller than a microsecond.
    let truncate = MicrosecondsPrecisionOverflowBehavior::Truncate;
    let times = TimeConfig::builder()
        .microseconds_precision_overflow_behavior(truncate)
        .build();
    let config = DateTimeConfig::builder().time_config(times).build();
    let found = DateTime::parse_str_with_config(text, &config)
        .map_err(|error| not_a_date(error.get_documentation().unwrap_or_default()))?;
    let Time {
        hour: 0,
        minute: 0,
        second: 0,
        microsecond: 0,
        ..
    } = found.time
    else {
        let message = "Datetimes provided to dates should have zero time - e.g. be exact dates";
        return Err(Mistake {
            kind: "date_from_datetime_inexact",
            message: message.to_owned(),
        });
    };
    Ok(found.date)
}

fn not_a_date(reason: impl std::fmt::Display) -> Mistake {
    Mistake {
        kind: "date_from_datetime_parsing",
        message: format!("Input should be a valid date or datetime, {reason}"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// What Pydantic answers to each, from tests/stats.rs and a comparison of 6,800 texts.
    #[test]
    fn a_day_is_read_as_pydantic_reads_it() {
        for (text, day) in [
            ("2024-02-29", "2024-02-29"),
            ("2026-01-01_00:00", "2026-01-01"),
            ("2026-01-01T00:00+14:00", "2026-01-01"),
            // Smaller than a microsecond.
            ("2026-01-01T00:00:00.0000001", "2026-01-01"),
            ("-86400", "1969-12-31"),
            ("0001-01-01", "0001-01-01"),
        ] {
            let read = read_date(text).map_err(|mistake| mistake.message);
            assert_eq!(
                read.map(|day| day.to_string()),
                Ok(day.to_owned()),
                "{text}"
            );
        }
        for (text, kind) in [
            ("2023-02-29", "date_from_datetime_parsing"),
            (" 2026-01-01", "date_from_datetime_parsing"),
            ("2026-01-01T00:00:00.000001", "date_from_datetime_inexact"),
            ("0000-01-01", "date_parsing"),
        ] {
            let mistake = read_date(text).map_err(|mistake| mistake.kind);
            assert_eq!(mistake, Err(kind), "{text}");
        }
    }
}
