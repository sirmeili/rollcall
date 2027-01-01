//! Possible duplicates: a scan made a product that may be one that somebody already put on the
//! shopping list from the catalog. A person says whether it is.

use axum::http::StatusCode;
use sqlx::SqliteConnection;

use super::arrivals;
use crate::answers::Failure;
use crate::callers::Caller;
use crate::colors::{Lab, difference};
use crate::products::links;
use crate::stock::Change;

/// A product that a scan made, by what its tag says.
pub struct Made<'a> {
    pub id: i64,
    pub material: &'a str,
    pub variant: &'a str,
    pub color_rgba: &'a str,
}

/// Look for products from the catalog that a new one may be the same as, if its tag doesn't say
/// which catalog color it is. They are of the filament lines that the tag's material is sold in,
/// and look alike: their ΔE is at most `cutoff`.
pub async fn detect(change: &mut Change, made: &Made<'_>, cutoff: f64) -> Result<(), Failure> {
    let tag_color = links::color_of_tag(change, made.material, made.variant).await?;
    let Some(color) = Lab::of(made.color_rgba).filter(|_| tag_color.is_none()) else {
        return Ok(());
    };
    let waiting = sqlx::query!(
        r#"WITH coded AS (
               SELECT variant_uuid, min(article_number) AS code FROM catalog_size
               WHERE article_number IS NOT NULL
               GROUP BY variant_uuid HAVING count(DISTINCT article_number) = 1
           )
           SELECT product.id AS "id!", color.color_hex
           FROM product JOIN catalog_variant AS color
               ON color.uuid = coalesce(catalog_manual_uuid, catalog_auto_uuid)
           WHERE product.from_catalog AND color.filament_uuid IN (
               SELECT sold.filament_uuid FROM bambu_color_code
               JOIN coded ON coded.code = bambu_color_code.bambu_code
               JOIN catalog_variant AS sold ON sold.uuid = coded.variant_uuid
               WHERE bambu_color_code.filament_id = ?
           )
           ORDER BY product.created_at, product.id"#,
        made.material
    )
    .fetch_all(&mut **change)
    .await?;
    let alike = waiting.iter().filter(|other| {
        Lab::of(&other.color_hex).is_some_and(|other| difference(color, other) <= cutoff)
    });
    let candidates: Vec<i64> = alike.map(|other| other.id).collect();
    if candidates.is_empty() {
        return Ok(());
    }
    let now = change.now.stored();
    let duplicate = sqlx::query_scalar!(
        r#"INSERT INTO possible_duplicate (product_id, state, created_at) VALUES (?, 'open', ?)
           RETURNING id AS "id!""#,
        made.id,
        now
    )
    .fetch_one(&mut **change)
    .await?;
    for candidate in candidates {
        sqlx::query!(
            "INSERT INTO possible_duplicate_candidate (duplicate_id, product_id) VALUES (?, ?)",
            duplicate,
            candidate
        )
        .execute(&mut **change)
        .await?;
    }
    Ok(())
}

struct Duplicate {
    /// The one that the scan made.
    product: i64,
    state: String,
}

async fn find(database: &mut SqliteConnection, id: i64) -> Result<Duplicate, Failure> {
    let found = sqlx::query_as!(
        Duplicate,
        "SELECT product_id AS product, state FROM possible_duplicate WHERE id = ?",
        id
    )
    .fetch_optional(database)
    .await?;
    found.ok_or(Failure::NotFound("no such possible duplicate"))
}

fn conflict(why: &'static str) -> Failure {
    Failure::Refused(StatusCode::CONFLICT, why)
}

fn decided() -> Failure {
    conflict("the possible duplicate was already decided")
}

async fn decide(change: &mut Change, id: i64, state: &str, caller: &Caller) -> Result<(), Failure> {
    let (user, token, now) = (caller.user_id(), caller.token_id(), change.now.stored());
    sqlx::query!(
        "UPDATE possible_duplicate
         SET state = ?, decided_by = ?, decided_by_token_id = ?, decided_at = ? WHERE id = ?",
        state,
        user,
        token,
        now,
        id
    )
    .execute(&mut **change)
    .await?;
    Ok(())
}

/// They are different products. Saying so twice changes nothing.
pub async fn keep_separate(change: &mut Change, id: i64, caller: &Caller) -> Result<(), Failure> {
    match find(change, id).await?.state.as_str() {
        "kept_separate" => Ok(()),
        "open" => decide(change, id, "kept_separate", caller).await,
        _ => Err(decided()),
    }
}

/// Ask again whether they are the same.
pub async fn bring_back(change: &mut Change, id: i64) -> Result<(), Failure> {
    if find(change, id).await?.state != "kept_separate" {
        return Err(decided());
    }
    sqlx::query!(
        "UPDATE possible_duplicate SET state = 'open', decided_by = NULL,
             decided_by_token_id = NULL, decided_at = NULL WHERE id = ?",
        id
    )
    .execute(&mut **change)
    .await?;
    Ok(())
}

