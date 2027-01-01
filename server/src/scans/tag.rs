//! Which product and spool a tag belongs to.
//!
//! A tag of a product that nobody scanned before may still belong to one that is there: the AMS
//! may have seen the spool first, or a person may have added it by hand or from the catalog.

use sqlx::SqliteConnection;

use super::answer::name_of_tag;
use crate::answers::Failure;
use crate::decoder::TagRecord;
use crate::products::{links, names};
use crate::python;
use crate::shopping_list::duplicates::{self, Made};
use crate::spools::grams;
use crate::stock::Change;

/// The spool with this tag's tray UID, and its product.
pub async fn find_spool(
    database: &mut SqliteConnection,
    tag: &TagRecord,
) -> Result<Option<(i64, i64)>, Failure> {
    let spool = sqlx::query!(
        r#"SELECT id AS "id!", product_id FROM spool WHERE tray_uid = ?"#,
        tag.tray_uid
    )
    .fetch_optional(database)
    .await?;
    Ok(spool.map(|spool| (spool.id, spool.product_id)))
}

/// The product that the tag is of. If none has its material, variant and color, it is the one
/// that waits for a tag to be filled in from: that of the tag's spool, which `spool_product` is,
/// or else the only one that fits.
pub async fn find_product(
    database: &mut SqliteConnection,
    tag: &TagRecord,
    spool_product: Option<i64>,
) -> Result<Option<i64>, Failure> {
    let known = sqlx::query_scalar!(
        "SELECT id FROM product WHERE material_id = ? AND variant_id = ? AND color_rgba = ?",
        tag.material_id,
        tag.variant_id,
        tag.color_rgba
    )
    .fetch_optional(&mut *database)
    .await?;
    if known.is_some() {
        return Ok(known);
    }
    let of_spool = sqlx::query_scalar!(
        r#"SELECT id AS "id!" FROM product WHERE id = ? AND provisional"#,
        spool_product
    )
    .fetch_optional(&mut *database)
    .await?;
    if of_spool.is_some() {
        return Ok(of_spool);
    }
    // The AMS saw it.
    let from_ams = sqlx::query_scalar!(
        r#"SELECT id AS "id!" FROM product
           WHERE provisional AND from_ams AND material_id = ? AND upper(color_rgba) = ?"#,
        tag.material_id,
        tag.color_rgba
    )
    .fetch_all(&mut *database)
    .await?;
    if let [product] = from_ams[..] {
        return Ok(Some(product));
    }
    // Added by hand, with a spool that has no tag yet.
    let by_hand = sqlx::query_scalar!(
        r#"SELECT DISTINCT product.id AS "id!"
           FROM product JOIN spool ON spool.product_id = product.id
           WHERE provisional AND tray_uid IS NULL
             AND upper(filament_type) IN (upper(?), upper(?)) AND upper(color_rgba) = ?"#,
        tag.filament_type,
        tag.detailed_filament_type,
        tag.color_rgba
    )
    .fetch_all(&mut *database)
    .await?;
    if let [product] = by_hand[..] {
        return Ok(Some(product));
    }
    // Put on the shopping list from the catalog.
    let color = links::color_of_tag(database, &tag.material_id, &tag.variant_id).await?;
    let Some(color) = color else { return Ok(None) };
    let mut from_catalog = links::products_of(database, &color).await?;
    from_catalog.retain(|product| product.from_catalog);
    Ok(match &from_catalog[..] {
        [product] => Some(product.id),
        _ => None,
    })
}

/// The spool of a product that was added by hand first, of those that have no tag yet.
pub async fn oldest_placeholder(
    database: &mut SqliteConnection,
    product: i64,
) -> Result<Option<i64>, Failure> {
    let spool = sqlx::query_scalar!(
        r#"SELECT id AS "id!" FROM spool
           WHERE product_id = ? AND tray_uid IS NULL AND state IS NOT NULL
           ORDER BY received_at, id LIMIT 1"#,
        product
    )
    .fetch_optional(database)
    .await?;
    Ok(spool)
}

/// The product to record the scan on: the one that was found, filled in from the tag if it
/// waited for that, or else a new one.
pub async fn product_for(
    change: &mut Change,
    tag: &TagRecord,
    found: Option<i64>,
    cutoff: f64,
) -> Result<i64, Failure> {
    let Some(id) = found else {
        let id = make_product(change, tag).await?;
        link_and_name(change, id, &tag.color_rgba).await?;
        let made = Made {
            id,
            material: &tag.material_id,
            variant: &tag.variant_id,
            color_rgba: &tag.color_rgba,
        };
        duplicates::detect(change, &made, cutoff).await?;
        return Ok(id);
    };
    let before = sqlx::query!(
        r#"SELECT provisional AS "provisional: bool", color_rgba FROM product WHERE id = ?"#,
        id
    )
    .fetch_one(&mut **change)
    .await?;
    if !before.provisional {
        return Ok(id);
    }
    let was_linked = links::color_of(change, id).await?.is_some();
    sqlx::query!(
        "UPDATE product SET material_id = ?, variant_id = ?, color_rgba = ?, provisional = FALSE,
             from_catalog = FALSE WHERE id = ?",
        tag.material_id,
        tag.variant_id,
        tag.color_rgba,
        id
    )
    .execute(&mut **change)
    .await?;
    if was_linked {
        links::link_to_tag(change, id).await?;
    } else {
        link_and_name(change, id, &before.color_rgba).await?;
    }
    Ok(id)
}

