//! Which catalog color a product is (ADR-0016).
//!
//! A link is worked out from the product's tag, or made by a person, which counts more. The
//! tag's material and variant give one entry of BambuStudio's list of colors, that has a Bambu
//! code, and the one catalog color that is sold under this code is the product's. If any of these
//! is missing, or there are two, there is no link: names are never compared.
//!
//! The Python server reads the links in `services/catalog_links.py`, and links the products that
//! its MCP tools and print requests make from the catalog. A change to what both do is made in
//! both.

use axum::http::StatusCode;
use sqlx::SqliteConnection;

use crate::answers::Failure;
use crate::callers::Caller;
use crate::stock::Change;

/// A product's catalog color.
pub struct Color {
    pub name: String,
    pub line: String,
}

/// The color that a product is linked to, if it is in the catalog. A link made by hand to one
/// that has left it counts too: the tag's isn't used instead.
pub async fn color_of(
    database: &mut SqliteConnection,
    product: i64,
) -> Result<Option<Color>, Failure> {
    let color = sqlx::query_as!(
        Color,
        "SELECT color.name, line.name AS line
         FROM product
         JOIN catalog_variant AS color ON color.uuid = coalesce(catalog_manual_uuid, catalog_auto_uuid)
         JOIN catalog_filament AS line ON line.uuid = color.filament_uuid
         WHERE product.id = ?",
        product
    )
    .fetch_optional(database)
    .await?;
    Ok(color)
}

/// The catalog color that a tag's material and variant give.
pub async fn color_of_tag(
    database: &mut SqliteConnection,
    material: &str,
    variant: &str,
) -> Result<Option<String>, Failure> {
    // A tag's variant is its material without the GF, and BambuStudio's code for the color:
    // GFA00 and K0 are on the tag as GFA00 and A00-K0.
    let short = material.strip_prefix("GF").unwrap_or(material);
    let color = variant.strip_prefix(short);
    let Some(color) = color.and_then(|rest| rest.strip_prefix('-')) else {
        return Ok(None);
    };
    let codes = sqlx::query_scalar!(
        "SELECT bambu_code FROM bambu_color_code WHERE filament_id = ? AND color_code = ?",
        material,
        color
    )
    .fetch_all(&mut *database)
    .await?;
    let [code] = &codes[..] else {
        return Ok(None);
    };
    // A color whose sizes have several codes has none.
    let mut colors = sqlx::query_scalar!(
        r#"SELECT variant_uuid AS "color!" FROM catalog_size WHERE article_number IS NOT NULL
           GROUP BY variant_uuid
           HAVING count(DISTINCT article_number) = 1 AND min(article_number) = ?"#,
        code
    )
    .fetch_all(database)
    .await?;
    let first = colors.pop();
    Ok(first.filter(|_| colors.is_empty()))
}

/// Work out the link of a product from the tag it has now.
pub async fn link_to_tag(change: &mut Change, product: i64) -> Result<(), Failure> {
    let tag = sqlx::query!(
        "SELECT material_id, variant_id FROM product WHERE id = ? AND NOT provisional",
        product
    )
    .fetch_optional(&mut **change)
    .await?;
    let color = match tag.map(|tag| (tag.material_id, tag.variant_id)) {
        Some((Some(material), Some(variant))) => color_of_tag(change, &material, &variant).await?,
        _ => None,
    };
    sqlx::query!(
        "UPDATE product SET catalog_auto_uuid = ? WHERE id = ?",
        color,
        product
    )
    .execute(&mut **change)
    .await?;
    change.stock_changed();
    Ok(())
}

/// Work out the link of every product again, after a sync changed the catalog. A link made by hand
/// stays, but one to a color that OFDB merged into another moves to that one.
///
/// Every product may have another color now, also one whose link stayed: the color may have left
/// the catalog.
pub async fn link_all_again(change: &mut Change) -> Result<(), Failure> {
    sqlx::query!("UPDATE product SET catalog_auto_uuid = NULL")
        .execute(&mut **change)
        .await?;
    // The rule of `color_of_tag`, for every tag at once.
    sqlx::query!(
        "WITH entry AS (
             SELECT filament_id AS material,
                    CASE WHEN substr(filament_id, 1, 2) = 'GF' THEN substr(filament_id, 3)
                         ELSE filament_id END || '-' || color_code AS variant,
                    min(bambu_code) AS code
             FROM bambu_color_code GROUP BY filament_id, color_code HAVING count(*) = 1
         ), coded AS (
             SELECT variant_uuid, min(article_number) AS code
             FROM catalog_size WHERE article_number IS NOT NULL
             GROUP BY variant_uuid HAVING count(DISTINCT article_number) = 1
         ), color AS (
             SELECT code, min(variant_uuid) AS uuid FROM coded GROUP BY code HAVING count(*) = 1
         )
         UPDATE product SET catalog_auto_uuid = color.uuid
         FROM entry JOIN color ON color.code = entry.code
         WHERE product.material_id = entry.material AND product.variant_id = entry.variant
           AND NOT product.provisional"
    )
    .execute(&mut **change)
    .await?;
    sqlx::query!(
        "UPDATE product SET catalog_manual_uuid = merged.uuid
         FROM (
             SELECT json_each.value AS old, min(uuid) AS uuid
             FROM catalog_variant, json_each(moved_from)
             GROUP BY json_each.value HAVING count(*) = 1
         ) AS merged
         WHERE catalog_manual_uuid = merged.old
           AND NOT EXISTS (SELECT 1 FROM catalog_variant WHERE uuid = merged.old)"
    )
    .execute(&mut **change)
    .await?;
    // What the color is called now, for when it leaves the catalog.
    sqlx::query!(
        "UPDATE product SET catalog_manual_line = line.name, catalog_manual_name = color.name
         FROM catalog_variant AS color
         JOIN catalog_filament AS line ON line.uuid = color.filament_uuid
         WHERE color.uuid = product.catalog_manual_uuid"
    )
    .execute(&mut **change)
    .await?;
    change.stock_changed();
    Ok(())
}

