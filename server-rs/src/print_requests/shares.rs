//! What each finished print job takes of what is held for its request.
//!
//! Each hold has a share: its grams, over the jobs that are still to print, rounded up. The
//! shares are set with the job count, so that rounding leaves nothing behind. A hold that was
//! added since gets its share when the first job needs it.
//!
//! What a job took is remembered. It is given back when the job is unlinked, or turns out not to
//! have finished.
//!
//! The Python server has the same in `print_requests/shares.py`, for the jobs that the printers
//! report. A change to one is made in both.

use std::collections::HashMap;

use super::FILAMENT_CHOICE;
use crate::answers::Failure;
use crate::holds;
use crate::stock::Change;

/// Set the shares of all that a request holds.
pub async fn set(change: &mut Change, request: i64, jobs_left: i64) -> Result<(), Failure> {
    sqlx::query!(
        "INSERT INTO hold_share (hold_id, grams)
         SELECT spool_hold.id, (spool_hold.grams + ?1 - 1) / ?1
         FROM spool_hold JOIN filament_choice AS choice ON choice.id = holder_id
         WHERE holder_type = ?2 AND request_id = ?3 AND released_at IS NULL
         ON CONFLICT (hold_id) DO UPDATE SET grams = excluded.grams",
        jobs_left,
        FILAMENT_CHOICE,
        request
    )
    .execute(&mut **change)
    .await?;
    Ok(())
}

/// Take a finished job's share of each hold. `link` is what links the job to the request, and
/// `jobs_left` counts the job too.
pub async fn take(
    change: &mut Change,
    request: i64,
    link: i64,
    jobs_left: i64,
) -> Result<(), Failure> {
    let jobs_left = jobs_left.max(1);
    let held = sqlx::query!(
        r#"SELECT spool_hold.id AS "id!", spool_hold.grams, share.grams AS "share?",
                  (spool_hold.grams + ?1 - 1) / ?1 AS "new_share!: i64"
           FROM spool_hold
           JOIN filament_choice AS choice ON choice.id = holder_id
           LEFT JOIN hold_share AS share ON share.hold_id = spool_hold.id
           WHERE holder_type = ?2 AND request_id = ?3 AND released_at IS NULL
           ORDER BY choice.position, choice.id, spool_hold.id"#,
        jobs_left,
        FILAMENT_CHOICE,
        request
    )
    .fetch_all(&mut **change)
    .await?;
    for hold in held {
        if hold.share.is_none() {
            sqlx::query!(
                "INSERT INTO hold_share (hold_id, grams) VALUES (?, ?)",
                hold.id,
                hold.new_share
            )
            .execute(&mut **change)
            .await?;
        }
        let taken = hold.share.unwrap_or(hold.new_share).min(hold.grams);
        if taken == 0 {
            continue;
        }
        holds::add_to(change, hold.id, -taken).await?;
        sqlx::query!(
            "INSERT INTO taken_share (request_print_job_id, hold_id, grams) VALUES (?, ?, ?)",
            link,
            hold.id,
            taken
        )
        .execute(&mut **change)
        .await?;
    }
    Ok(())
}

/// Give back what a job took, if it took anything. A hold that was let go of since then gets
/// nothing: the request needs those grams again, and holds them anew when it can.
pub async fn give_back(change: &mut Change, link: i64) -> Result<(), Failure> {
    let taken = sqlx::query!(
        r#"SELECT hold_id, taken_share.grams
           FROM taken_share JOIN spool_hold ON spool_hold.id = hold_id
           WHERE request_print_job_id = ? AND released_at IS NULL"#,
        link
    )
    .fetch_all(&mut **change)
    .await?;
    for taken in taken {
        holds::add_to(change, taken.hold_id, taken.grams).await?;
    }
    sqlx::query!(
        "DELETE FROM taken_share WHERE request_print_job_id = ?",
        link
    )
    .execute(&mut **change)
    .await?;
    Ok(())
}

/// What one job takes of each product, by the product of the spools that are held.
pub async fn by_product(
    change: &mut Change,
    request: i64,
    jobs_left: i64,
) -> Result<HashMap<i64, i64>, Failure> {
    let jobs_left = jobs_left.max(1);
    let rows = sqlx::query!(
        r#"SELECT spool.product_id,
                  sum(coalesce(share.grams, (spool_hold.grams + ?1 - 1) / ?1)) AS "grams!: i64"
           FROM spool_hold
           JOIN filament_choice AS choice ON choice.id = holder_id
           JOIN spool ON spool.id = spool_id
           LEFT JOIN hold_share AS share ON share.hold_id = spool_hold.id
           WHERE holder_type = ?2 AND request_id = ?3 AND released_at IS NULL
           GROUP BY spool.product_id"#,
        jobs_left,
        FILAMENT_CHOICE,
        request
    )
    .fetch_all(&mut **change)
    .await?;
    let shares = rows.into_iter().map(|row| (row.product_id, row.grams));
    Ok(shares.collect())
}
