//! Spools that were on order and arrive. The first time that a spool comes into stock, in
//! whichever way, there is one less of its product on order.
//!
//! The Python server has the same in `services/shopping_list/arrivals.py`. A change to one is made
//! in both.

use sqlx::SqliteConnection;

use crate::answers::Failure;

/// The event, given by the database's ID of it, brought the spool into stock.
pub async fn arrived(
    database: &mut SqliteConnection,
    spool: i64,
    event: &str,
) -> Result<(), Failure> {
    let first_time = sqlx::query!(
        "UPDATE spool SET arrival_counted = TRUE WHERE id = ? AND NOT arrival_counted",
        spool
    )
    .execute(&mut *database)
    .await?;
    if first_time.rows_affected() == 1 {
        take_off_order(database, spool, event).await?;
    }
    Ok(())
}

/// If any are on order, one less is, and the spool remembers which event did that.
async fn take_off_order(
    database: &mut SqliteConnection,
    spool: i64,
    event: &str,
) -> Result<(), Failure> {
    let taken = sqlx::query!(
        "UPDATE shopping_list_item SET on_order = on_order - 1
         WHERE on_order > 0 AND product_id = (SELECT product_id FROM spool WHERE id = ?)",
        spool
    )
    .execute(&mut *database)
    .await?;
    if taken.rows_affected() > 0 {
        sqlx::query!(
            "UPDATE spool SET arrival_event_id = ? WHERE id = ?",
            event,
            spool
        )
        .execute(database)
        .await?;
    }
    Ok(())
}

/// The event was undone. If it took the spool off order, the spool is on order again.
pub async fn undone(
    database: &mut SqliteConnection,
    spool: i64,
    event: &str,
) -> Result<(), Failure> {
    let found = sqlx::query_scalar!(
        r#"UPDATE spool SET arrival_counted = FALSE, arrival_event_id = NULL
           WHERE id = ? AND arrival_event_id = ? RETURNING product_id AS "product!""#,
        spool,
        event
    )
    .fetch_optional(&mut *database)
    .await?;
    if let Some(product) = found {
        sqlx::query!(
            "INSERT INTO shopping_list_item (product_id, on_order) VALUES (?, 1)
             ON CONFLICT (product_id) DO UPDATE SET on_order = on_order + 1",
            product
        )
        .execute(database)
        .await?;
    }
    Ok(())
}

/// Count the spool's arrival once more: it came when nothing of its product was on order, and
/// now something is, because two products became one.
pub async fn count_late(database: &mut SqliteConnection, spool: i64) -> Result<(), Failure> {
    let brought_it = sqlx::query_scalar!(
        r#"SELECT event.id AS "id!" FROM event JOIN spool ON spool.id = event.spool_id
           WHERE spool.id = ? AND spool.arrival_counted AND spool.arrival_event_id IS NULL
             AND event.type <> 'revert' AND event.reverted_by IS NULL
           ORDER BY event.recorded_at, event.id LIMIT 1"#,
        spool
    )
    .fetch_optional(&mut *database)
    .await?;
    if let Some(event) = brought_it {
        take_off_order(database, spool, &event).await?;
    }
    Ok(())
}
