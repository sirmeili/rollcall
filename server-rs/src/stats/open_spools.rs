//! How long spools stay open, in days there.

use std::collections::BTreeMap;

use jiff::civil::Date;
use jiff::tz::TimeZone;
use serde::Serialize;
use sqlx::SqliteConnection;

use super::Product;
use super::grams_used::Spool;
use crate::answers::Failure;
use crate::dates::{day_at, days_between};
use crate::times::Time;

/// For a product, how long its spools were open that went empty in the range.
#[derive(Serialize)]
pub struct OpenDuration {
    product: Product,
    median_days: f64,
    /// How many spools that is the median of.
    spools: usize,
}

#[derive(Serialize)]
pub struct OpenNow {
    spool_id: i64,
    product: Product,
    location: Option<String>,
    opened_at: Time,
    days_open: i64,
}

/// By the product's name.
pub fn durations(emptied: &[&Spool], zone: &TimeZone) -> Vec<OpenDuration> {
    let mut by_product: BTreeMap<(&str, i64), (&Product, Vec<i64>)> = BTreeMap::new();
    for spool in emptied {
        // A spool that went empty was always opened before: undoing that undoes the other.
        let (Some(opened), Some(emptied)) = (spool.opened_at, spool.emptied_at) else {
            continue;
        };
        let days = days_between(day_at(opened, zone), day_at(emptied, zone));
        let product = &spool.product;
        let (_, all) = by_product
            .entry((&product.display_name, product.id))
            .or_insert((product, Vec::new()));
        all.push(days);
    }
    let durations = by_product
        .into_values()
        .map(|(product, days)| OpenDuration {
            product: product.clone(),
            spools: days.len(),
            median_days: median(days),
        });
    durations.collect()
}

/// The middle one, or halfway between the two in the middle. There must be at least one.
#[expect(clippy::cast_precision_loss, reason = "a number of days is small")]
fn median(mut days: Vec<i64>) -> f64 {
    days.sort_unstable();
    let middle = days.len() / 2;
    if days.len() % 2 == 1 {
        days[middle] as f64
    } else {
        (days[middle - 1] + days[middle]) as f64 / 2.0
    }
}

/// The spools that are open now, the one opened first comes first.
pub async fn open_now(
    database: &mut SqliteConnection,
    today: Date,
    zone: &TimeZone,
) -> Result<Vec<OpenNow>, Failure> {
    let rows = sqlx::query!(
        r#"SELECT spool.id AS "id!", location, opened_at AS "opened_at!: Time",
                  product.id AS "product_id!", display_name, color_rgba
           FROM spool JOIN product ON product.id = spool.product_id
           WHERE state = 'open' AND opened_at IS NOT NULL ORDER BY opened_at, spool.id"#
    )
    .fetch_all(database)
    .await?;
    let spools = rows.into_iter().map(|row| OpenNow {
        spool_id: row.id,
        product: Product {
            id: row.product_id,
            display_name: row.display_name,
            color_rgba: row.color_rgba,
        },
        location: row.location,
        opened_at: row.opened_at,
        days_open: days_between(day_at(row.opened_at, zone), today),
    });
    Ok(spools.collect())
}
