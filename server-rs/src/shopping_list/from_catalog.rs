//! The product of a catalog color that somebody wants: the one that is linked to the color, or a
//! new one. The first scan of its tag fills that in.

use crate::answers::Failure;
use crate::callers::Caller;
use crate::products::links;
use crate::products::names::catalog_name;
use crate::stock::Change;

/// What is said about a color that isn't in the catalog, beside the field.
pub const NO_SUCH_COLOR: (&str, &str) = ("catalog_color", "No such catalog color.");

/// None: the color isn't in the catalog.
pub async fn product_for_color(
    change: &mut Change,
    uuid: &str,
    caller: &Caller,
) -> Result<Option<i64>, Failure> {
    if let Some(product) = links::product_of(change, uuid).await? {
        return Ok(Some(product));
    }
    let color = sqlx::query!(
        "SELECT color.name, line.name AS line, material, color_hex
         FROM catalog_variant AS color JOIN catalog_filament AS line ON line.uuid = filament_uuid
         WHERE color.uuid = ?",
        uuid
    )
    .fetch_optional(&mut **change)
    .await?;
    let Some(color) = color else {
        return Ok(None);
    };
    let name = catalog_name(&color.name, &color.line);
    let color_rgba = format!("{}FF", color.color_hex.to_uppercase());
    let now = change.now.stored();
    let product = sqlx::query_scalar!(
        r#"INSERT INTO product (display_name, filament_type, color_rgba, low_stock_threshold,
                                nearly_out_pct, almost_gone_pct, provisional, from_catalog,
                                created_at)
           VALUES (?, ?, ?, 0, 15, 5, TRUE, TRUE, ?) RETURNING id AS "id!""#,
        name,
        color.material,
        color_rgba,
        now
    )
    .fetch_one(&mut **change)
    .await?;
    links::link_by_hand(change, product, uuid, caller).await?;
    Ok(Some(product))
}
