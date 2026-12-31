//! How much filament a spool has when it is full, and how much is left (ADR-0019).
//!
//! The Python server has the same in `services/grams.py`, for what the printers report. A change to
//! one is made in both.

use sqlx::SqliteConnection;

use crate::answers::Failure;
use crate::stock::Change;

/// What a spool holds if nothing says otherwise.
const USUAL_WEIGHT: i64 = 1000;
const HEAVIEST: i64 = 10_000;

/// A spool whose weight no tag gave gets the weight in which its catalog color is sold, if there
/// is only one, or else the usual one.
pub async fn give_weight(database: &mut SqliteConnection, spool: i64) -> Result<(), Failure> {
    let weights = sqlx::query_scalar!(
        "SELECT DISTINCT filament_weight FROM spool
         JOIN product ON product.id = spool.product_id
         JOIN catalog_size
             ON catalog_size.variant_uuid = coalesce(catalog_manual_uuid, catalog_auto_uuid)
         WHERE spool.id = ?",
        spool
    )
    .fetch_all(&mut *database)
    .await?;
    let weight = match weights[..] {
        [weight] => weight.round_ties_even() as i64,
        _ => USUAL_WEIGHT,
    };
    sqlx::query!(
        "UPDATE spool SET net_weight_g = ? WHERE id = ? AND net_weight_g IS NULL",
        weight,
        spool
    )
    .execute(database)
    .await?;
    Ok(())
}

/// A tag that says how much the spool holds was linked to it. If the spool is sealed, that much
/// is left.
pub async fn take_from_tag(
    database: &mut SqliteConnection,
    spool: i64,
    weight: i64,
) -> Result<(), Failure> {
    if weight == 0 {
        return Ok(());
    }
    sqlx::query!(
        "UPDATE spool SET net_weight_g = ?1,
             grams_left_g = CASE WHEN state = 'sealed' THEN ?1 ELSE grams_left_g END
         WHERE id = ?2",
        weight,
        spool
    )
    .execute(database)
    .await?;
    Ok(())
}

/// Set both figures by hand. How much is left may stay unknown.
pub async fn set(
    change: &mut Change,
    spool: i64,
    weight: Option<i64>,
    left: Option<i64>,
) -> Result<(), Failure> {
    let Some(weight) = weight.filter(|weight| (1..=HEAVIEST).contains(weight)) else {
        let problem = format!("Net weight must be 1 to {} g.", with_commas(HEAVIEST));
        return Err(Failure::InField("net_weight_g", problem));
    };
    if left.is_some_and(|left| !(0..=weight).contains(&left)) {
        let most = with_commas(weight);
        let problem = format!("Grams left must be 0 to the net weight, {most} g.");
        return Err(Failure::InField("grams_left_g", problem));
    }
    sqlx::query!(
        "UPDATE spool SET net_weight_g = ?, grams_left_g = ? WHERE id = ?",
        weight,
        left,
        spool
    )
    .execute(&mut **change)
    .await?;
    change.stock_changed();
    Ok(())
}

/// Work out what is left from the percentage that the AMS gave, if it gave one.
pub async fn set_from_percentage(change: &mut Change, spool: i64) -> Result<(), Failure> {
    let known = sqlx::query!(
        r#"SELECT net_weight_g AS "weight!", remaining_pct AS "percentage!" FROM spool
           WHERE id = ? AND net_weight_g IS NOT NULL AND remaining_pct IS NOT NULL"#,
        spool
    )
    .fetch_optional(&mut **change)
    .await?;
    let Some(known) = known else { return Ok(()) };
    let left = (known.weight * known.percentage) as f64 / 100.0;
    let left = left.round_ties_even() as i64;
    sqlx::query!(
        "UPDATE spool SET grams_left_g = ? WHERE id = ?",
        left,
        spool
    )
    .execute(&mut **change)
    .await?;
    change.stock_changed();
    Ok(())
}

/// `1,000`, for a number up to 10,000.
pub fn with_commas(number: i64) -> String {
    if number < 1000 {
        number.to_string()
    } else {
        format!("{},{:03}", number / 1000, number % 1000)
    }
}
