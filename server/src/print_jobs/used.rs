//! What each print job used of each spool. It is kept with the job, and is no event (ADR-0019).
//!
//! There can be three figures for it, and the first of these counts:
//!
//! - What an Editor or Admin set by hand.
//! - The estimate, for a job of a print request: its share of what is held for the request
//!   (`print_requests/estimate.rs`).
//! - What the AMS measured, from the percents before and after.
//!
//! The AMS also tells how much is left on a spool that it measures. On any other spool, the job
//! lowers the grams left by the figure that counts, and a new figure changes them by the
//! difference.
//!
//! A job keeps the AMS's percent for the spool in each slot when it starts printing from it
//! (`start_percent`), and the figure from the AMS is worked out when the job ends (`measure`).

use std::collections::HashMap;

use serde::Serialize;
use serde_json::json;
use sqlx::SqliteConnection;

use crate::answers::Failure;
use crate::stock::Change;
use crate::times::Time;

/// The figures for one spool.
#[derive(Serialize)]
pub struct Figures {
    /// The figure that counts. None: there is none.
    used_g: Option<i64>,
    /// Which one that is: admin, estimate, ams or unknown.
    source: &'static str,
    /// As it was measured, so it can be negative.
    ams_g: Option<i64>,
    estimate_g: Option<i64>,
    /// Who set it by hand.
    corrected_by: Option<String>,
    corrected_at: Option<Time>,
}

/// The figure that counts, and where it is from.
fn counts(
    by_hand: Option<i64>,
    estimate: Option<i64>,
    ams: Option<i64>,
) -> (Option<i64>, &'static str) {
    match (by_hand, estimate, ams) {
        (Some(grams), _, _) => (Some(grams), "admin"),
        (_, Some(grams), _) => (Some(grams), "estimate"),
        // The AMS only knows whole percents, so it can seem that less than nothing was used.
        (_, _, Some(grams)) => (Some(grams.max(0)), "ams"),
        _ => (None, "unknown"),
    }
}

/// An AMS slot that a job printed from.
#[derive(Serialize)]
pub struct Slot {
    ams_index: i64,
    tray_index: i64,
    /// None: nobody knows which spool was in it.
    spool_id: Option<i64>,
    product_name: Option<String>,
    color_rgba: Option<String>,
    usage: Option<SlotUse>,
}

#[derive(Serialize)]
struct SlotUse {
    spool_id: i64,
    #[serde(flatten)]
    figures: Figures,
}

/// What a job used of a spool.
#[derive(Serialize)]
pub struct SpoolUse {
    spool_id: i64,
    product_name: String,
    color_rgba: String,
    #[serde(flatten)]
    figures: Figures,
}

impl SpoolUse {
    fn of(slot: Slot) -> Option<Self> {
        let usage = slot.usage?;
        Some(Self {
            spool_id: usage.spool_id,
            product_name: slot.product_name?,
            color_rgba: slot.color_rgba?,
            figures: usage.figures,
        })
    }
}

/// The slots that each of these jobs printed from, by job. A job without any isn't there.
pub async fn slots(
    database: &mut SqliteConnection,
    jobs: &[i64],
) -> Result<HashMap<i64, Vec<Slot>>, Failure> {
    let jobs = json!(jobs).to_string();
    let rows = sqlx::query!(
        r#"SELECT print_job_id, slot.ams_index, slot.tray_index, spool_id,
                  display_name AS "product_name?", color_rgba AS "color_rgba?", ams_g, estimate_g,
                  admin_g, username AS "corrected_by?", admin_at AS "corrected_at: Time"
           FROM print_job_slot AS slot
           LEFT JOIN spool ON spool.id = spool_id
           LEFT JOIN product ON product.id = product_id
           LEFT JOIN user ON user.id = admin_by_id
           WHERE print_job_id IN (SELECT value FROM json_each(?))
           ORDER BY slot.ams_index, slot.tray_index"#,
        jobs
    )
    .fetch_all(database)
    .await?;
    let mut slots: HashMap<i64, Vec<Slot>> = HashMap::new();
    for row in rows {
        let (used_g, source) = counts(row.admin_g, row.estimate_g, row.ams_g);
        let figures = Figures {
            used_g,
            source,
            ams_g: row.ams_g,
            estimate_g: row.estimate_g,
            corrected_by: row.corrected_by,
            corrected_at: row.corrected_at,
        };
        slots.entry(row.print_job_id).or_default().push(Slot {
            ams_index: row.ams_index,
            tray_index: row.tray_index,
            spool_id: row.spool_id,
            product_name: row.product_name,
            color_rgba: row.color_rgba,
            usage: row.spool_id.map(|spool_id| SlotUse { spool_id, figures }),
        });
    }
    Ok(slots)
}

/// What each of these jobs used of each spool, by job.
pub async fn spools_used(
    database: &mut SqliteConnection,
    jobs: &[i64],
) -> Result<HashMap<i64, Vec<SpoolUse>>, Failure> {
    let slots = slots(database, jobs).await?;
    let used = slots.into_iter().map(|(job, slots)| {
        let used = slots.into_iter().filter_map(SpoolUse::of);
        (job, used.collect())
    });
    Ok(used.collect())
}

