//! A spool as the list shows it, and reading it from the database.

use serde::Serialize;
use serde_json::json;
use sqlx::SqliteConnection;

use crate::answers::Failure;
use crate::products::{CatalogLink, Product};
use crate::times::Time;

#[derive(Serialize)]
pub struct Spool {
    id: i64,
    /// sealed, open, empty or unknown.
    state: String,
    product: Product,
    /// Added by hand, and not yet linked to a tag.
    placeholder: bool,
    location: Option<String>,
    remaining_pct: Option<i64>,
    net_weight_g: Option<i64>,
    grams_left_g: Option<i64>,
    /// Prices are in cents, or the currency's own smallest unit.
    spool_price_minor: Option<i64>,
    price_minor: Option<i64>,
    price_source: Option<&'static str>,
    received_at: Option<Time>,
    opened_at: Option<Time>,
    emptied_at: Option<Time>,
    ams_slot: Option<AmsSlot>,
}

#[derive(Serialize)]
struct AmsSlot {
    printer_id: i64,
    printer_name: String,
    ams_index: i64,
    tray_index: i64,
}

/// What the query below gives: a spool, with its product, that product's catalog color and the
/// AMS slot the spool is in.
struct Row {
    id: i64,
    state: String,
    tray_uid: Option<String>,
    location: Option<String>,
    remaining_pct: Option<i64>,
    net_weight_g: Option<i64>,
    grams_left_g: Option<i64>,
    spool_price_minor: Option<i64>,
    received_at: Option<Time>,
    opened_at: Option<Time>,
    emptied_at: Option<Time>,

    product_id: i64,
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

    printer_id: Option<i64>,
    printer_name: Option<String>,
    ams_index: Option<i64>,
    tray_index: Option<i64>,
}

/// Read the spools with these IDs, newest first.
pub async fn read(database: &mut SqliteConnection, ids: &[i64]) -> Result<Vec<Spool>, Failure> {
    let ids = json!(ids).to_string();
    // In a name such as "state!: String", `!` says that the column is never NULL and `?` that it
    // can be, where sqlx can't tell by itself.
    let rows = sqlx::query_as!(
        Row,
        r#"
        SELECT
            spool.id AS "id!",
            coalesce(spool.state, 'unknown') AS "state!: String",
            spool.tray_uid,
            spool.location,
            spool.remaining_pct,
            spool.net_weight_g,
            spool.grams_left_g,
            spool.spool_price_minor,
            spool.received_at AS "received_at: Time",
            spool.opened_at AS "opened_at: Time",
            spool.emptied_at AS "emptied_at: Time",

            product.id AS "product_id!",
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
             HAVING count(DISTINCT article_number) = 1) AS "bambu_code?: String",

            printer.id AS "printer_id?",
            printer.name AS "printer_name?",
            printer_slot.ams_index AS "ams_index?",
            printer_slot.tray_index AS "tray_index?"
        FROM spool
        JOIN product ON product.id = spool.product_id
        LEFT JOIN user ON user.id = product.catalog_manual_by
        LEFT JOIN machine_token ON machine_token.id = product.catalog_manual_token_id
        LEFT JOIN catalog_variant AS tag_color ON tag_color.uuid = product.catalog_auto_uuid
        -- The link made by hand counts, even to a color that has left the catalog.
        LEFT JOIN catalog_variant AS color
            ON color.uuid = coalesce(product.catalog_manual_uuid, product.catalog_auto_uuid)
        LEFT JOIN catalog_filament ON catalog_filament.uuid = color.filament_uuid
        -- Normally a spool is in one slot. If an old one lingers, the latest report counts.
        LEFT JOIN printer_slot ON printer_slot.id =
            (SELECT id FROM printer_slot AS slot WHERE slot.spool_id = spool.id
             ORDER BY slot.updated_at DESC, slot.id LIMIT 1)
        LEFT JOIN printer ON printer.id = printer_slot.printer_id
        WHERE spool.id IN (SELECT value FROM json_each(?))
        ORDER BY spool.id DESC
        "#,
        ids
    )
    .fetch_all(database)
    .await?;
    rows.into_iter().map(spool).collect()
}

fn spool(row: Row) -> Result<Spool, Failure> {
    let catalog_link = catalog_link(&row)?;
    let ams_slot = ams_slot(&row);
    let (price_minor, price_source) = price(&row);
    Ok(Spool {
        id: row.id,
        state: row.state,
        product: Product {
            id: row.product_id,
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
        },
        placeholder: row.tray_uid.is_none(),
        location: row.location,
        remaining_pct: row.remaining_pct,
        net_weight_g: row.net_weight_g,
        grams_left_g: row.grams_left_g,
        spool_price_minor: row.spool_price_minor,
        price_minor,
        price_source,
        received_at: row.received_at,
        opened_at: row.opened_at,
        emptied_at: row.emptied_at,
        ams_slot,
    })
}

/// The spool's own price, or else its product's, and which of them it is.
fn price(row: &Row) -> (Option<i64>, Option<&'static str>) {
    if row.spool_price_minor.is_some() {
        (row.spool_price_minor, Some("spool"))
    } else if row.default_price_minor.is_some() {
        (row.default_price_minor, Some("default"))
    } else {
        (None, None)
    }
}

fn ams_slot(row: &Row) -> Option<AmsSlot> {
    Some(AmsSlot {
        printer_id: row.printer_id?,
        printer_name: row.printer_name.clone()?,
        ams_index: row.ams_index?,
        tray_index: row.tray_index?,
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
        link.linked_by = Some(linked_by(row));
        link.linked_at = row.linked_at;
        if !in_catalog {
            link.was_line = row.was_line.clone();
            link.was_name = row.was_name.clone();
        }
    }
    Ok(Some(link))
}

/// The user or the machine token that made the link. Only a token could leave neither.
fn linked_by(row: &Row) -> String {
    let name = row.linked_by_user.as_ref().or(row.linked_by_token.as_ref());
    name.cloned().unwrap_or("a token".to_owned())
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
