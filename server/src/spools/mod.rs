//! `GET /api/v1/spools`: the spools, newest first, a page at a time. One of them, with all there
//! is to know about it, is in `detail.rs`, and what people change by hand in `edit.rs`.

mod detail;
mod edit;
mod filter;
pub mod grams;
mod rows;

use axum::Json;
use axum::extract::{RawQuery, State};

use crate::answers::Failure;
use crate::app::App;
use crate::callers::Viewer;
use crate::pages::{Page, Wanted};
use crate::query::Query;
use filter::Filter;

pub use detail::get_spool;
pub use edit::{act, act_on_spool, add_spool, move_spools, update_spool};
pub use rows::{Spool, read};

/// `Viewer` comes first, so a caller who may not read isn't told what is wrong with the query.
pub async fn list_spools(
    _: Viewer,
    State(app): State<App>,
    RawQuery(query): RawQuery,
) -> Result<Json<Page<Spool>>, Failure> {
    let mut query = Query::parse(&query.unwrap_or_default());
    let filter = Filter::read(&mut query);
    let wanted = Wanted::read(&mut query);
    query.check()?;

    // One transaction, so both queries see the same spools.
    let mut database = app.database.connections().begin().await?;
    let matching = filter.matching(&mut database).await?;
    let on_page: Vec<i64> = matching
        .iter()
        .copied()
        // Neither is negative. A number too large for this computer's memory is past the end.
        .skip(usize::try_from(wanted.offset).unwrap_or(usize::MAX))
        .take(usize::try_from(wanted.limit).unwrap_or(usize::MAX))
        .collect();
    let items = read(&mut database, &on_page).await?;
    database.commit().await?;

    // A database can't have more spools than its IDs have numbers.
    let total = i64::try_from(matching.len()).unwrap_or(i64::MAX);
    Ok(Json(wanted.page(items, total)))
}
