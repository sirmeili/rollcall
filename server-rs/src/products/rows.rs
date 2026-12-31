//! Reading products from the database, each with its catalog color.

use serde_json::json;
use sqlx::SqliteConnection;

use super::{CatalogLink, Product};
use crate::answers::Failure;
use crate::made_by::made_by;
use crate::times::Time;

/// What the query below gives: a product and its catalog color.
struct Row {
    id: i64,
    display_name: String,
    filament_type: String,
    color_rgba: String,
    material_id: Option<String>,
    variant_id: Option<String>,
    low_stock_threshold: i64,
    nearly_out_pct: i64,
    almost_gone_pct: i64,
    default_price_minor: Option<i64>,
    provisional: bool,
    from_ams: bool,
    from_catalog: bool,

    linked_by_hand: bool,
    linked_by_user: Option<String>,
    linked_by_token: Option<String>,
    linked_at: Option<Time>,
    was_line: Option<String>,
    was_name: Option<String>,
    tag_link_exists: bool,
    color_uuid: Option<String>,
    color_name: Option<String>,
    color_line: Option<String>,
    color_hex: Option<String>,
    color_extra_hexes: Option<String>,
    bambu_code: Option<String>,
}

/// Read every product.
pub async fn read_all(database: &mut SqliteConnection) -> Result<Vec<Product>, Failure> {
    query(database, None).await
}

/// Read the products with these IDs, each once, in that order.
pub async fn read(database: &mut SqliteConnection, ids: &[i64]) -> Result<Vec<Product>, Failure> {
    let mut products = query(database, Some(json!(ids).to_string())).await?;
    products.sort_by_key(|product| ids.iter().position(|id| *id == product.id));
    Ok(products)
}

/// The products with the IDs in a JSON list, or all of them without one, by ID.
async fn query(
    database: &mut SqliteConnection,
    ids: Option<String>,
) -> Result<Vec<Product>, Failure> {
    // In a name such as "tag_link_exists!: bool", `!` says that the column is never NULL and `?`
    // that it can be, where sqlx can't tell by itself.
    let rows = sqlx::query_as!(
        Row,
        r#"
        SELECT
            product.id AS "id!",
            product.display_name,
            product.filament_type,
            product.color_rgba,
            product.material_id,
            product.variant_id,
            product.low_stock_threshold,
            product.nearly_out_pct,
            product.almost_gone_pct,
            product.default_price_minor,
            product.provisional AS "provisional: bool",
            product.from_ams AS "from_ams: bool",
            product.from_catalog AS "from_catalog: bool",

            product.catalog_manual_uuid IS NOT NULL AS "linked_by_hand!: bool",
            user.username AS "linked_by_user?",
            machine_token.name AS "linked_by_token?",
            product.catalog_manual_at AS "linked_at: Time",
            product.catalog_manual_line AS was_line,
            product.catalog_manual_name AS was_name,
            tag_color.uuid IS NOT NULL AS "tag_link_exists!: bool",
            color.uuid AS "color_uuid?",
            color.name AS "color_name?",
            catalog_filament.name AS "color_line?",
            color.color_hex AS "color_hex?",
            color.extra_hexes AS "color_extra_hexes?: String",
            -- Only if all of the color's sizes have the same one.
            (SELECT min(article_number) FROM catalog_size WHERE variant_uuid = color.uuid
             HAVING count(DISTINCT article_number) = 1) AS "bambu_code?: String"
        FROM product
        LEFT JOIN user ON user.id = product.catalog_manual_by
        LEFT JOIN machine_token ON machine_token.id = product.catalog_manual_token_id
        LEFT JOIN catalog_variant AS tag_color ON tag_color.uuid = product.catalog_auto_uuid
        -- The link made by hand counts, even to a color that has left the catalog.
        LEFT JOIN catalog_variant AS color
            ON color.uuid = coalesce(product.catalog_manual_uuid, product.catalog_auto_uuid)
        LEFT JOIN catalog_filament ON catalog_filament.uuid = color.filament_uuid
        WHERE ?1 IS NULL OR product.id IN (SELECT value FROM json_each(?1))
        ORDER BY product.id
        "#,
        ids
    )
    .fetch_all(database)
    .await?;
    rows.into_iter().map(product).collect()
}

fn product(row: Row) -> Result<Product, Failure> {
    let catalog_link = catalog_link(&row)?;
    Ok(Product {
        id: row.id,
        display_name: row.display_name,
        filament_type: row.filament_type,
        color_rgba: row.color_rgba,
        material_id: row.material_id,
        variant_id: row.variant_id,
        low_stock_threshold: row.low_stock_threshold,
        nearly_out_pct: row.nearly_out_pct,
        almost_gone_pct: row.almost_gone_pct,
        default_price_minor: row.default_price_minor,
        provisional: row.provisional,
        from_ams: row.from_ams,
        from_catalog: row.from_catalog,
        catalog_link,
    })
}

fn catalog_link(row: &Row) -> Result<Option<CatalogLink>, Failure> {
    let in_catalog = row.color_uuid.is_some();
    if !row.linked_by_hand && !in_catalog {
        return Ok(None);
    }
    let mut link = CatalogLink {
        uuid: row.color_uuid.clone(),
        name: row.color_name.clone(),
        line: row.color_line.clone(),
        hexes: hexes(row)?,
        bambu_code: row.bambu_code.clone(),
        how: "tag",
        in_catalog,
        linked_by: None,
        linked_at: None,
        was_line: None,
        was_name: None,
        tag_link_exists: row.tag_link_exists,
    };
    if row.linked_by_hand {
        link.how = "hand";
        link.linked_by = Some(made_by(
            row.linked_by_user.as_deref(),
            row.linked_by_token.as_deref(),
        ));
        link.linked_at = row.linked_at;
        if !in_catalog {
            link.was_line = row.was_line.clone();
            link.was_name = row.was_name.clone();
        }
    }
    Ok(Some(link))
}

/// The color's hexes, the main one first. The others are stored as a JSON list.
fn hexes(row: &Row) -> Result<Option<Vec<String>>, Failure> {
    let (Some(main), Some(others)) = (&row.color_hex, &row.color_extra_hexes) else {
        return Ok(None);
    };
    let others: Vec<String> = serde_json::from_str(others)
        .map_err(|error| Failure::broken("a catalog color's hexes", error))?;
    Ok(Some([vec![main.clone()], others].concat()))
}
