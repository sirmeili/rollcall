//! Suggestions: anyone can ask for spools of a product, or of a catalog color. That counts for
//! nothing until an Editor adds it to the list by hand, or dismisses it.
//!
//! A color gets a product only when its suggestion is added, so one that nobody wants leaves
//! nothing behind. The history belongs to a product, so for a color it starts then.

use axum::Json;
use axum::extract::State;
use axum::http::{StatusCode, Uri};
use serde::Serialize;
use sqlx::SqliteConnection;

use super::edit::{Wanted, add_reason, check_product, finish, read_wanted};
use super::from_catalog::{NO_SUCH_COLOR, product_for_color};
use super::history::{Action, Amount, Done, record};
use super::list::ShoppingList;
use crate::answers::Failure;
use crate::app::App;
use crate::callers::{Caller, Editor, Viewer};
use crate::catalog::{BambuCodes, saved_store_address};
use crate::made_by::made_by;
use crate::notifications::{self, suggested};
use crate::products::{Product, links, read};
use crate::query::{number_before_last, refused};
use crate::sent::Sent;
use crate::stock::Change;
use crate::times::Time;

/// One that waits for an Editor.
#[derive(Serialize)]
pub struct Suggestion {
    id: i64,
    /// Either this or a color.
    product: Option<Product>,
    catalog_color: Option<Color>,
    spools: i64,
    by: String,
    at: Time,
}

/// Only the UUID is known of a color that has left the catalog.
#[derive(Serialize)]
struct Color {
    uuid: String,
    name: Option<String>,
    line: Option<String>,
    hexes: Option<Vec<String>>,
    bambu_code: Option<String>,
}

/// The oldest first.
pub async fn open_suggestions(database: &mut SqliteConnection) -> Result<Vec<Suggestion>, Failure> {
    let rows = sqlx::query!(
        r#"SELECT suggestion.id AS "id!", product_id, catalog_uuid, spools,
                  username AS "user?", machine_token.name AS "token?",
                  suggested_at AS "at: Time", color.name AS "color?", line.name AS "line?",
                  color_hex AS "hex?", extra_hexes AS "extra_hexes?: String"
           FROM shopping_suggestion AS suggestion
           LEFT JOIN user ON user.id = suggested_by
           LEFT JOIN machine_token ON machine_token.id = suggested_by_token_id
           LEFT JOIN catalog_variant AS color ON color.uuid = catalog_uuid
           LEFT JOIN catalog_filament AS line ON line.uuid = color.filament_uuid
           WHERE status = 'open' ORDER BY suggested_at, suggestion.id"#
    )
    .fetch_all(&mut *database)
    .await?;
    let products: Vec<i64> = rows.iter().filter_map(|row| row.product_id).collect();
    let products = read(database, &products).await?;
    let codes = BambuCodes::read(database).await?;
    let mut suggestions = Vec::new();
    for row in rows {
        let hexes = match (row.hex, row.extra_hexes) {
            (Some(main), Some(others)) => {
                let others: Vec<String> = serde_json::from_str(&others)
                    .map_err(|error| Failure::broken("a catalog color's hexes", error))?;
                Some([vec![main], others].concat())
            }
            _ => None,
        };
        let product = products.iter().find(|it| Some(it.id) == row.product_id);
        suggestions.push(Suggestion {
            id: row.id,
            product: product.cloned(),
            catalog_color: row.catalog_uuid.map(|uuid| Color {
                bambu_code: codes.of(&uuid),
                uuid,
                name: row.color,
                line: row.line,
                hexes,
            }),
            spools: row.spools,
            by: made_by(row.user.as_deref(), row.token.as_deref()),
            at: row.at,
        });
    }
    Ok(suggestions)
}

pub async fn suggest(
    State(app): State<App>,
    Sent { caller, fields }: Sent<Viewer>,
) -> Result<Json<ShoppingList>, Failure> {
    let caller = caller.caller;
    let (wanted, spools) = read_wanted(fields)?;
    let store = saved_store_address(&app).await?;
    let mut change = Change::start(&app).await?;
    let (product, color) = match wanted {
        Wanted::Product(product) => {
            check_product(&mut change, product).await?;
            (Some(product), None)
        }
        // One that a product is already linked to is that product.
        Wanted::Color(color) => match links::product_of(&mut change, &color).await? {
            Some(product) => (Some(product), None),
            None => (None, Some(color)),
        },
    };
    let name = match (product, &color) {
        (None, Some(color)) => color_name(&mut change, color)
            .await?
            .ok_or(Failure::InForm(vec![NO_SUCH_COLOR]))?,
        _ => product_name(&mut change, product).await?,
    };
    let done = Done::by(&caller, change.now);
    let at = done.at.stored();
    sqlx::query!(
        "INSERT INTO shopping_suggestion (product_id, catalog_uuid, spools, suggested_by,
                                          suggested_by_token_id, suggested_at, status)
         VALUES (?, ?, ?, ?, ?, ?, 'open')",
        product,
        color,
        spools,
        done.user,
        done.token,
        at
    )
    .execute(&mut *change)
    .await?;
    if let Some(product) = product {
        let amount = Amount::Spools(spools);
        record(&mut change, product, Action::Suggested, amount, done).await?;
    }
    let list = finish(change, &caller, store).await?;
    notifications::send(&app, &suggested(&caller, &name, spools)).await;
    Ok(list)
}

