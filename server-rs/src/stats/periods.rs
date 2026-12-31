//! The days, weeks or months of a range.

use std::collections::BTreeMap;

use jiff::ToSpan;
use jiff::civil::Date;
use serde::Serialize;

use super::Range;
use super::tally::{Tally, Use};
use crate::answers::Failure;
use crate::query::Query;

const DAY: &str = "day";
const WEEK: &str = "week";
const MONTH: &str = "month";

#[derive(Clone, Copy)]
pub enum Grouping {
    Day,
    /// From Monday.
    Week,
    Month,
}

impl Grouping {
    pub fn read(query: &mut Query) -> Self {
        match query.optional_choice("group", &[DAY, WEEK, MONTH]) {
            Some(DAY) => Self::Day,
            Some(WEEK) => Self::Week,
            _ => Self::Month,
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            Self::Day => DAY,
            Self::Week => WEEK,
            Self::Month => MONTH,
        }
    }

    /// The first day of the period that a day is in.
    fn start(self, day: Date) -> Result<Date, Failure> {
        match self {
            Self::Day => Ok(day),
            Self::Week => {
                let since_monday = day.weekday().to_monday_zero_offset();
                day.checked_sub(i64::from(since_monday).days())
                    .map_err(out_of_range)
            }
            Self::Month => Ok(day.first_of_month()),
        }
    }

    /// The first day of the period after the one that starts on this day.
    fn next(self, start: Date) -> Result<Date, Failure> {
        let length = match self {
            Self::Day => 1.day(),
            Self::Week => 1.week(),
            Self::Month => 1.month(),
        };
        start.checked_add(length).map_err(out_of_range)
    }
}

/// The first day of the month that is `months` before a day's.
pub fn first_of_month(day: Date, months: i64) -> Result<Date, Failure> {
    let first = day.first_of_month().checked_sub(months.months());
    // The Python server knows no year before 1.
    first
        .ok()
        .filter(|first| first.year() >= 1)
        .ok_or_else(|| Failure::broken("the first day", "it is before the year 1"))
}

fn out_of_range(error: jiff::Error) -> Failure {
    Failure::broken("a period", error)
}

#[derive(Serialize)]
pub struct Period {
    /// Its first day.
    start: Date,
    #[serde(flatten)]
    used: Use,
    spools_emptied: i64,
}

/// What was used and emptied in each period, by its first day.
pub struct Periods {
    found: BTreeMap<Date, (Tally, i64)>,
}

impl Periods {
    /// Every period from the one the range starts in to the one it ends in.
    pub fn new(range: &Range, grouping: Grouping) -> Result<Self, Failure> {
        let mut found = BTreeMap::new();
        let mut start = grouping.start(range.first)?;
        while start <= range.last {
            found.insert(start, (Tally::default(), 0));
            start = grouping.next(start)?;
        }
        Ok(Self { found })
    }

    pub fn used(&mut self, day: Date, amount: &Tally) {
        self.of(day).0.add(amount);
    }

    pub fn emptied(&mut self, day: Date) {
        self.of(day).1 += 1;
    }

    /// The period of a day in the range: the last that starts by then.
    fn of(&mut self, day: Date) -> &mut (Tally, i64) {
        let (_, period) = self
            .found
            .range_mut(..=day)
            .next_back()
            .expect("the first period starts by the range's first day");
        period
    }

    pub fn finish(self) -> Vec<Period> {
        self.found
            .into_iter()
            .map(|(start, (used, spools_emptied))| Period {
                start,
                used: used.shown(),
                spools_emptied,
            })
            .collect()
    }
}
