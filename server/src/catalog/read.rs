//! `GET /api/v1/catalog`: the filament lines with their colors, and for each color which products
//! it is and which ones in stock look like it.

use std::collections::HashMap;

use axum::Json;
use axum::extract::State;
use serde::Serialize;
use sqlx::SqliteConnection;

use super::similar::{InStock, Similar, Stock};
use super::store::{Outcome, Source, last_attempt, last_success};
use crate::answers::Failure;
use crate::app::App;
use crate::app_settings::read_group;
use crate::callers::Viewer;
use crate::times::Time;

/// The group of its settings.
pub(super) const CATALOG: &str = "catalog";
/// Syncs that fail for so long make the catalog out of date.
const DAYS: i64 = 14;

#[derive(Serialize)]
pub struct Catalog {
    lines: Vec<Line>,
    /// Whether it was ever downloaded.
    synced: bool,
    dataset_version: Option<String>,
    last_success_at: Option<Time>,
    /// How different the similar colors may be (ΔE).
    cutoff: f64,
    out_of_date: bool,
    /// Where Find in store looks.
    store_address: String,
}

#[derive(Serialize)]
struct Line {
    uuid: String,
    name: String,
    material: String,
    colors: Vec<Color>,
}

#[derive(Serialize)]
struct Color {
    uuid: String,
    name: String,
    /// RRGGBB, the main color first.
    hexes: Vec<String>,
    discontinued: bool,
    multi_color: bool,
    gradient: bool,
    bambu_code: Option<String>,
    similar: Vec<Similar>,
    owned: bool,
    owned_products: Vec<Owned>,
    linked_none_in_stock: Vec<Linked>,
    /// Of all its products. A color isn't owned because of these.
    on_order: i64,
}

/// A product of this color that is in stock.
#[derive(Serialize)]
struct Owned {
    product_id: i64,
    name: String,
    hex: String,
    material: String,
    /// `tag` or `hand`, as in the product's link.
    how: &'static str,
    sealed: i64,
    open: i64,
}

/// A product of this color that isn't in stock.
#[derive(Serialize)]
struct Linked {
    product_id: i64,
    name: String,
}

pub async fn get_catalog(_: Viewer, State(app): State<App>) -> Result<Json<Catalog>, Failure> {
    read_catalog(&app).await.map(Json)
}

/// For the route and the MCP tool.
pub async fn read_catalog(app: &App) -> Result<Catalog, Failure> {
    let settings = CatalogSettings::read(app).await?;
    // One transaction, so every query sees the same stock.
    let mut database = app.database.connections().begin().await?;
    let stock = Stock::read(&mut database).await?;
    let lines = lines(&mut database, &stock, settings.cutoff).await?;
    let success = last_success(&mut database, Source::Ofdb).await?;
    let last = last_attempt(&mut database, Source::Ofdb).await?;
    let fails = last.is_some_and(|last| last.outcome == Outcome::Failed);
    let too_old = app.now().plus_days(-DAYS);
    Ok(Catalog {
        lines,
        synced: success.is_some(),
        last_success_at: success.as_ref().map(|success| success.finished),
        cutoff: settings.cutoff,
        out_of_date: fails && success.as_ref().is_some_and(|it| it.finished <= too_old),
        store_address: settings.store_address,
        dataset_version: success.and_then(|success| success.dataset_version),
    })
}

impl Catalog {
    /// Keep only the colors that `matches` says yes to, and the lines that have one. It is given
    /// what a color can be found by: its line, material, name, code and hexes.
    pub fn keep_colors(&mut self, matches: impl Fn(&str) -> bool) {
        for line in &mut self.lines {
            let (name, material) = (&line.name, &line.material);
            line.colors.retain(|color| {
                let code = color.bambu_code.as_deref().unwrap_or_default();
                let hexes = color.hexes.join(" ");
                matches(&format!("{name} {material} {} {code} {hexes}", color.name))
            });
        }
        self.lines.retain(|line| !line.colors.is_empty());
    }
}

pub struct CatalogSettings {
    /// How different the similar colors may be (ΔE).
    pub cutoff: f64,
    /// Where Find in store looks.
    pub store_address: String,
}

