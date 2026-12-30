//! Grams of a spool set aside for a print request, so they aren't promised twice (ADR-0014).

use std::collections::HashMap;

use sqlx::SqliteConnection;

use crate::answers::Failure;

/// Grams held on a spool now. What holds them is known only by its kind and ID: the module it
/// belongs to knows the rest.
pub struct Hold {
    pub id: i64,
    pub grams: i64,
    pub holder_type: String,
    pub holder_id: i64,
}

/// What holds a spool now, the oldest hold first.
pub async fn on_spool(database: &mut SqliteConnection, spool: i64) -> Result<Vec<Hold>, Failure> {
    let holds = sqlx::query_as!(
        Hold,
        r#"SELECT id AS "id!", grams, holder_type, holder_id
           FROM spool_hold WHERE spool_id = ? AND released_at IS NULL ORDER BY id"#,
        spool
    )
    .fetch_all(database)
    .await?;
    Ok(holds)
}

/// The grams held on each spool now. A spool with none isn't there.
pub async fn grams_by_spool(database: &mut SqliteConnection) -> Result<HashMap<i64, i64>, Failure> {
    let rows = sqlx::query!(
        r#"SELECT spool_id, sum(grams) AS "grams!: i64"
           FROM spool_hold WHERE released_at IS NULL GROUP BY spool_id"#
    )
    .fetch_all(database)
    .await?;
    Ok(rows
        .into_iter()
        .map(|row| (row.spool_id, row.grams))
        .collect())
}

/// The grams left that can be used: none on a spool that is empty, or in an unknown state. None
/// if nobody knows how much is left.
pub fn grams_in_stock(state: &str, grams_left: Option<i64>) -> Option<i64> {
    if is_in_stock(state) {
        grams_left
    } else {
        Some(0)
    }
}

pub fn is_in_stock(state: &str) -> bool {
    matches!(state, "sealed" | "open")
}

/// What isn't held of the grams left. If those aren't known, it is only known that a spool with
/// something held has none to promise.
pub fn available(left: Option<i64>, held: i64) -> Option<i64> {
    match left {
        Some(left) => Some((left - held).max(0)),
        None if held > 0 => Some(0),
        None => None,
    }
}
