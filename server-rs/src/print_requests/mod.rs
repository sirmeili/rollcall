//! What stock and the stats show of print requests. Print requests build on the stock, never the
//! reverse, so this module is the only place where these reads touch the requests' tables
//! (ADR-0014, ADR-0020). What requests are short of is in `needs.rs`, and what one does when the
//! stock changes in `reaction.rs`.

mod active;
mod needs;
mod reaction;

use std::collections::HashMap;

use serde_json::json;
use sqlx::SqliteConnection;

use crate::answers::Failure;
use crate::holds::Hold;

pub use needs::{Short, short_of_products};
pub use reaction::stock_changed;

/// What a hold for a request is held by: one of the filaments chosen for it.
const FILAMENT_CHOICE: &str = "filament_choice";

/// A request that holds grams of a spool.
pub struct HoldingRequest {
    pub id: i64,
    pub title: String,
    pub printing: bool,
    /// The IDs of its holds.
    pub holds: Vec<i64>,
}

/// The requests these holds are for, in the order of their first holds. A request can hold one
/// spool more than once, for several of its filaments.
pub async fn holding(
    database: &mut SqliteConnection,
    holds: &[Hold],
) -> Result<Vec<HoldingRequest>, Failure> {
    let holds: Vec<&Hold> = holds
        .iter()
        .filter(|hold| hold.holder_type == FILAMENT_CHOICE)
        .collect();
    let choices: Vec<i64> = holds.iter().map(|hold| hold.holder_id).collect();
    let choices = json!(choices).to_string();
    let rows = sqlx::query!(
        r#"SELECT filament_choice.id AS "choice!", print_request.id AS "request!", title,
                  status = 'printing' AS "printing!: bool"
           FROM filament_choice JOIN print_request ON print_request.id = request_id
           WHERE filament_choice.id IN (SELECT value FROM json_each(?))"#,
        choices
    )
    .fetch_all(database)
    .await?;

    let mut found: Vec<HoldingRequest> = Vec::new();
    for hold in holds {
        let Some(row) = rows.iter().find(|row| row.choice == hold.holder_id) else {
            continue;
        };
        match found.iter_mut().find(|request| request.id == row.request) {
            Some(request) => request.holds.push(hold.id),
            None => found.push(HoldingRequest {
                id: row.request,
                title: row.title.clone(),
                printing: row.printing,
                holds: vec![hold.id],
            }),
        }
    }
    Ok(found)
}

/// Whose print jobs these are, by job: the user who asked for the request, or who owns the
/// collection that the job was put in. None: the collection belongs to nobody. A job that is in
/// neither isn't there.
pub async fn owners_of_jobs(
    database: &mut SqliteConnection,
    jobs: &[i64],
) -> Result<HashMap<i64, Option<i64>>, Failure> {
    let jobs = json!(jobs).to_string();
    // A job is in one of the two. If it were in both, the request would count, as the later one.
    let rows = sqlx::query!(
        r#"SELECT print_job_id AS "job!", owner_id AS "owner?: i64"
           FROM collection_print_job JOIN collection ON collection.id = collection_id
           WHERE print_job_id IN (SELECT value FROM json_each(?1))
           UNION ALL
           SELECT print_job_id, requester_id
           FROM request_print_job JOIN print_request ON print_request.id = request_id
           WHERE print_job_id IN (SELECT value FROM json_each(?1))"#,
        jobs
    )
    .fetch_all(database)
    .await?;
    Ok(rows.into_iter().map(|row| (row.job, row.owner)).collect())
}