/// A product with its catalog color.
pub struct Colored {
    pub id: i64,
    pub color_rgba: String,
    pub color: Color,
}

/// Every product that is linked to a color in the catalog.
pub async fn linked(database: &mut SqliteConnection) -> Result<Vec<Colored>, Failure> {
    let products = sqlx::query!(
        r#"SELECT product.id AS "id!", color_rgba, color.name, line.name AS line
           FROM product
           JOIN catalog_variant AS color
               ON color.uuid = coalesce(catalog_manual_uuid, catalog_auto_uuid)
           JOIN catalog_filament AS line ON line.uuid = color.filament_uuid"#
    )
    .fetch_all(database)
    .await?;
    let products = products.into_iter().map(|product| Colored {
        id: product.id,
        color_rgba: product.color_rgba,
        color: Color {
            name: product.name,
            line: product.line,
        },
    });
    Ok(products.collect())
}

/// The product that a catalog color is linked to: the oldest, if tags gave it to several. A color
/// that OFDB merged into another is that other one.
pub async fn product_of(
    database: &mut SqliteConnection,
    color: &str,
) -> Result<Option<i64>, Failure> {
    let moved_to = sqlx::query_scalar!(
        "SELECT uuid FROM catalog_variant, json_each(moved_from)
         WHERE json_each.value = ?1
           AND NOT EXISTS (SELECT 1 FROM catalog_variant WHERE uuid = ?1)",
        color
    )
    .fetch_all(&mut *database)
    .await?;
    let color = match &moved_to[..] {
        [new] => new,
        _ => color,
    };
    let products = products_of(database, color).await?;
    Ok(products.first().map(|product| product.id))
}

/// A product that is linked to a color.
pub struct Linked {
    pub id: i64,
    pub from_catalog: bool,
    name: String,
}

/// Every product that is linked to a catalog color, the oldest first. None if the color isn't in
/// the catalog.
pub async fn products_of(
    database: &mut SqliteConnection,
    color: &str,
) -> Result<Vec<Linked>, Failure> {
    let products = sqlx::query_as!(
        Linked,
        r#"SELECT id AS "id!", from_catalog AS "from_catalog: bool", display_name AS name
           FROM product
           WHERE coalesce(catalog_manual_uuid, catalog_auto_uuid) = ?1
             AND EXISTS (SELECT 1 FROM catalog_variant WHERE uuid = ?1)
           ORDER BY created_at, id"#,
        color
    )
    .fetch_all(database)
    .await?;
    Ok(products)
}

/// Link a product to a catalog color by hand. No other product may have it.
pub async fn link_by_hand(
    change: &mut Change,
    product: i64,
    color: &str,
    caller: &Caller,
) -> Result<(), Failure> {
    let refused = |why| Failure::RefusedWith(StatusCode::UNPROCESSABLE_ENTITY, why);
    let linked = products_of(change, color).await?;
    if let Some(other) = linked.iter().find(|other| other.id != product) {
        let why = format!("{} is already linked to that color.", other.name);
        return Err(refused(why));
    }
    let (user, token, now) = (caller.user_id(), caller.token_id(), change.now.stored());
    // What the color is called is kept too, for when it leaves the catalog.
    let done = sqlx::query!(
        "UPDATE product SET catalog_manual_uuid = color.uuid, catalog_manual_by = ?,
             catalog_manual_token_id = ?, catalog_manual_at = ?,
             catalog_manual_line = line.name, catalog_manual_name = color.name
         FROM catalog_variant AS color
         JOIN catalog_filament AS line ON line.uuid = color.filament_uuid
         WHERE product.id = ? AND color.uuid = ?",
        user,
        token,
        now,
        product,
        color
    )
    .execute(&mut **change)
    .await?;
    if done.rows_affected() == 0 {
        return Err(refused("no such catalog color".to_owned()));
    }
    change.stock_changed();
    Ok(())
}

/// Remove the link made by hand, so the tag's counts again.
pub async fn unlink_by_hand(change: &mut Change, product: i64) -> Result<(), Failure> {
    sqlx::query!(
        "UPDATE product SET catalog_manual_uuid = NULL, catalog_manual_by = NULL,
             catalog_manual_token_id = NULL, catalog_manual_at = NULL,
             catalog_manual_line = NULL, catalog_manual_name = NULL
         WHERE id = ?",
        product
    )
    .execute(&mut **change)
    .await?;
    change.stock_changed();
    Ok(())
}

/// Give a product the link that was made by hand to another, if that one has one.
pub async fn take_link(change: &mut Change, product: i64, other: i64) -> Result<(), Failure> {
    let taken = sqlx::query!(
        "UPDATE product SET catalog_manual_uuid = other.catalog_manual_uuid,
             catalog_manual_by = other.catalog_manual_by,
             catalog_manual_token_id = other.catalog_manual_token_id,
             catalog_manual_at = other.catalog_manual_at,
             catalog_manual_line = other.catalog_manual_line,
             catalog_manual_name = other.catalog_manual_name
         FROM product AS other
         WHERE product.id = ? AND other.id = ? AND other.catalog_manual_uuid IS NOT NULL",
        product,
        other
    )
    .execute(&mut **change)
    .await?;
    if taken.rows_affected() > 0 {
        unlink_by_hand(change, other).await?;
    }
    Ok(())
}
