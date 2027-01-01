//! What the filament of each print job cost, for the print requests.

use std::collections::HashMap;

use serde_json::json;
use sqlx::SqliteConnection;

use super::grams_used;
use super::tally::Tally;
use crate::answers::Failure;

/// The jobs that have ended, by ID. One that used no spool that is known cost nothing.
pub async fn job_costs(
    database: &mut SqliteConnection,
    jobs: &[i64],
) -> Result<HashMap<i64, Tally>, Failure> {
    let jobs = json!(jobs).to_string();
    let rows = sqlx::query!(
        r#"SELECT print_job.id AS "job!", spool_id
           FROM print_job LEFT JOIN print_job_slot ON print_job_id = print_job.id
           WHERE ended_at IS NOT NULL AND print_job.id IN (SELECT value FROM json_each(?))"#,
        jobs
    )
    .fetch_all(&mut *database)
    .await?;
    let mut costs: HashMap<i64, Tally> = HashMap::new();
    let mut spools = Vec::new();
    for row in rows {
        costs.entry(row.job).or_default();
        spools.extend(row.spool_id);
    }
    let used = grams_used::of_spools(database, &spools).await?;
    for part in &used.parts {
        let cost = part.job.and_then(|by| costs.get_mut(&by.job));
        if let (Some(cost), Some(spool)) = (cost, used.spools.get(&part.spool)) {
            cost.add(&spool.amount(part.grams));
        }
    }
    Ok(costs)
}
