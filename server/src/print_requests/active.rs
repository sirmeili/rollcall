//! The requests that hold filament but aren't printing, and the filaments they need.

use sqlx::SqliteConnection;

use super::FILAMENT_CHOICE;
use super::status::Status;
use crate::answers::Failure;
use crate::products::links;

pub struct Request {
    pub id: i64,
    pub title: String,
    pub requester: i64,
    pub status: Status,
    /// It has a print job since it was last sent back to be printed anew.
    pub has_print_job: bool,
}

/// One of the filaments of a request.
pub struct Choice {
    pub id: i64,
    pub request: i64,
    product: Option<i64>,
    /// Or a catalog color, held on whichever product is linked to it.
    color: Option<String>,
    /// None: it was approved before grams were asked for.
    pub grams: Option<i64>,
    /// What its finished print jobs already used of that.
    used: i64,
}

impl Choice {
    /// The product that it is held on. None: no product is linked to its color.
    pub async fn product(&self, database: &mut SqliteConnection) -> Result<Option<i64>, Failure> {
        product_of(database, self.product, self.color.as_deref()).await
    }
}

/// The product that a filament is held on: the one that was chosen, or the one that is linked to
/// the color that was.
pub async fn product_of(
    database: &mut SqliteConnection,
    product: Option<i64>,
    color: Option<&str>,
) -> Result<Option<i64>, Failure> {
    match (product, color) {
        (None, Some(color)) => links::product_of(database, color).await,
        _ => Ok(product),
    }
}

/// What each filament still needs, by its ID, in the order in which they are served.
pub fn wanted(requests: &[Request], choices: &[Choice]) -> Vec<(i64, i64)> {
    let mut wanted = Vec::new();
    for request in requests {
        let mut own: Vec<&Choice> = choices.iter().filter(|c| c.request == request.id).collect();
        own.sort_by_key(|choice| choice.id);
        for choice in own {
            if let Some(grams) = choice.grams {
                wanted.push((choice.id, (grams - choice.used).max(0)));
            }
        }
    }
    wanted
}

/// The requests that hold filament or wait for it, in the order in which they are listed. The
/// request `also` is there in any status.
pub async fn active(
    database: &mut SqliteConnection,
    also: Option<i64>,
) -> Result<Vec<Request>, Failure> {
    let requests = sqlx::query_as!(
        Request,
        r#"SELECT id AS "id!", title, requester_id AS requester,
                  status AS "status: Status", EXISTS (
               SELECT 1 FROM request_print_job AS job
               WHERE job.request_id = print_request.id AND job.attempt = 1 + (
                   SELECT count(*) FROM request_history AS history
                   WHERE history.request_id = print_request.id
                     AND kind = 'status_changed' AND from_value = 'failed'
                     AND to_value IN ('queued', 'waiting_on_filament')
               )
           ) AS "has_print_job!: bool"
           FROM print_request
           WHERE status IN ('approved', 'waiting_on_filament', 'queued') OR id = ?
           ORDER BY CASE priority WHEN 'urgent' THEN 0 WHEN 'normal' THEN 1 ELSE 2 END,
                    needed_by IS NULL, needed_by, created_at, id"#,
        also
    )
    .fetch_all(database)
    .await?;
    Ok(requests)
}

/// All of these requests' filaments, in the order in which they were chosen.
pub async fn choices(
    database: &mut SqliteConnection,
    also: Option<i64>,
) -> Result<Vec<Choice>, Failure> {
    let choices = sqlx::query_as!(
        Choice,
        r#"SELECT choice.id AS "id!", choice.request_id AS request, product_id AS product,
                  catalog_uuid AS color, choice.grams, coalesce((
                      SELECT sum(taken_share.grams)
                      FROM taken_share
                      JOIN spool_hold ON spool_hold.id = taken_share.hold_id
                      JOIN request_print_job AS job ON job.id = taken_share.request_print_job_id
                      WHERE spool_hold.holder_type = ? AND spool_hold.holder_id = choice.id
                        AND job.attempt = 1 + (
                            SELECT count(*) FROM request_history AS history
                            WHERE history.request_id = job.request_id
                              AND kind = 'status_changed' AND from_value = 'failed'
                              AND to_value IN ('queued', 'waiting_on_filament')
                        )
                  ), 0) AS "used!: i64"
           FROM filament_choice AS choice JOIN print_request ON print_request.id = request_id
           WHERE status IN ('approved', 'waiting_on_filament', 'queued') OR request_id = ?
           ORDER BY choice.request_id, choice.position, choice.id"#,
        FILAMENT_CHOICE,
        also
    )
    .fetch_all(database)
    .await?;
    Ok(choices)
}