impl CatalogSettings {
    pub async fn read(app: &App) -> Result<Self, Failure> {
        let mut saved = read_group(CATALOG, &app.database, &app.settings).await?;
        let mut take = |key: &str| {
            let found = saved.iter_mut().find(|it| it.definition.key == key);
            // Each has a default, so it is never empty.
            found
                .and_then(|it| it.value.take())
                .ok_or_else(|| Failure::broken("a setting", key))
        };
        let cutoff = take("similarity_cutoff")?.parse();
        Ok(Self {
            cutoff: cutoff.map_err(|error| Failure::broken("similarity_cutoff", error))?,
            store_address: take("store_address")?,
        })
    }
}

/// The store that Find in store searches.
pub async fn saved_store_address(app: &App) -> Result<String, Failure> {
    Ok(CatalogSettings::read(app).await?.store_address)
}

async fn lines(
    database: &mut SqliteConnection,
    stock: &Stock,
    cutoff: f64,
) -> Result<Vec<Line>, Failure> {
    let lines = sqlx::query!("SELECT uuid, name, material FROM catalog_filament ORDER BY position")
        .fetch_all(&mut *database)
        .await?;
    let codes = BambuCodes::read(database).await?;
    let colors = sqlx::query!(
        r#"SELECT uuid, filament_uuid, name, color_hex, extra_hexes AS "extra_hexes: String",
                  gradient AS "gradient: bool", discontinued AS "discontinued: bool"
           FROM catalog_variant ORDER BY position"#
    )
    .fetch_all(database)
    .await?;

    let mut lines: Vec<Line> = lines
        .into_iter()
        .map(|line| Line {
            uuid: line.uuid,
            name: line.name,
            material: line.material,
            colors: Vec::new(),
        })
        .collect();
    for color in colors {
        let line = lines
            .iter_mut()
            .find(|line| line.uuid == color.filament_uuid);
        let Some(line) = line else {
            continue;
        };
        let others: Vec<String> = serde_json::from_str(&color.extra_hexes)
            .map_err(|error| Failure::broken("a catalog color's hexes", error))?;
        // One with several colors can't be compared.
        let multi_color = !others.is_empty();
        let similar = if multi_color {
            Vec::new()
        } else {
            let (uuid, hex) = (&color.uuid, &color.color_hex);
            stock.similar_to_color(uuid, hex, &line.material, cutoff)
        };
        let own = || stock.products.iter().filter(|it| it.is(&color.uuid));
        let owned_products: Vec<Owned> = own().filter_map(owned).collect();
        line.colors.push(Color {
            owned: !owned_products.is_empty(),
            owned_products,
            linked_none_in_stock: own()
                .filter(|product| !product.is_in_stock())
                .map(|product| Linked {
                    product_id: product.summary.product.id,
                    name: product.summary.product.display_name.clone(),
                })
                .collect(),
            on_order: own().map(|product| product.summary.on_order).sum(),
            bambu_code: codes.of(&color.uuid),
            hexes: [vec![color.color_hex], others].concat(),
            uuid: color.uuid,
            name: color.name,
            discontinued: color.discontinued,
            multi_color,
            gradient: color.gradient,
            similar,
        });
    }
    Ok(lines)
}

fn owned(product: &InStock) -> Option<Owned> {
    let summary = &product.summary;
    let link = summary.product.catalog_link.as_ref()?;
    product.is_in_stock().then(|| Owned {
        product_id: summary.product.id,
        name: summary.product.display_name.clone(),
        hex: product.hex.clone(),
        material: summary.product.filament_type.clone(),
        how: link.how,
        sealed: summary.counts.sealed,
        open: summary.counts.open,
    })
}

/// The code that each color of the catalog is sold under.
pub struct BambuCodes(HashMap<String, String>);

impl BambuCodes {
    pub async fn read(database: &mut SqliteConnection) -> Result<Self, Failure> {
        // A color whose sizes have several has none.
        let codes = sqlx::query!(
            r#"SELECT variant_uuid AS "color!", min(article_number) AS "code!: String"
               FROM catalog_size WHERE article_number IS NOT NULL
               GROUP BY variant_uuid HAVING count(DISTINCT article_number) = 1"#
        )
        .fetch_all(database)
        .await?;
        let codes = codes.into_iter().map(|row| (row.color, row.code));
        Ok(Self(codes.collect()))
    }

    pub fn of(&self, color: &str) -> Option<String> {
        self.0.get(color).cloned()
    }
}