/// What the notification calls a color. None: it isn't in the catalog.
async fn color_name(
    database: &mut SqliteConnection,
    color: &str,
) -> Result<Option<String>, Failure> {
    let color = sqlx::query!(
        "SELECT color.name, line.name AS line
         FROM catalog_variant AS color JOIN catalog_filament AS line ON line.uuid = filament_uuid
         WHERE color.uuid = ?",
        color
    )
    .fetch_optional(database)
    .await?;
    Ok(color.map(|color| format!("{} {}", color.name, color.line)))
}

async fn product_name(
    database: &mut SqliteConnection,
    product: Option<i64>,
) -> Result<String, Failure> {
    let name = sqlx::query_scalar!("SELECT display_name FROM product WHERE id = ?", product)
        .fetch_one(database)
        .await?;
    Ok(name)
}

/// A suggestion that nobody has decided about yet.
struct Open {
    id: i64,
    product: Option<i64>,
    color: Option<String>,
    spools: i64,
    suggested: Done,
}

async fn find_open(database: &mut SqliteConnection, id: i64) -> Result<Open, Failure> {
    let row = sqlx::query!(
        r#"SELECT product_id, catalog_uuid, spools, suggested_by, suggested_by_token_id,
                  suggested_at AS "at: Time", status = 'open' AS "is_open!: bool"
           FROM shopping_suggestion WHERE id = ?"#,
        id
    )
    .fetch_optional(database)
    .await?
    .ok_or(Failure::NotFound("no such suggestion"))?;
    if !row.is_open {
        return Err(conflict("that suggestion was already decided"));
    }
    Ok(Open {
        id,
        product: row.product_id,
        color: row.catalog_uuid,
        spools: row.spools,
        suggested: Done {
            user: row.suggested_by,
            token: row.suggested_by_token_id,
            at: row.at,
        },
    })
}

fn conflict(why: &'static str) -> Failure {
    Failure::Refused(StatusCode::CONFLICT, why)
}

/// Add its spools to the list by hand, by the caller.
pub async fn add_suggestion(
    Editor(caller): Editor,
    State(app): State<App>,
    uri: Uri,
) -> Result<Json<ShoppingList>, Failure> {
    let id = number_before_last("suggestion_id", &uri).map_err(refused)?;
    let store = saved_store_address(&app).await?;
    let mut change = Change::start(&app).await?;
    let suggestion = find_open(&mut change, id).await?;
    let product = match &suggestion.color {
        Some(color) => product_for_color(&mut change, color, &caller).await?,
        None => suggestion.product,
    };
    let gone = "that catalog color is no longer in the catalog";
    let product = product.ok_or(conflict(gone))?;
    let done = Done::by(&caller, change.now);
    add_reason(&mut change, product, suggestion.spools, done).await?;
    let action = Action::SuggestionAdded;
    decide(&mut change, &suggestion, Some(product), action, &caller).await?;
    finish(change, &caller, store).await
}

pub async fn dismiss_suggestion(
    Editor(caller): Editor,
    State(app): State<App>,
    uri: Uri,
) -> Result<Json<ShoppingList>, Failure> {
    let id = number_before_last("suggestion_id", &uri).map_err(refused)?;
    let store = saved_store_address(&app).await?;
    let mut change = Change::start(&app).await?;
    let suggestion = find_open(&mut change, id).await?;
    let product = match &suggestion.color {
        Some(color) => links::product_of(&mut change, color).await?,
        None => suggestion.product,
    };
    let action = Action::SuggestionDismissed;
    decide(&mut change, &suggestion, product, action, &caller).await?;
    finish(change, &caller, store).await
}

/// Store what was decided, and record it in the history of the product, if there is one.
async fn decide(
    change: &mut Change,
    suggestion: &Open,
    product: Option<i64>,
    action: Action,
    caller: &Caller,
) -> Result<(), Failure> {
    let done = Done::by(caller, change.now);
    let status = match action {
        Action::SuggestionAdded => "added",
        _ => "dismissed",
    };
    let at = done.at.stored();
    sqlx::query!(
        "UPDATE shopping_suggestion SET status = ?, decided_by = ?, decided_by_token_id = ?,
             decided_at = ? WHERE id = ?",
        status,
        done.user,
        done.token,
        at,
        suggestion.id
    )
    .execute(&mut **change)
    .await?;
    let Some(product) = product else {
        return Ok(());
    };
    let amount = Amount::Spools(suggestion.spools);
    if suggestion.color.is_some() {
        let suggested = suggestion.suggested;
        record(change, product, Action::Suggested, amount, suggested).await?;
    }
    record(change, product, action, amount, done).await
}
