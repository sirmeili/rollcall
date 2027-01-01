//! Products, as the API shows them, and `GET /api/v1/products`: all of them. What people change by
//! hand is in `edit.rs`.

mod edit;
pub mod links;
pub mod names;
mod rows;

use axum::Json;
use axum::extract::State;
use serde::Serialize;

use crate::answers::Failure;
use crate::app::App;
use crate::callers::Viewer;
use crate::times::Time;

pub use edit::{add_product, update_product};
pub use rows::{read, read_all};

#[derive(Clone, Serialize)]
pub struct Product {
    pub id: i64,
    pub display_name: String,
    pub filament_type: String,
    pub color_rgba: String,
    pub material_id: Option<String>,
    pub variant_id: Option<String>,
    pub low_stock_threshold: i64,
    pub nearly_out_pct: i64,
    pub almost_gone_pct: i64,
    pub default_price_minor: Option<i64>,
    pub provisional: bool,
    pub from_ams: bool,
    pub from_catalog: bool,
    pub catalog_link: Option<CatalogLink>,
}

/// The product's catalog color (ADR-0016).
#[derive(Clone, Serialize)]
pub struct CatalogLink {
    pub uuid: Option<String>,
    pub name: Option<String>,
    pub line: Option<String>,
    /// RRGGBB, the main color first.
    pub hexes: Option<Vec<String>>,
    pub bambu_code: Option<String>,
    /// `tag` when worked out from the tag, `hand` when a person set it.
    pub how: &'static str,
    pub in_catalog: bool,
    pub linked_by: Option<String>,
    pub linked_at: Option<Time>,
    /// For a color that has left the catalog: what it was.
    pub was_line: Option<String>,
    pub was_name: Option<String>,
    /// The tag gives a color too, so clearing a link made by hand goes back to it.
    pub tag_link_exists: bool,
}

/// Every product, by name.
pub async fn list_products(
    _: Viewer,
    State(app): State<App>,
) -> Result<Json<Vec<Product>>, Failure> {
    let mut database = app.database.connections().acquire().await?;
    let mut products = read_all(&mut database).await?;
    sort_by_name(&mut products, |product| product);
    Ok(Json(products))
}

/// Sort products, or things that have one, by the product's name. Capitals make no difference,
/// and of two with the same name the older is first.
pub fn sort_by_name<T>(items: &mut [T], product: impl Fn(&T) -> &Product) {
    items.sort_by_cached_key(|item| {
        let product = product(item);
        (product.display_name.to_lowercase(), product.id)
    });
}
