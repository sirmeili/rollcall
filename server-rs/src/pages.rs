//! A list that is shown a page at a time.

use serde::Serialize;

use crate::query::Query;

const MOST_ON_A_PAGE: i64 = 200;
const USUALLY_ON_A_PAGE: i64 = 50;

#[derive(Serialize)]
pub struct Page<T> {
    pub items: Vec<T>,
    /// How many there are on all pages.
    pub total: i64,
    pub limit: i64,
    pub offset: i64,
}

/// Which page was asked for: at most `limit` items, after the first `offset`.
#[derive(Clone, Copy)]
pub struct Wanted {
    pub limit: i64,
    pub offset: i64,
}

impl Wanted {
    pub fn read(query: &mut Query) -> Self {
        Self {
            limit: query.number_between("limit", 1, MOST_ON_A_PAGE, USUALLY_ON_A_PAGE),
            offset: query.number_between("offset", 0, i64::MAX, 0),
        }
    }

    /// The page with these items, of a list of `total`.
    pub fn page<T>(self, items: Vec<T>, total: i64) -> Page<T> {
        Page {
            items,
            total,
            limit: self.limit,
            offset: self.offset,
        }
    }
}
