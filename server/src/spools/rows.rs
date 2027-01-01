//! A spool as the list shows it, and reading it from the database.

use std::collections::HashMap;

use serde::Serialize;
use serde_json::json;
use sqlx::SqliteConnection;

use crate::answers::Failure;
use crate::products::{self, Product};
use crate::times::Time;

#[derive(Serialize)]
pub struct Spool {
    pub id: i64,
    /// sealed, open, empty or unknown.
    pub state: String,
    product: Product,
    /// Added by hand, and not yet linked to a tag.
    placeholder: bool,
    location: Option<String>,
    remaining_pct: Option<i64>,
    net_weight_g: Option<i64>,
    pub grams_left_g: Option<i64>,
    /// Prices are in cents, or the currency's own smallest unit.
    spool_price_minor: Option<i64>,
    price_minor: Option<i64>,
    price_source: Option<&'static str>,
    received_at: Option<Time>,
    opened_at: Option<Time>,
    emptied_at: Option<Time>,
    ams_slot: Option<AmsSlot>,
}

#[derive(Serialize)]
struct AmsSlot {
    printer_id: i64,
    printer_name: String,
    ams_index: i64,
    tray_index: i64,
}

/// What the query below gives: a spool, and the AMS slot it is in.
struct Row {
    id: i64,
    product_id: i64,
    state: String,
    tray_uid: Option<String>,
    location: Option<String>,
    remaining_pct: Option<i64>,
    net_weight_g: Option<i64>,
    grams_left_g: Option<i64>,
    spool_price_minor: Option<i64>,
    received_at: Option<Time>,
    opened_at: Option<Time>,
    emptied_at: Option<Time>,

    printer_id: Option<i64>,
    printer_name: Option<String>,
    ams_index: Option<i64>,
    tray_index: Option<i64>,
}

/// Read the spools with these IDs, in that order.
pub async fn read(database: &mut SqliteConnection, ids: &[i64]) -> Result<Vec<Spool>, Failure> {
    let ids = json!(ids).to_string();
    // In a name such as "state!: String", `!` says that the column is never NULL and `?` that it
    // can be, where sqlx can't tell by itself.
    let rows = sqlx::query_as!(
        Row,
        r#"
        SELECT
            spool.id AS "id!",
            spool.product_id,
            coalesce(spool.state, 'unknown') AS "state!: String",
            spool.tray_uid,
            spool.location,
            spool.remaining_pct,
            spool.net_weight_g,
            spool.grams_left_g,
            spool.spool_price_minor,
            spool.received_at AS "received_at: Time",
            spool.opened_at AS "opened_at: Time",
            spool.emptied_at AS "emptied_at: Time",

            printer.id AS "printer_id?",
            printer.name AS "printer_name?",
            printer_slot.ams_index AS "ams_index?",
            printer_slot.tray_index AS "tray_index?"
        FROM json_each(?) AS wanted
        JOIN spool ON spool.id = wanted.value
        -- Normally a spool is in one slot. If an old one lingers, the latest report counts.
        LEFT JOIN printer_slot ON printer_slot.id =
            (SELECT id FROM printer_slot AS slot WHERE slot.spool_id = spool.id
             ORDER BY slot.updated_at DESC, slot.id LIMIT 1)
        LEFT JOIN printer ON printer.id = printer_slot.printer_id
        ORDER BY wanted.key
        "#,
        ids
    )
    .fetch_all(&mut *database)
    .await?;
    let products: Vec<i64> = rows.iter().map(|row| row.product_id).collect();
    let products = products::read(database, &products).await?;
    let products: HashMap<i64, Product> = products
        .into_iter()
        .map(|product| (product.id, product))
        .collect();
    let spools = rows.into_iter().map(|row| {
        // Every spool has a product, and callers run both queries in one transaction.
        let product = products[&row.product_id].clone();
        spool(row, product)
    });
    Ok(spools.collect())
}

fn spool(row: Row, product: Product) -> Spool {
    let ams_slot = ams_slot(&row);
    let (price_minor, price_source) = price(row.spool_price_minor, product.default_price_minor);
    Spool {
        id: row.id,
        state: row.state,
        product,
        placeholder: row.tray_uid.is_none(),
        location: row.location,
        remaining_pct: row.remaining_pct,
        net_weight_g: row.net_weight_g,
        grams_left_g: row.grams_left_g,
        spool_price_minor: row.spool_price_minor,
        price_minor,
        price_source,
        received_at: row.received_at,
        opened_at: row.opened_at,
        emptied_at: row.emptied_at,
        ams_slot,
    }
}

/// The spool's own price, or else its product's, and which of them it is.
fn price(own: Option<i64>, default: Option<i64>) -> (Option<i64>, Option<&'static str>) {
    if own.is_some() {
        (own, Some("spool"))
    } else if default.is_some() {
        (default, Some("default"))
    } else {
        (None, None)
    }
}

fn ams_slot(row: &Row) -> Option<AmsSlot> {
    Some(AmsSlot {
        printer_id: row.printer_id?,
        printer_name: row.printer_name.clone()?,
        ams_index: row.ams_index?,
        tray_index: row.tray_index?,
    })
}
