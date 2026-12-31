//! Grams of a spool set aside for a print request, so they aren't promised twice (ADR-0014).
//!
//! The Python server has the same in `services/holds.py`, for what the printers and the requests'
//! own routes change. A change to one is made in both.

use std::collections::HashMap;

use serde::Serialize;
use sqlx::SqliteConnection;

use crate::answers::Failure;
use crate::stock::Change;
use crate::times::Time;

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

/// Let go of what is held on a spool that isn't in stock any more. The holds are kept, with when
/// and why they ended.
pub async fn release_gone(change: &mut Change, spool: i64) -> Result<(), Failure> {
    let now = change.now.stored();
    sqlx::query!(
        "UPDATE spool_hold SET released_at = ?, release_reason = 'spool_gone'
         WHERE spool_id = ? AND released_at IS NULL",
        now,
        spool
    )
    .execute(&mut **change)
    .await?;
    Ok(())
}

/// Hold grams of a product for a holder: as many as its spools have. Returns how many more it
/// needs. Open spools go first, then the ones with the least left. More of a spool that the
/// holder already holds is added to that hold.
pub async fn place(
    database: &mut SqliteConnection,
    holder_type: &str,
    holder: i64,
    product: i64,
    grams: i64,
    now: Time,
) -> Result<i64, Failure> {
    let spools = sqlx::query!(
        r#"SELECT id AS "id!", grams_left_g - coalesce(
                      (SELECT sum(grams) FROM spool_hold
                       WHERE spool_id = spool.id AND released_at IS NULL), 0) AS "available!: i64"
           FROM spool
           WHERE product_id = ? AND state IN ('sealed', 'open') AND grams_left_g IS NOT NULL
           ORDER BY state <> 'open', grams_left_g, id"#,
        product
    )
    .fetch_all(&mut *database)
    .await?;
    let mut wanted = grams;
    for spool in spools {
        let grams = spool.available.clamp(0, wanted);
        if grams == 0 {
            continue;
        }
        add(database, holder_type, holder, spool.id, grams, now).await?;
        wanted -= grams;
    }
    Ok(wanted)
}

/// Hold grams of one spool for a holder. More of a spool that it already holds is added to that
/// hold. Whether the spool has them is for the caller to check.
pub async fn add(
    database: &mut SqliteConnection,
    holder_type: &str,
    holder: i64,
    spool: i64,
    grams: i64,
    now: Time,
) -> Result<(), Failure> {
    let added = sqlx::query!(
        "UPDATE spool_hold SET grams = grams + ?1 WHERE id =
             (SELECT max(id) FROM spool_hold WHERE spool_id = ?2 AND holder_type = ?3
              AND holder_id = ?4 AND released_at IS NULL)",
        grams,
        spool,
        holder_type,
        holder
    )
    .execute(&mut *database)
    .await?;
    if added.rows_affected() == 0 {
        let now = now.stored();
        sqlx::query!(
            "INSERT INTO spool_hold (spool_id, grams, holder_type, holder_id, created_at)
             VALUES (?, ?, ?, ?, ?)",
            spool,
            grams,
            holder_type,
            holder,
            now
        )
        .execute(database)
        .await?;
    }
    Ok(())
}

/// Add grams to a hold, or take off so many, which it has.
pub async fn add_to(change: &mut Change, hold: i64, grams: i64) -> Result<(), Failure> {
    sqlx::query!(
        "UPDATE spool_hold SET grams = grams + ? WHERE id = ?",
        grams,
        hold
    )
    .execute(&mut **change)
    .await?;
    change.stock_changed();
    Ok(())
}

/// What can still be held of one spool. The outer None: it isn't in stock. The inner one: nobody
/// knows how much is left, and nothing is held.
pub async fn available_on(
    database: &mut SqliteConnection,
    spool: i64,
) -> Result<Option<Option<i64>>, Failure> {
    let found = sqlx::query!(
        r#"SELECT grams_left_g AS left, coalesce((
                      SELECT sum(grams) FROM spool_hold
                      WHERE spool_id = spool.id AND released_at IS NULL), 0) AS "held!: i64"
           FROM spool WHERE id = ? AND state IN ('sealed', 'open')"#,
        spool
    )
    .fetch_optional(database)
    .await?;
    Ok(found.map(|spool| available(spool.left, spool.held)))
}

/// Grams that a holder holds of one spool, with the spool's product.
#[derive(Serialize)]
pub struct Held {
    pub id: i64,
    pub spool_id: i64,
    product_id: i64,
    product_name: String,
    pub grams: i64,
}

/// What a holder holds now, the oldest hold first.
pub async fn of_holder(
    database: &mut SqliteConnection,
    holder_type: &str,
    holder: i64,
) -> Result<Vec<Held>, Failure> {
    let holds = sqlx::query_as!(
        Held,
        r#"SELECT spool_hold.id AS "id!", spool_id, product_id, display_name AS product_name, grams
           FROM spool_hold
           JOIN spool ON spool.id = spool_id
           JOIN product ON product.id = product_id
           WHERE holder_type = ? AND holder_id = ? AND released_at IS NULL
           ORDER BY spool_hold.id"#,
        holder_type,
        holder
    )
    .fetch_all(database)
    .await?;
    Ok(holds)
}

/// Let go of all that a holder holds. Whether that was anything.
pub async fn release(
    change: &mut Change,
    holder_type: &str,
    holder: i64,
    reason: &str,
) -> Result<bool, Failure> {
    let now = change.now.stored();
    let released = sqlx::query!(
        "UPDATE spool_hold SET released_at = ?, release_reason = ?
         WHERE holder_type = ? AND holder_id = ? AND released_at IS NULL",
        now,
        reason,
        holder_type,
        holder
    )
    .execute(&mut **change)
    .await?;
    Ok(released.rows_affected() > 0)
}

/// Let go of one hold.
pub async fn release_one(change: &mut Change, hold: i64, reason: &str) -> Result<(), Failure> {
    let now = change.now.stored();
    sqlx::query!(
        "UPDATE spool_hold SET released_at = ?, release_reason = ? WHERE id = ?",
        now,
        reason,
        hold
    )
    .execute(&mut **change)
    .await?;
    Ok(())
}

/// How many grams each holder still needs to have what it wants: `wanted` is the holders with
/// that, in the order in which they are served. If more is held on a spool than is left, the
/// first ones get theirs, and the later ones are short. A spool whose grams nobody knows counts
/// as having none.
pub async fn short(
    database: &mut SqliteConnection,
    holder_type: &str,
    wanted: &[(i64, i64)],
) -> Result<HashMap<i64, i64>, Failure> {
    let rows = sqlx::query!(
        r#"SELECT spool_id, holder_id, sum(grams) AS "grams!: i64",
                  CASE WHEN state IN ('sealed', 'open') THEN coalesce(grams_left_g, 0) ELSE 0 END
                      AS "left!: i64"
           FROM spool_hold JOIN spool ON spool.id = spool_id
           WHERE released_at IS NULL AND holder_type = ? GROUP BY spool_id, holder_id"#,
        holder_type
    )
    .fetch_all(database)
    .await?;
    let mut left: HashMap<i64, i64> = rows.iter().map(|row| (row.spool_id, row.left)).collect();
    let mut short = HashMap::new();
    for (holder, wanted) in wanted {
        let mut has = 0;
        for hold in rows.iter().filter(|row| row.holder_id == *holder) {
            let left = left.entry(hold.spool_id).or_default();
            let gets = hold.grams.min(*left);
            *left -= gets;
            has += gets;
        }
        short.insert(*holder, (wanted - has).max(0));
    }
    Ok(short)
}
