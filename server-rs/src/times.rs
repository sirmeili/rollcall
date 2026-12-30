//! Times, as the database stores them and as the API writes them.

use jiff::Timestamp;
use serde::ser::Error;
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

/// A time in UTC, to the microsecond. The database's columns have no time zone.
#[derive(Clone, Copy, Debug, PartialEq, PartialOrd, sqlx::Type)]
#[sqlx(transparent)]
pub struct Time(PrimitiveDateTime);

impl Time {
    pub fn now() -> Self {
        let now = OffsetDateTime::now_utc();
        Self(PrimitiveDateTime::new(now.date(), now.time()))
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
}

/// `2026-11-01T09:00:00Z`, or with six decimals unless they are all zero.
impl Serialize for Time {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        let whole_second = self.0.microsecond() == 0;
        let format = if whole_second {
            SHOWN_WHOLE_SECOND
        } else {
            SHOWN
        };
        let text = self.0.format(format).map_err(S::Error::custom)?;
        serializer.serialize_str(&text)
    }
}
