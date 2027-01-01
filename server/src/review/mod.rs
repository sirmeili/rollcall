//! `GET /api/v1/review`: what a person should look at. What they can do about it is in `resolve.rs`.

pub mod resolve;

use axum::Json;
use axum::extract::State;
use serde::Serialize;
use sqlx::SqliteConnection;

use crate::answers::Failure;
use crate::app::App;
use crate::callers::Viewer;
use crate::events::{self, Event};
use crate::products::{self, Product};
use crate::spools::{self, Spool};
use crate::tags::{Decoded, decoded};
use crate::times::Time;

#[derive(Serialize)]
pub struct Review {
    flagged_events: Vec<Event>,
    unidentified_tags: Vec<UnidentifiedTag>,
    /// Open spools that the AMS says are empty.
    likely_empty: Vec<Spool>,
    possible_duplicates: Vec<PossibleDuplicate>,
}

/// A tag that was scanned and belongs to no spool.
#[derive(Serialize)]
struct UnidentifiedTag {
    uid: String,
    first_seen_at: Time,
    readable: bool,
    decoded: Option<Decoded>,
}

/// A product made by a scan that may be one that was already there.
#[derive(Serialize)]
struct PossibleDuplicate {
    id: i64,
    product: Product,
    /// What it may be the same as, oldest first.
    candidates: Vec<Product>,
    created_at: Time,
}

pub async fn get_review(_: Viewer, State(app): State<App>) -> Result<Json<Review>, Failure> {
    // One transaction, so every query sees the same stock.
    let mut database = app.database.connections().begin().await?;
    let review = Review {
        flagged_events: events::to_review(&mut database).await?,
        unidentified_tags: unidentified_tags(&mut database).await?,
        likely_empty: likely_empty(&mut database).await?,
        possible_duplicates: possible_duplicates(&mut database).await?,
    };
    database.commit().await?;
    Ok(Json(review))
}

/// Newest first, without those that were dismissed.
async fn unidentified_tags(
    database: &mut SqliteConnection,
) -> Result<Vec<UnidentifiedTag>, Failure> {
    let rows = sqlx::query!(
        r#"SELECT uid, first_seen_at AS "first_seen_at: Time",
                  decoded_json AS "decoded_json: String"
           FROM tag WHERE spool_id IS NULL AND dismissed_at IS NULL
           ORDER BY first_seen_at DESC, id"#
    )
    .fetch_all(database)
    .await?;
    let tags = rows.into_iter().map(|row| {
        let decoded = decoded(row.decoded_json.as_deref())?;
        Ok(UnidentifiedTag {
            uid: row.uid,
            first_seen_at: row.first_seen_at,
            readable: decoded.is_some(),
            decoded,
        })
    });
    tags.collect()
}

/// The one opened first comes first. Not those where a person said that it isn't empty.
async fn likely_empty(database: &mut SqliteConnection) -> Result<Vec<Spool>, Failure> {
    let ids = sqlx::query_scalar!(
        r#"SELECT id AS "id!" FROM spool
           WHERE state = 'open' AND remaining_pct = 0 AND likely_empty_dismissed_at IS NULL
           ORDER BY opened_at, id"#
    )
    .fetch_all(&mut *database)
    .await?;
    spools::read(database, &ids).await
}

/// Those that nobody has decided about, newest first.
async fn possible_duplicates(
    database: &mut SqliteConnection,
) -> Result<Vec<PossibleDuplicate>, Failure> {
    let rows = sqlx::query!(
        r#"SELECT id AS "id!", product_id, created_at AS "created_at: Time"
           FROM possible_duplicate WHERE state = 'open' ORDER BY created_at DESC, id DESC"#
    )
    .fetch_all(&mut *database)
    .await?;
    let mut duplicates = Vec::new();
    // There are rarely more than a few, so each one's products are read by themselves.
    for row in rows {
        let candidates = sqlx::query_scalar!(
            "SELECT product.id
             FROM possible_duplicate_candidate JOIN product ON product.id = product_id
             WHERE duplicate_id = ? ORDER BY product.created_at, product.id",
            row.id
        )
        .fetch_all(&mut *database)
        .await?;
        let product = products::read(database, &[row.product_id]).await?.pop();
        duplicates.push(PossibleDuplicate {
            id: row.id,
            product: product.ok_or_else(|| Failure::broken("a duplicate", "it has no product"))?,
            candidates: products::read(database, &candidates).await?,
            created_at: row.created_at,
        });
    }
    Ok(duplicates)
}
