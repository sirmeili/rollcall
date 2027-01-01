//! What the AMS reports does to the spools and to the printer's slots.
//!
//! - A tray UID that is new becomes a spool, opened by the AMS, and flagged for review. It is of
//!   the one product that has the tray's material and color, or else of a new provisional product
//!   made from the AMS. That keeps the tray's material, so that a tag scanned later can fill it in.
//! - A known spool that is sealed, or whose state nobody knows, is opened by the AMS, once: an
//!   undone Opened of the AMS is not added again.
//! - A new remaining percent is kept, and sets the grams left, over any figure by hand. More than
//!   nothing brings back a dismissed "Likely empty".
//! - Each slot keeps what is in it, for the pages that show where a spool is.

use serde_json::json;

use super::report::{Slot, Tray};
use crate::answers::Failure;
use crate::events::log::{By, New, Source, append};
use crate::events::replay::Action;
use crate::products::names::default_name;
use crate::spools::grams::{give_weight, set_from_percentage};
use crate::stock::Change;

/// What a provisional product is when the tray doesn't say.
const UNKNOWN_FILAMENT: &str = "Unknown";
const UNKNOWN_COLOR: &str = "00000000";

/// A slot as stored.
struct Stored {
    id: i64,
    unit: i64,
    tray: i64,
    tray_uuid: Option<String>,
    spool_id: Option<i64>,
    filament_type: Option<String>,
    color_rgba: Option<String>,
    remaining_pct: Option<i64>,
}

/// Bring the printer's slots and their spools up to date with every slot of its AMS.
pub async fn ingest(
    change: &mut Change,
    printer: i64,
    name: &str,
    trays: &[(Slot, Tray)],
) -> Result<(), Failure> {
    let mut stored = sqlx::query_as!(
        Stored,
        r#"SELECT id AS "id!", ams_index AS unit, tray_index AS tray, tray_uuid, spool_id,
                  filament_type, color_rgba, remaining_pct
           FROM printer_slot WHERE printer_id = ? ORDER BY ams_index, tray_index"#,
        printer
    )
    .fetch_all(&mut **change)
    .await?;
    let now = change.now.stored();
    for (slot, tray) in trays {
        let spool = match &tray.tray_uuid {
            Some(uid) => Some(track_spool(change, printer, name, *slot, uid, tray).await?),
            None => None,
        };
        let known = stored
            .iter()
            .position(|row| (row.unit, row.tray) == (slot.unit, slot.tray));
        let Some(known) = known.map(|at| stored.remove(at)) else {
            sqlx::query!(
                "INSERT INTO printer_slot (printer_id, ams_index, tray_index, tray_uuid, spool_id,
                                           filament_type, color_rgba, remaining_pct, updated_at)
                 VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?)",
                printer,
                slot.unit,
                slot.tray,
                tray.tray_uuid,
                spool,
                tray.filament_type,
                tray.color_rgba,
                tray.remaining_pct,
                now
            )
            .execute(&mut **change)
            .await?;
            continue;
        };
        let same = known.tray_uuid == tray.tray_uuid
            && known.spool_id == spool
            && known.filament_type == tray.filament_type
            && known.color_rgba == tray.color_rgba
            && known.remaining_pct == tray.remaining_pct;
        if !same {
            sqlx::query!(
                "UPDATE printer_slot
                 SET tray_uuid = ?, spool_id = ?, filament_type = ?, color_rgba = ?,
                     remaining_pct = ?, updated_at = ?
                 WHERE id = ?",
                tray.tray_uuid,
                spool,
                tray.filament_type,
                tray.color_rgba,
                tray.remaining_pct,
                now,
                known.id
            )
            .execute(&mut **change)
            .await?;
        }
    }
    // Their AMS unit is no longer reported.
    for gone in stored {
        sqlx::query!("DELETE FROM printer_slot WHERE id = ?", gone.id)
            .execute(&mut **change)
            .await?;
    }
    Ok(())
}

