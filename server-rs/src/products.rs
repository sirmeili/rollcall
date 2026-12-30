//! A product as the API shows it.

use serde::Serialize;

use crate::times::Time;

#[derive(Serialize)]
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
#[derive(Serialize)]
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
