//! A request's filaments as its page shows them, with the stock and the catalog as they are now.
//!
//! Only Editors and Admins see grams. Anyone else sees whether a filament is held. For them,
//! those of a request that is queued always are.

use serde::Serialize;
use sqlx::SqliteConnection;

use super::FILAMENT_CHOICE;
use super::access::sees_every_request;
use super::active::product_of;
use super::choices::{self, Choice};
use super::model_details::{ModelDetails, from_json};
use super::needs::short_by_choice;
use super::request::PrintRequest;
use super::status::Status;
use crate::answers::Failure;
use crate::callers::Caller;
use crate::catalog::{CatalogSettings, Color, Similar, Stock};
use crate::holds::{self, Held};
use crate::shopping_list::{Items, Stage};

#[derive(Serialize)]
pub struct Shown {
    pub id: i64,
    kind: &'static str,
    note: String,
    #[serde(flatten)]
    pub filament: Filament,
    model_filament: Option<i64>,
    /// What approving it starts with: the model file's grams, for all the copies. Left out for
    /// anyone but an Admin.
    #[serde(skip_serializing_if = "Option::is_none")]
    suggested_grams: Option<Option<i64>>,
    /// Whether all of it is held. None: the request holds nothing now.
    held: Option<bool>,
    pub grams: Option<i64>,
    /// How much of it isn't held yet.
    pub short_g: Option<i64>,
    pub holds: Option<Vec<Held>>,
    /// What isn't held of its product.
    pub available_g: Option<i64>,
    /// Its product on the shopping list, while it is short.
    shopping: Option<Stage>,
}

#[derive(Default, Serialize)]
pub struct Filament {
    pub name: String,
    hexes: Vec<String>,
    material: Option<String>,
    /// A product, and its spools in stock.
    pub product_id: Option<i64>,
    sealed: Option<i64>,
    open: Option<i64>,
    /// Or a color of the catalog.
    pub catalog_color: Option<String>,
    color_name: Option<String>,
    line: Option<String>,
    bambu_code: Option<String>,
    in_catalog: bool,
    multi_color: bool,
    similar: Vec<Similar>,
}

pub async fn read(
    database: &mut SqliteConnection,
    caller: &Caller,
    request: &PrintRequest,
    details: Option<&ModelDetails>,
    stock: &Stock,
    settings: &CatalogSettings,
) -> Result<Vec<Shown>, Failure> {
    let sees_grams = sees_every_request(caller);
    let short = if request.status.holds_filament() {
        short_by_choice(database).await?
    } else {
        Default::default()
    };
    let choices = choices::read(database, request.id).await?;
    let is_short = |choice: &Choice| short.get(&choice.id).is_some_and(|grams| *grams > 0);
    let items = if choices.iter().any(is_short) {
        Some(Items::read(database, caller).await?)
    } else {
        None
    };

    let mut shown = Vec::new();
    for choice in choices {
        let product = product_of(database, choice.product, choice.color.as_deref()).await?;
        let short_g = short.get(&choice.id).copied();
        let held =
            short_g.map(|short| short == 0 || (!sees_grams && request.status == Status::Queued));
        let shopping = items
            .as_ref()
            .filter(|_| is_short(&choice))
            .and_then(|items| {
                let item = items.find(product?).filter(|item| !item.is_hidden());
                item.map(|item| item.stage())
            });
        let suggested = || {
            let grams = details?.grams_of(choice.model_filament?)?;
            Some(grams.saturating_mul(request.quantity))
        };
        let summary = product.and_then(|product| stock.find(product));
        let holds = if sees_grams {
            Some(holds::of_holder(database, FILAMENT_CHOICE, choice.id).await?)
        } else {
            None
        };
        shown.push(Shown {
            id: choice.id,
            kind: if choice.product.is_some() {
                "product"
            } else {
                "catalog_color"
            },
            model_filament: choice.model_filament,
            suggested_grams: caller.is_admin().then(suggested),
            held,
            grams: choice.grams.filter(|_| sees_grams),
            short_g: short_g.filter(|_| sees_grams),
            holds,
            available_g: sees_grams.then(|| summary.map_or(0, |it| it.available_g)),
            shopping,
            note: choice.note.clone(),
            filament: filament(database, choice, stock, settings.cutoff).await?,
        });
    }
    Ok(shown)
}

async fn filament(
    database: &mut SqliteConnection,
    choice: Choice,
    stock: &Stock,
    cutoff: f64,
) -> Result<Filament, Failure> {
    if let Some(id) = choice.product {
        let summary = stock.find(id);
        let summary = summary.ok_or_else(|| Failure::broken("a chosen product", id))?;
        let product = &summary.product;
        return Ok(Filament {
            name: product.display_name.clone(),
            hexes: vec![main_color(&product.color_rgba)],
            material: Some(product.filament_type.clone()),
            product_id: Some(id),
            sealed: Some(summary.counts.sealed),
            open: Some(summary.counts.open),
            in_catalog: true,
            ..Filament::default()
        });
    }
    let uuid = choice.color.unwrap_or_default();
    let Some(color) = Color::find(database, &uuid).await? else {
        // It has left the catalog: this is what it was.
        let hexes: Vec<String> = from_json(choice.hexes.as_deref())?.unwrap_or_default();
        return Ok(Filament {
            name: color_name(choice.name.as_deref(), choice.line.as_deref()),
            multi_color: hexes.len() > 1,
            hexes,
            catalog_color: Some(uuid),
            color_name: choice.name,
            line: choice.line,
            ..Filament::default()
        });
    };
    Ok(Filament {
        name: color_name(Some(&color.name), Some(&color.line)),
        bambu_code: color.bambu_code(database).await?,
        in_catalog: true,
        multi_color: color.is_multi_color(),
        similar: color.similar(stock, cutoff),
        hexes: color.hexes,
        material: Some(color.material),
        catalog_color: Some(color.uuid),
        color_name: Some(color.name),
        line: Some(color.line),
        ..Filament::default()
    })
}

/// RRGGBB of a product's RRGGBBAA.
pub fn main_color(color_rgba: &str) -> String {
    let hex: String = color_rgba.chars().take(6).collect();
    hex.to_uppercase()
}

/// A catalog color with its line: `Jade White PLA Basic`.
pub fn color_name(name: Option<&str>, line: Option<&str>) -> String {
    let parts = [name, line].into_iter().flatten();
    let parts: Vec<&str> = parts.filter(|part| !part.is_empty()).collect();
    parts.join(" ")
}
