//! Times, as the database stores them and as the API writes them.

use jiff::Timestamp;
use serde::{Serialize, Serializer};
use time::format_description::BorrowedFormatItem;
use time::macros::format_description;
use time::{Duration, OffsetDateTime, PrimitiveDateTime};

use crate::answers::Failure;

const STORED: &[BorrowedFormatItem<'_>] =
    format_description!("[year]-[month]-[day] [hour]:[minute]:[second].[subsecond digits:6]");
const SHOWN: &[BorrowedFormatItem<'_>] =
    format_description!("[year]-[month]-[day]T[hour]:[minute]:[second].[subsecond digits:6]Z");
const SHOWN_WHOLE_SECOND: &[BorrowedFormatItem<'_>] =
    format_description!("[year]-[month]-[day]T[hour]:[minute]:[second]Z");
const IN_A_COOKIE: &[BorrowedFormatItem<'_>] = format_description!(
    "[weekday repr:short], [day] [month repr:short] [year] [hour]:[minute]:[second] GMT"
);

/// A time in UTC, to the microsecond. The database's columns have no time zone.
#[derive(Clone, Copy, Debug, PartialEq, PartialOrd, sqlx::Type)]
#[sqlx(transparent)]
pub struct Time(PrimitiveDateTime);

impl Time {
    /// `time` must be in UTC. What is less than a microsecond is left out.
    pub fn of(time: OffsetDateTime) -> Self {
        let microsecond = Duration::microseconds(time.microsecond().into());
        let time = time.truncate_to_second() + microsecond;
        Self(PrimitiveDateTime::new(time.date(), time.time()))
    }

    pub fn at(moment: Timestamp) -> Result<Self, Failure> {
        let time = OffsetDateTime::from_unix_timestamp_nanos(moment.as_nanosecond())
            .map_err(|error| Failure::broken("a time", error))?;
        Ok(Self(PrimitiveDateTime::new(time.date(), time.time())))
    }

    pub fn plus_days(self, days: i64) -> Self {
        Self(self.0 + Duration::days(days))
    }

    /// How long ago `earlier` was. Negative if it is later.
    pub fn since(self, earlier: Self) -> Duration {
        self.0 - earlier.0
    }

    /// The same moment, for finding the day it is in some time zone (`dates.rs`).
    pub fn moment(self) -> Timestamp {
        Timestamp::from_nanosecond(self.0.assume_utc().unix_timestamp_nanos())
            .expect("the database's times are in the years 1 to 9999")
    }

    /// The text to store. Always with six decimals, as the Python server writes it: SQLite
    /// compares times as text, so they must all have one form.
    pub fn stored(self) -> String {
        self.0
            .format(STORED)
            .expect("a date with a time has every part of the format")
    }

    /// `2026-11-01T09:00:00Z`, or with six decimals unless they are all zero.
    pub fn shown(self) -> String {
        let format = if self.0.microsecond() == 0 {
            SHOWN_WHOLE_SECOND
        } else {
            SHOWN
        };
        self.0
            .format(format)
            .expect("a date with a time has every part of the format")
    }

    /// The text for when a cookie ends, such as `Sun, 01 Nov 2026 09:00:00 GMT`.
    pub fn in_a_cookie(self) -> String {
        self.0
            .format(IN_A_COOKIE)
            .expect("a date with a time has every part of the format")
    }
}

impl Serialize for Time {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_str(&self.shown())
    }
}