/// The spool with this tray UID, which is made if it is new.
async fn track_spool(
    change: &mut Change,
    printer: i64,
    name: &str,
    slot: Slot,
    uid: &str,
    tray: &Tray,
) -> Result<i64, Failure> {
    let found = sqlx::query!(
        r#"SELECT id AS "id!", state, remaining_pct,
                  EXISTS (SELECT * FROM event
                          WHERE spool_id = spool.id AND type = 'opened' AND source = 'ams')
                      AS "opened_by_ams!: bool"
           FROM spool WHERE tray_uid = ?"#,
        uid
    )
    .fetch_optional(&mut **change)
    .await?;
    let by = By {
        source: Source::Ams,
        device_id: None,
        user_id: None,
        token_id: None,
    };
    let at = change.now;
    let opened = |flag| {
        let mut new = New::of(Action::Opened, at.into())?;
        new.payload = json!({"printer_id": printer, "ams": slot.unit, "tray": slot.tray});
        new.flag = flag;
        Ok::<_, Failure>(new)
    };
    let (spool, remaining) = match found {
        None => {
            let product = product_for(change, tray).await?;
            let now = change.now.stored();
            let spool = sqlx::query_scalar!(
                r#"INSERT INTO spool (tray_uid, product_id, created_at) VALUES (?, ?, ?)
                   RETURNING id AS "id!""#,
                uid,
                product,
                now
            )
            .fetch_one(&mut **change)
            .await?;
            give_weight(change, spool).await?;
            let new = opened(true)?;
            append(change, spool, &by, new).await?;
            eprintln!("rollcall: new spool {spool} first seen in {name}");
            (spool, None)
        }
        Some(found) => {
            let unopened = found.state.as_deref().is_none_or(|state| state == "sealed");
            if unopened && !found.opened_by_ams {
                let new = opened(false)?;
                append(change, found.id, &by, new).await?;
                eprintln!("rollcall: spool {} opened in {name}", found.id);
            }
            (found.id, found.remaining_pct)
        }
    };
    if let Some(percent) = tray.remaining_pct
        && remaining != Some(percent)
    {
        sqlx::query!(
            "UPDATE spool SET remaining_pct = ?,
                 likely_empty_dismissed_at = iif(? > 0, NULL, likely_empty_dismissed_at)
             WHERE id = ?",
            percent,
            percent,
            spool
        )
        .execute(&mut **change)
        .await?;
        set_from_percentage(change, spool).await?;
    }
    Ok(spool)
}

/// The one product with the tray's material and color, or else a new provisional one.
async fn product_for(change: &mut Change, tray: &Tray) -> Result<i64, Failure> {
    if let (Some(material), Some(color)) = (&tray.material_id, &tray.color_rgba) {
        let products = sqlx::query_scalar!(
            r#"SELECT id AS "id!" FROM product WHERE material_id = ? AND color_rgba = ? LIMIT 2"#,
            material,
            color
        )
        .fetch_all(&mut **change)
        .await?;
        if let [product] = products[..] {
            return Ok(product);
        }
    }
    let color = tray.color_rgba.as_deref().unwrap_or(UNKNOWN_COLOR);
    let filament = tray.filament_type.as_deref().unwrap_or(UNKNOWN_FILAMENT);
    let kind = tray.sub_brand.as_deref().unwrap_or(filament);
    let name = default_name(kind, color);
    let now = change.now.stored();
    let product = sqlx::query_scalar!(
        r#"INSERT INTO product (material_id, filament_type, color_rgba, display_name,
                                low_stock_threshold, provisional, from_ams, created_at)
           VALUES (?, ?, ?, ?, 0, TRUE, TRUE, ?) RETURNING id AS "id!""#,
        tray.material_id,
        filament,
        color,
        name,
        now
    )
    .fetch_one(&mut **change)
    .await?;
    Ok(product)
}