async fn make_product(change: &mut Change, tag: &TagRecord) -> Result<i64, Failure> {
    let (name, now) = (name_of_tag(tag), change.now.stored());
    let id = sqlx::query_scalar!(
        r#"INSERT INTO product (material_id, variant_id, filament_type, color_rgba, display_name,
                                low_stock_threshold, provisional, created_at)
           VALUES (?, ?, ?, ?, ?, 0, FALSE, ?) RETURNING id AS "id!""#,
        tag.material_id,
        tag.variant_id,
        tag.filament_type,
        tag.color_rgba,
        name,
        now
    )
    .fetch_one(&mut **change)
    .await?;
    Ok(id)
}

/// Link a product that had no catalog color to its tag's, and call it what the catalog does, if
/// its name is still the default one for the color `color_rgba`.
async fn link_and_name(change: &mut Change, product: i64, color_rgba: &str) -> Result<(), Failure> {
    links::link_to_tag(change, product).await?;
    if let Some(color) = links::color_of(change, product).await? {
        names::name_after(change, product, color_rgba, &color).await?;
    }
    Ok(())
}

/// The spool to record the scan on.
pub async fn spool_for(
    change: &mut Change,
    tag: &TagRecord,
    found: Option<(i64, i64)>,
    placeholder: Option<i64>,
    product: i64,
) -> Result<i64, Failure> {
    match (found, placeholder) {
        (Some((spool, spool_product)), _) => {
            if spool_product != product {
                move_to(change, spool, product, spool_product).await?;
            }
            Ok(spool)
        }
        (None, Some(spool)) => {
            sqlx::query!(
                "UPDATE spool SET tray_uid = ? WHERE id = ?",
                tag.tray_uid,
                spool
            )
            .execute(&mut **change)
            .await?;
            Ok(spool)
        }
        (None, None) => {
            let now = change.now.stored();
            let spool = sqlx::query_scalar!(
                r#"INSERT INTO spool (tray_uid, product_id, created_at) VALUES (?, ?, ?)
                   RETURNING id AS "id!""#,
                tag.tray_uid,
                product,
                now
            )
            .fetch_one(&mut **change)
            .await?;
            Ok(spool)
        }
    }
}

/// The AMS guessed the spool's product, and the tag knows better. A product that was only that
/// guess, and has no spools left, is removed.
async fn move_to(
    change: &mut Change,
    spool: i64,
    product: i64,
    previous: i64,
) -> Result<(), Failure> {
    sqlx::query!(
        "UPDATE spool SET product_id = ? WHERE id = ?",
        product,
        spool
    )
    .execute(&mut **change)
    .await?;
    sqlx::query!(
        "DELETE FROM product WHERE id = ?1 AND provisional
         AND NOT EXISTS (SELECT 1 FROM spool WHERE product_id = ?1)",
        previous
    )
    .execute(&mut **change)
    .await?;
    Ok(())
}

/// Keep what was read from a tag, with its spool. `blocks` are the tag's, in upper case.
pub async fn keep(
    change: &mut Change,
    tag: &TagRecord,
    blocks: &[String],
    spool: i64,
) -> Result<(), Failure> {
    let known = sqlx::query!(
        r#"SELECT id AS "id!", spool_id FROM tag WHERE uid = ?"#,
        tag.tag_uid
    )
    .fetch_optional(&mut **change)
    .await?;
    let blocks = python::json(&blocks.into());
    let decoded =
        serde_json::to_value(tag).map_err(|error| Failure::broken("a tag's fields", error))?;
    let decoded = python::json(&decoded);
    let newly_linked = known.as_ref().and_then(|tag| tag.spool_id) != Some(spool);
    match known {
        Some(known) => {
            sqlx::query!(
                "UPDATE tag SET spool_id = ?, raw_blocks = ?, decoded_json = ?,
                     decoder_version = ? WHERE id = ?",
                spool,
                blocks,
                decoded,
                tag.decoder_version,
                known.id
            )
            .execute(&mut **change)
            .await?;
        }
        None => {
            let now = change.now.stored();
            sqlx::query!(
                "INSERT INTO tag
                     (uid, spool_id, raw_blocks, decoded_json, decoder_version, first_seen_at)
                 VALUES (?, ?, ?, ?, ?, ?)",
                tag.tag_uid,
                spool,
                blocks,
                decoded,
                tag.decoder_version,
                now
            )
            .execute(&mut **change)
            .await?;
        }
    }
    if newly_linked {
        grams::take_from_tag(change, spool, tag.spool_weight_g.into()).await?;
    }
    Ok(())
}

/// Keep a tag that couldn't be read, by its UID, for a person to look at. What is already known
/// about it stays.
pub async fn keep_unread(
    change: &mut Change,
    uid: &str,
    blocks: Option<&[String]>,
) -> Result<(), Failure> {
    // Nothing read is stored as a JSON null.
    let blocks = blocks.map_or("null".to_owned(), |blocks| python::json(&blocks.into()));
    let now = change.now.stored();
    sqlx::query!(
        "INSERT INTO tag (uid, raw_blocks, first_seen_at) VALUES (?, ?, ?)
         ON CONFLICT (uid) DO NOTHING",
        uid,
        blocks,
        now
    )
    .execute(&mut **change)
    .await?;
    Ok(())
}
