//! `GET /api/v1/inventory`: every product with its spools counted, and `/products/{id}`: one.

use std::collections::HashMap;

use axum::Json;
use axum::extract::{RawQuery, State};
use axum::http::Uri;
use serde::Serialize;
use sqlx::SqliteConnection;

use crate::answers::Failure;
use crate::app::App;
use crate::callers::Viewer;
use crate::holds;
use crate::products::{self, Product};
use crate::query::{Query, id_in_path, tidy};

const LOW_STOCK_FIRST: &str = "low_stock";

#[derive(Serialize)]
pub struct Summary {
    pub product: Product,
    pub counts: Counts,
    pub low_stock: bool,
    /// The one opened first comes first.
    open_spools: Vec<OpenSpool>,
    /// What isn't held of the grams left on sealed and open spools, where those are known.
    pub available_g: i64,
    /// An open spool's grams aren't known.
    available_unknown: bool,
    /// Spools ordered, and not here yet.
    pub on_order: i64,
}

#[derive(Default, Serialize)]
pub struct Counts {
    pub sealed: i64,
    pub open: i64,
    empty: i64,
    unknown: i64,
}

#[derive(Serialize)]
struct OpenSpool {
    id: i64,
    /// What the AMS says, once it has.
    remaining_pct: Option<i64>,
    nearly_out: bool,
}

pub async fn get_inventory(
    _: Viewer,
    State(app): State<App>,
    RawQuery(query): RawQuery,
) -> Result<Json<Vec<Summary>>, Failure> {
    let mut query = Query::parse(&query.unwrap_or_default());
    // An empty type is like none.
    let filament_type = query.text("type", 32).filter(|text| !text.is_empty());
    let sort = query.choice("sort", &["name", LOW_STOCK_FIRST]);
    query.check()?;

    let mut items = products_by_name(&app, filament_type.as_deref()).await?;
    if sort == LOW_STOCK_FIRST {
        // Each part stays sorted by name.
        items.sort_by_key(|item| !item.low_stock);
    }
    Ok(Json(items))
}

/// Every product, or those of one type of filament.
pub async fn products_by_name(
    app: &App,
    filament_type: Option<&str>,
) -> Result<Vec<Summary>, Failure> {
    // One transaction, so every query sees the same stock.
    let mut database = app.database.connections().begin().await?;
    let mut products = products::read_all(&mut database).await?;
    if let Some(wanted) = filament_type.map(tidy) {
        products.retain(|product| product.filament_type.to_ascii_lowercase() == wanted);
    }
    let mut items = summaries(&mut database, products).await?;
    database.commit().await?;
    products::sort_by_name(&mut items, |item| &item.product);
    Ok(items)
}

pub async fn get_product(
    _: Viewer,
    State(app): State<App>,
    uri: Uri,
) -> Result<Json<Summary>, Failure> {
    let id = id_in_path("product_id", &uri)?;
    let mut database = app.database.connections().begin().await?;
    let products = products::read(&mut database, &[id]).await?;
    let summary = summaries(&mut database, products).await?.pop();
    database.commit().await?;
    summary
        .map(Json)
        .ok_or(Failure::NotFound("no such product"))
}

/// Every product with its spools counted, by name: what the database poll watches for low stock,
/// and what Home Assistant shows.
pub async fn stock(database: &mut SqliteConnection) -> Result<Vec<Summary>, Failure> {
    let products = products::read_all(&mut *database).await?;
    let mut items = summaries(database, products).await?;
    products::sort_by_name(&mut items, |item| &item.product);
    Ok(items)
}

/// Count each product's spools, in the products' order.
pub async fn summaries(
    database: &mut SqliteConnection,
    products: Vec<Product>,
) -> Result<Vec<Summary>, Failure> {
    let spools = sqlx::query!(
        r#"SELECT id AS "id!", product_id, coalesce(state, 'unknown') AS "state!: String",
                  remaining_pct, grams_left_g
           FROM spool ORDER BY opened_at, id"#
    )
    .fetch_all(&mut *database)
    .await?;
    let held = holds::grams_by_spool(database).await?;
    let mut on_order = on_order(database).await?;

    let mut summaries: Vec<Summary> = products
        .into_iter()
        .map(|product| Summary {
            on_order: on_order.remove(&product.id).unwrap_or(0),
            product,
            counts: Counts::default(),
            low_stock: false,
            open_spools: Vec::new(),
            available_g: 0,
            available_unknown: false,
        })
        .collect();
    let mut by_product: HashMap<i64, &mut Summary> = summaries
        .iter_mut()
        .map(|summary| (summary.product.id, summary))
        .collect();

    for spool in spools {
        // The spool's product may not be one of those asked for.
        let Some(summary) = by_product.get_mut(&spool.product_id) else {
            continue;
        };
        match spool.state.as_str() {
            "sealed" => summary.counts.sealed += 1,
            "open" => {
                summary.counts.open += 1;
                summary.available_unknown |= spool.grams_left_g.is_none();
                let nearly_out = summary.product.nearly_out_pct;
                summary.open_spools.push(OpenSpool {
                    id: spool.id,
                    remaining_pct: spool.remaining_pct,
                    nearly_out: spool.remaining_pct.is_some_and(|pct| pct <= nearly_out),
                });
            }
            "empty" => summary.counts.empty += 1,
            _ => summary.counts.unknown += 1,
        }
        let left = holds::grams_in_stock(&spool.state, spool.grams_left_g);
        let held = held.get(&spool.id).copied().unwrap_or(0);
        summary.available_g += holds::available(left, held).unwrap_or(0);
    }

    for summary in &mut summaries {
        // A threshold of 0 is off.
        let threshold = summary.product.low_stock_threshold;
        summary.low_stock = threshold > 0 && summary.counts.sealed <= threshold;
    }
    Ok(summaries)
}

/// The spools on order, by product. A product that was never on the shopping list isn't there.
async fn on_order(database: &mut SqliteConnection) -> Result<HashMap<i64, i64>, Failure> {
    let rows = sqlx::query!("SELECT product_id, on_order FROM shopping_list_item")
        .fetch_all(database)
        .await?;
    Ok(rows
        .into_iter()
        .map(|row| (row.product_id, row.on_order))
        .collect())
}