/// The spool in a printer's AMS slot now, and the percent that the AMS gives for it, for a job that
/// starts printing from it.
pub async fn start_percent(
    database: &mut SqliteConnection,
    printer: i64,
    unit: i64,
    tray: i64,
) -> Result<(Option<i64>, Option<i64>), Failure> {
    let loaded = sqlx::query!(
        "SELECT spool_id, remaining_pct FROM printer_slot
         WHERE printer_id = ? AND ams_index = ? AND tray_index = ?",
        printer,
        unit,
        tray
    )
    .fetch_optional(database)
    .await?;
    let Some(loaded) = loaded else {
        return Ok((None, None));
    };
    let percent = loaded.spool_id.and(loaded.remaining_pct);
    Ok((loaded.spool_id, percent))
}

/// A job on this printer has ended: work out what the AMS measured for each spool that is still in
/// the slot it was in, and take what the job used off the spools that the AMS doesn't measure.
pub async fn measure(change: &mut Change, job: i64, printer: i64) -> Result<(), Failure> {
    let slots = sqlx::query!(
        r#"SELECT used.id AS "id!", start_pct AS "start!", loaded.remaining_pct AS "end!",
                  net_weight_g AS "weight!"
           FROM print_job_slot AS used
           JOIN printer_slot AS loaded
               ON loaded.printer_id = ?1 AND loaded.ams_index = used.ams_index
                  AND loaded.tray_index = used.tray_index AND loaded.spool_id = used.spool_id
           JOIN spool ON spool.id = used.spool_id
           WHERE used.print_job_id = ?2 AND start_pct IS NOT NULL
             AND loaded.remaining_pct IS NOT NULL AND net_weight_g IS NOT NULL"#,
        printer,
        job
    )
    .fetch_all(&mut **change)
    .await?;
    for slot in slots {
        let grams = ((slot.start - slot.end) * slot.weight) as f64 / 100.0;
        let grams = grams.round_ties_even() as i64;
        sqlx::query!(
            "UPDATE print_job_slot SET ams_g = ? WHERE id = ?",
            grams,
            slot.id
        )
        .execute(&mut **change)
        .await?;
    }
    take_off_spools(change, job).await
}

/// Set the estimates of a job that has ended, by slot ID. A slot that isn't there gets none.
pub async fn set_estimates(
    change: &mut Change,
    job: i64,
    estimates: &HashMap<i64, i64>,
) -> Result<(), Failure> {
    let slots = sqlx::query_scalar!(
        r#"SELECT id AS "id!" FROM print_job_slot WHERE print_job_id = ?"#,
        job
    )
    .fetch_all(&mut **change)
    .await?;
    for slot in slots {
        let estimate = estimates.get(&slot);
        sqlx::query!(
            "UPDATE print_job_slot SET estimate_g = ? WHERE id = ?",
            estimate,
            slot
        )
        .execute(&mut **change)
        .await?;
    }
    take_off_spools(change, job).await
}

/// Set by hand what a job that has ended used of the spool in one of its slots.
pub async fn set_by_hand(
    change: &mut Change,
    job: i64,
    slot: i64,
    grams: i64,
    by: Option<i64>,
) -> Result<(), Failure> {
    let now = change.now.stored();
    sqlx::query!(
        "UPDATE print_job_slot SET admin_g = ?, admin_by_id = ?, admin_at = ? WHERE id = ?",
        grams,
        by,
        now,
        slot
    )
    .execute(&mut **change)
    .await?;
    take_off_spools(change, job).await
}

/// Bring the grams left up to date with what a job that has ended used, on the spools that the
/// AMS doesn't measure. They stay between nothing and what the spool had when it was new.
async fn take_off_spools(change: &mut Change, job: i64) -> Result<(), Failure> {
    let slots = sqlx::query!(
        r#"SELECT id AS "id!", spool_id AS "spool!", estimate_g, admin_g, applied_g
           FROM print_job_slot
           WHERE print_job_id = ? AND spool_id IS NOT NULL AND ams_g IS NULL
           ORDER BY ams_index, tray_index"#,
        job
    )
    .fetch_all(&mut **change)
    .await?;
    for slot in slots {
        let (used, _) = counts(slot.admin_g, slot.estimate_g, None);
        let used = used.unwrap_or(0);
        let more = used - slot.applied_g;
        if more == 0 {
            continue;
        }
        sqlx::query!(
            "UPDATE print_job_slot SET applied_g = ? WHERE id = ?",
            used,
            slot.id
        )
        .execute(&mut **change)
        .await?;
        let changed = sqlx::query!(
            "UPDATE spool SET grams_left_g = min(max(grams_left_g - ?1, 0),
                                                 coalesce(net_weight_g, max(grams_left_g - ?1, 0)))
             WHERE id = ?2 AND grams_left_g IS NOT NULL
               AND grams_left_g IS NOT min(max(grams_left_g - ?1, 0),
                                           coalesce(net_weight_g, max(grams_left_g - ?1, 0)))",
            more,
            slot.spool
        )
        .execute(&mut **change)
        .await?;
        if changed.rows_affected() > 0 {
            change.stock_changed();
        }
    }
    Ok(())
}
