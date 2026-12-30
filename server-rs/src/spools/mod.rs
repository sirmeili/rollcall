//! `GET /api/v1/spools`: the spools, newest first, a page at a time.

mod filter;
mod rows;

use axum::Json;
use axum::extract::{RawQuery, State};
use serde::Serialize;

use crate::answers::Failure;
use crate::app::App;
use crate::callers::Viewer;
use crate::query::Query;
use filter::Filter;
use rows::Spool;

const MOST_ON_A_PAGE: i64 = 200;
const USUALLY_ON_A_PAGE: i64 = 50;

#[derive(Serialize)]
pub struct Page {
    items: Vec<Spool>,
    /// How many there are on all pages.
    total: usize,
    limit: i64,
    offset: i64,
}

/// `Viewer` comes first, so a caller who may not read isn't told what is wrong with the query.
pub async fn list_spools(
    _: Viewer,
    State(app): State<App>,
    RawQuery(query): RawQuery,
) -> Result<Json<Page>, Failure> {
    let mut query = Query::parse(&query.unwrap_or_default());
    let filter = Filter::read(&mut query);
    let limit = query.number_between("limit", 1, MOST_ON_A_PAGE, USUALLY_ON_A_PAGE);
    let offset = query.number_between("offset", 0, i64::MAX, 0);
    let problems = query.problems();
    if !problems.is_empty() {
        return Err(Failure::Invalid(problems));
    }

    // One transaction, so both queries see the same spools.
    let mut database = app.database.connections()?.begin().await?;
    let matching = filter.matching(&mut database).await?;
    let on_page: Vec<i64> = matching
        .iter()
        .copied()
        // Neither is negative. A number too large for this computer's memory is past the end.
        .skip(usize::try_from(offset).unwrap_or(usize::MAX))
        .take(usize::try_from(limit).unwrap_or(usize::MAX))
        .collect();
    let items = rows::read(&mut database, &on_page).await?;
    database.commit().await?;

    Ok(Json(Page {
        items,
        total: matching.len(),
        limit,
        offset,
    }))
}
