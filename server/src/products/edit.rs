//! What people change by hand: a product's name, limits, price and catalog color, and products
//! that no tag was scanned of yet.

use axum::Json;
use axum::extract::State;
use axum::http::{StatusCode, Uri};
use sqlx::SqliteConnection;

use super::{Product, links, read};
use crate::answers::Failure;
use crate::app::App;
use crate::callers::Editor;
use crate::fields::{text, trimmed_text};
use crate::sent::Sent;
use crate::stock::Change;
use crate::values::{hex_digits, number_between, price};

const LONGEST_NAME: usize = 100;
const LONGEST_TYPE: usize = 32;
const LONGEST_UUID: usize = 36;
const HIGHEST_THRESHOLD: i64 = 1000;

/// A spool in use is nearly out, or almost gone, at so many percent, unless its product says
/// otherwise.
const NEARLY_OUT: i64 = 15;
const ALMOST_GONE: i64 = 5;

/// Add a product that no tag was scanned of yet. The first tag that fits fills it in.
pub async fn add_product(
    State(app): State<App>,
    Sent { mut fields, .. }: Sent<Editor>,
) -> Result<(StatusCode, Json<Product>), Failure> {
    let name = fields.required("display_name", trimmed_text(1, LONGEST_NAME));
    let filament = fields.required("filament_type", trimmed_text(1, LONGEST_TYPE));
    let color = fields.required("color_rgba", hex_digits(8));
    let threshold = number_between(0, HIGHEST_THRESHOLD);
    let threshold = fields.or_default("low_stock_threshold", 0, threshold);
    let nearly_out = fields.or_default("nearly_out_pct", NEARLY_OUT, number_between(0, 100));
    let almost_gone = fields.or_default("almost_gone_pct", ALMOST_GONE, number_between(0, 100));
    let (name, filament, color, threshold, nearly_out, almost_gone) = fields.finish(|| {
        Some((
            name?,
            filament?,
            color?,
            threshold?,
            nearly_out?,
            almost_gone?,
        ))
    })?;
    check_percentages(nearly_out, almost_gone)?;

    let mut database = app.database.write().await?;
    let now = app.now().stored();
    let id = sqlx::query_scalar!(
        r#"INSERT INTO product (display_name, filament_type, color_rgba, low_stock_threshold,
                                nearly_out_pct, almost_gone_pct, provisional, created_at)
           VALUES (?, ?, ?, ?, ?, ?, TRUE, ?) RETURNING id AS "id!""#,
        name,
        filament,
        color,
        threshold,
        nearly_out,
        almost_gone,
        now
    )
    .fetch_one(&mut *database)
    .await?;
    let product = read_one(&mut database, id).await?;
    database.commit().await?;
    Ok((StatusCode::CREATED, Json(product)))
}

/// Change what is sent, and leave the rest as it is. A catalog color links the product by hand,
/// and null removes that link.
pub async fn update_product(
    State(app): State<App>,
    uri: Uri,
    Sent { caller, mut fields }: Sent<Editor>,
) -> Result<Json<Product>, Failure> {
    const NOT_NULL: [&str; 4] = [
        "display_name",
        "low_stock_threshold",
        "nearly_out_pct",
        "almost_gone_pct",
    ];
    let id = fields.number_in_path("product_id", &uri);
    let sent = NOT_NULL.map(|name| fields.has(name));
    let has_price = fields.has("default_price_minor");
    let has_color = fields.has("catalog_color");
    let name = fields.optional("display_name", trimmed_text(1, LONGEST_NAME));
    let threshold = number_between(0, HIGHEST_THRESHOLD);
    let threshold = fields.optional("low_stock_threshold", threshold);
    let nearly_out = fields.optional("nearly_out_pct", number_between(0, 100));
    let almost_gone = fields.optional("almost_gone_pct", number_between(0, 100));
    let new_price = fields.optional("default_price_minor", price);
    let color = fields.optional("catalog_color", text(1, LONGEST_UUID));
    let id = fields.finish(|| id)?;

    let mut change = Change::start(&app).await?;
    let before = read_one(&mut change, id).await?;
    let given = [
        name.is_some(),
        threshold.is_some(),
        nearly_out.is_some(),
        almost_gone.is_some(),
    ];
    for (field, (sent, given)) in NOT_NULL.iter().zip(sent.into_iter().zip(given)) {
        if sent && !given {
            let why = format!("{field} cannot be null");
            return Err(Failure::RefusedWith(StatusCode::UNPROCESSABLE_ENTITY, why));
        }
    }
    check_percentages(
        nearly_out.unwrap_or(before.nearly_out_pct),
        almost_gone.unwrap_or(before.almost_gone_pct),
    )?;
    sqlx::query!(
        "UPDATE product SET display_name = coalesce(?, display_name),
             low_stock_threshold = coalesce(?, low_stock_threshold),
             nearly_out_pct = coalesce(?, nearly_out_pct),
             almost_gone_pct = coalesce(?, almost_gone_pct),
             default_price_minor = iif(?, ?, default_price_minor) WHERE id = ?",
        name,
        threshold,
        nearly_out,
        almost_gone,
        has_price,
        new_price,
        id
    )
    .execute(&mut *change)
    .await?;
    match color {
        Some(color) => links::link_by_hand(&mut change, id, &color, &caller.0).await?,
        None if has_color => links::unlink_by_hand(&mut change, id).await?,
        None => {}
    }
    let mut database = change.finish().await?;
    let product = read_one(&mut database, id).await?;
    database.commit().await?;
    Ok(Json(product))
}

/// Almost gone comes after nearly out. 0 turns it off.
fn check_percentages(nearly_out: i64, almost_gone: i64) -> Result<(), Failure> {
    if almost_gone == 0 || almost_gone < nearly_out {
        return Ok(());
    }
    let why = "The almost-gone % must be lower than the nearly-out %, or 0 for off.";
    Err(Failure::Refused(StatusCode::UNPROCESSABLE_ENTITY, why))
}

async fn read_one(database: &mut SqliteConnection, id: i64) -> Result<Product, Failure> {
    let product = read(database, &[id]).await?.pop();
    product.ok_or(Failure::NotFound("no such product"))
}
