//! `GET /api/v1/stats`: the grams used, what they cost and the spools emptied over a range of
//! days; whose use it was and of what; and how long spools stay open.
//!
//! Nothing here is stored. It is worked out each time from the print jobs, the spools and their
//! events, so undoing an event undoes what it did to the stats.

mod by_person;
mod by_product;
mod grams_used;
mod job_costs;
mod open_spools;
mod periods;
mod tally;

use axum::Json;
use axum::extract::{RawQuery, State};
use jiff::civil::Date;
use jiff::tz::TimeZone;
use serde::Serialize;

use crate::answers::Failure;
use crate::app::App;
use crate::callers::Viewer;
use crate::dates::{day_at, days_between, start_of, time_zone};
use crate::query::Query;
use crate::times::Time;
use by_person::PersonsUse;
use by_product::{GroupsUse, ProductsUse};
pub use job_costs::job_costs;
use open_spools::{OpenDuration, OpenNow};
use periods::{Grouping, Period};
use tally::Use;
pub use tally::{Cost, Tally, rounded};

/// Ten years, so that a period a day is a few thousand of them.
const MOST_DAYS: i64 = 3660;

/// A product, as briefly as the stats name it.
#[derive(Clone, Serialize)]
struct Product {
    id: i64,
    display_name: String,
    color_rgba: String,
}

#[derive(Serialize)]
pub struct Stats {
    from: Date,
    to: Date,
    group: &'static str,
    #[serde(flatten)]
    used: Use,
    spools_emptied: i64,
    /// Every period in the range, oldest first.
    periods: Vec<Period>,
    /// These four have the most used first.
    by_product: Vec<ProductsUse>,
    by_line: Vec<GroupsUse>,
    by_material: Vec<GroupsUse>,
    by_person: Vec<PersonsUse>,
    open_durations: Vec<OpenDuration>,
    /// Whatever the range is.
    open_now: Vec<OpenNow>,
}

/// The days that the stats cover, both included.
struct Range {
    first: Date,
    last: Date,
    zone: TimeZone,
}

impl Range {
    /// The first moment of the range, and the first after it.
    fn bounds(&self) -> Result<(Time, Time), Failure> {
        let after = self
            .last
            .tomorrow()
            .map_err(|error| Failure::broken("the day after the range", error))?;
        Ok((
            start_of(self.first, &self.zone)?,
            start_of(after, &self.zone)?,
        ))
    }

    /// The day it is at that moment, if that is in the range.
    fn day(&self, moment: Time) -> Option<Date> {
        let day = day_at(moment, &self.zone);
        (self.first <= day && day <= self.last).then_some(day)
    }
}

pub async fn get_stats(
    _: Viewer,
    State(app): State<App>,
    RawQuery(query): RawQuery,
) -> Result<Json<Stats>, Failure> {
    let mut query = Query::parse(&query.unwrap_or_default());
    let from = query.date("from");
    let to = query.date("to");
    let grouping = Grouping::read(&mut query);
    query.check()?;

    // One transaction, so every query sees the same spools and jobs.
    let mut database = app.database.connections().begin().await?;
    let zone = time_zone(&mut database, &app.settings).await?;
    let today = day_at(app.now(), &zone);
    let last = to.unwrap_or(today);
    // Without a first day, the range is 12 months, of which the last is not over.
    let first = match from {
        Some(first) => first,
        None => periods::first_of_month(last, 11)?,
    };
    check(first, last)?;
    let range = Range { first, last, zone };

    let (start, end) = range.bounds()?;
    let used = grams_used::read(&mut database, start, end).await?;
    let mut total = Tally::default();
    let mut periods = periods::Periods::new(&range, grouping)?;
    let mut by_product = by_product::ByProduct::default();
    let mut by_person = by_person::ByPerson::default();
    // Reading takes in all the jobs of each spool, and only those in the range count here.
    for part in &used.parts {
        let Some(day) = range.day(part.at) else {
            continue;
        };
        let spool = &used.spools[&part.spool];
        let amount = spool.amount(part.grams);
        total.add(&amount);
        periods.used(day, &amount);
        by_product.used(spool, &amount);
        by_person.used(part.job, &amount);
    }
    let emptied: Vec<_> = used
        .spools
        .values()
        .filter(|spool| spool.emptied_in(start, end))
        .collect();
    for day in emptied
        .iter()
        .filter_map(|spool| range.day(spool.emptied_at?))
    {
        periods.emptied(day);
    }

    let by_product = by_product.finish(&mut database).await?;
    let stats = Stats {
        from: first,
        to: last,
        group: grouping.name(),
        used: total.shown(),
        spools_emptied: i64::try_from(emptied.len()).unwrap_or(i64::MAX),
        periods: periods.finish(),
        by_product: by_product.products,
        by_line: by_product.lines,
        by_material: by_product.materials,
        by_person: by_person.finish(&mut database).await?,
        open_durations: open_spools::durations(&emptied, &range.zone),
        open_now: open_spools::open_now(&mut database, today, &range.zone).await?,
    };
    database.commit().await?;
    Ok(Json(stats))
}

fn check(first: Date, last: Date) -> Result<(), Failure> {
    let problem = if first > last {
        "The first day must not be after the last."
    } else if days_between(first, last) > MOST_DAYS {
        "The range can be at most 10 years."
    } else {
        return Ok(());
    };
    let mut query = Query::parse("");
    query.problem("from", "value_error", problem.to_owned());
    query.check()
}