/// They are the same: all that is known about the candidate goes to the product that the scan
/// made, and the candidate is deleted.
pub async fn same_product(
    change: &mut Change,
    id: i64,
    candidate: i64,
    caller: &Caller,
) -> Result<(), Failure> {
    let duplicate = find(change, id).await?;
    if duplicate.state != "open" {
        return Err(decided());
    }
    let is_candidate = sqlx::query_scalar!(
        "SELECT id FROM possible_duplicate_candidate WHERE duplicate_id = ? AND product_id = ?",
        id,
        candidate
    )
    .fetch_optional(&mut **change)
    .await?;
    if is_candidate.is_none() {
        return Err(conflict("that product is not one of its candidates"));
    }
    let spools = sqlx::query_scalar!("SELECT count(*) FROM spool WHERE product_id = ?", candidate)
        .fetch_one(&mut **change)
        .await?;
    if spools > 0 {
        return Err(conflict("that product has spools, so it cannot be merged"));
    }

    let scanned = duplicate.product;
    links::take_link(change, scanned, candidate).await?;
    sqlx::query!(
        "UPDATE product SET low_stock_threshold = max(low_stock_threshold,
             (SELECT low_stock_threshold FROM product WHERE id = ?)) WHERE id = ?",
        candidate,
        scanned
    )
    .execute(&mut **change)
    .await?;
    merge_items(change, scanned, candidate).await?;
    let spools = sqlx::query_scalar!(
        "SELECT id FROM spool WHERE product_id = ? ORDER BY id",
        scanned
    )
    .fetch_all(&mut **change)
    .await?;
    for spool in spools {
        arrivals::count_late(change, spool).await?;
    }
    move_reasons(change, scanned, candidate).await?;
    move_history(change, scanned, candidate).await?;
    drop_candidate(change, candidate, id).await?;
    decide(change, id, "same_product", caller).await?;
    record(change, scanned, caller).await?;
    sqlx::query!("DELETE FROM product WHERE id = ?", candidate)
        .execute(&mut **change)
        .await?;
    change.stock_changed();
    Ok(())
}

/// Two items on the list become one.
async fn merge_items(
    database: &mut SqliteConnection,
    scanned: i64,
    candidate: i64,
) -> Result<(), Failure> {
    let other = sqlx::query!(
        "SELECT on_order, chosen_size_g, dismissed_need FROM shopping_list_item
         WHERE product_id = ?",
        candidate
    )
    .fetch_optional(&mut *database)
    .await?;
    let Some(other) = other else { return Ok(()) };
    sqlx::query!(
        "INSERT INTO shopping_list_item (product_id, on_order) VALUES (?, 0)
         ON CONFLICT (product_id) DO NOTHING",
        scanned
    )
    .execute(&mut *database)
    .await?;
    // It stays hidden up to the higher of the two needs at which they were dismissed.
    sqlx::query!(
        "UPDATE shopping_list_item SET
             on_order = on_order + ?1,
             chosen_size_g = coalesce(chosen_size_g, ?2),
             dismissed_need = CASE WHEN ?3 IS NULL THEN dismissed_need
                                   ELSE max(coalesce(dismissed_need, 0), ?3) END
         WHERE product_id = ?4",
        other.on_order,
        other.chosen_size_g,
        other.dismissed_need,
        scanned
    )
    .execute(&mut *database)
    .await?;
    sqlx::query!(
        "DELETE FROM shopping_list_item WHERE product_id = ?",
        candidate
    )
    .execute(database)
    .await?;
    Ok(())
}

/// Why it is on the list.
async fn move_reasons(
    database: &mut SqliteConnection,
    scanned: i64,
    candidate: i64,
) -> Result<(), Failure> {
    sqlx::query!(
        "UPDATE shopping_hand_reason SET product_id = ? WHERE product_id = ?",
        scanned,
        candidate
    )
    .execute(&mut *database)
    .await?;
    sqlx::query!(
        "UPDATE shopping_suggestion SET product_id = ? WHERE product_id = ?",
        scanned,
        candidate
    )
    .execute(database)
    .await?;
    Ok(())
}

/// History is only ever added to, so the entries are copied, and the old ones go with their
/// product.
async fn move_history(
    database: &mut SqliteConnection,
    scanned: i64,
    candidate: i64,
) -> Result<(), Failure> {
    sqlx::query!(
        "INSERT INTO shopping_history
             (product_id, action, spools, size_g, on_order, user_id, machine_token_id, at)
         SELECT ?, action, spools, size_g, on_order, user_id, machine_token_id, at
         FROM shopping_history WHERE product_id = ? ORDER BY id",
        scanned,
        candidate
    )
    .execute(&mut *database)
    .await?;
    sqlx::query!(
        "DELETE FROM shopping_history WHERE product_id = ?",
        candidate
    )
    .execute(database)
    .await?;
    Ok(())
}

/// Other possible duplicates don't have the candidate any more either. One that has none left
/// goes, but `keep` stays, as the record of what was decided.
async fn drop_candidate(
    database: &mut SqliteConnection,
    candidate: i64,
    keep: i64,
) -> Result<(), Failure> {
    let left = sqlx::query_scalar!(
        "DELETE FROM possible_duplicate_candidate WHERE product_id = ? RETURNING duplicate_id",
        candidate
    )
    .fetch_all(&mut *database)
    .await?;
    for duplicate in left.into_iter().filter(|duplicate| *duplicate != keep) {
        sqlx::query!(
            "DELETE FROM possible_duplicate WHERE id = ?1 AND NOT EXISTS
                 (SELECT 1 FROM possible_duplicate_candidate WHERE duplicate_id = ?1)",
            duplicate
        )
        .execute(&mut *database)
        .await?;
    }
    Ok(())
}

/// Write in the product's history that another became one with it.
async fn record(change: &mut Change, product: i64, caller: &Caller) -> Result<(), Failure> {
    let (user, token, now) = (caller.user_id(), caller.token_id(), change.now.stored());
    sqlx::query!(
        "INSERT INTO shopping_history
             (product_id, action, on_order, user_id, machine_token_id, at)
         VALUES (?1, 'same_product',
                 coalesce((SELECT on_order FROM shopping_list_item WHERE product_id = ?1), 0),
                 ?2, ?3, ?4)",
        product,
        user,
        token,
        now
    )
    .execute(&mut **change)
    .await?;
    Ok(())
}
