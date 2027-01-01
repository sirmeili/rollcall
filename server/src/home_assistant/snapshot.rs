//! What Home Assistant shows, read from the database in one go.

use std::collections::HashMap;

use sqlx::SqliteConnection;

use crate::answers::Failure;
use crate::inventory::{self, Summary};
use crate::print_requests::{JobRequest, requests_of_jobs};

/// A printer, and the request one of its jobs is printing now, if any.
pub struct PrinterRequest {
    pub printer_id: i64,
    pub printer_name: String,
    pub request: Option<JobRequest>,
    /// A link to the request in the web app, when PUBLIC_URL is set.
    pub url: Option<String>,
}

pub struct Snapshot {
    /// By name.
    pub products: Vec<Summary>,
    pub total_sealed: i64,
    pub total_open: i64,
    pub in_review: i64,
    pub printers: Vec<PrinterRequest>,
}

impl Snapshot {
    pub fn low_stock(&self) -> impl Iterator<Item = &Summary> {
        self.products.iter().filter(|product| product.low_stock)
    }
}

pub async fn take(
    database: &mut SqliteConnection,
    public_url: Option<&str>,
) -> Result<Snapshot, Failure> {
    let products = inventory::stock(database).await?;
    // The same total as the Review page's badge, possible duplicates included.
    let in_review = sqlx::query_scalar!(
        r#"SELECT
               (SELECT count(*) FROM event
                WHERE flagged AND reverted_by IS NULL AND reviewed_at IS NULL
                  AND type <> 'revert')
             + (SELECT count(*) FROM tag WHERE spool_id IS NULL AND dismissed_at IS NULL)
             + (SELECT count(*) FROM spool
                WHERE state = 'open' AND remaining_pct = 0 AND likely_empty_dismissed_at IS NULL)
             + (SELECT count(*) FROM possible_duplicate WHERE state = 'open') AS "count!: i64""#
    )
    .fetch_one(&mut *database)
    .await?;
    Ok(Snapshot {
        total_sealed: products.iter().map(|product| product.counts.sealed).sum(),
        total_open: products.iter().map(|product| product.counts.open).sum(),
        products,
        in_review,
        printers: printer_requests(database, public_url).await?,
    })
}

/// Every printer, with the request its running job (a paused one too) belongs to.
async fn printer_requests(
    database: &mut SqliteConnection,
    public_url: Option<&str>,
) -> Result<Vec<PrinterRequest>, Failure> {
    let printers = sqlx::query!(r#"SELECT id AS "id!", name FROM printer ORDER BY id"#)
        .fetch_all(&mut *database)
        .await?;
    let running = sqlx::query!(
        r#"SELECT id AS "id!", printer_id AS "printer_id!" FROM print_job
           WHERE result IS NULL AND printer_id IS NOT NULL ORDER BY started_at, id"#
    )
    .fetch_all(&mut *database)
    .await?;
    // One job runs on a printer at a time. Were a stale one left open, the latest wins.
    let job_of: HashMap<i64, i64> = running
        .into_iter()
        .map(|job| (job.printer_id, job.id))
        .collect();
    let jobs: Vec<i64> = job_of.values().copied().collect();
    let mut linked = requests_of_jobs(database, &jobs).await?;
    let found = printers.into_iter().map(|printer| {
        let job = job_of.get(&printer.id);
        let request = job.and_then(|job| linked.remove(job));
        let url = request.as_ref().and_then(|request| {
            let public_url = public_url.filter(|url| !url.is_empty())?;
            Some(format!("{public_url}/requests/{}", request.id))
        });
        PrinterRequest {
            printer_id: printer.id,
            printer_name: printer.name,
            request,
            url,
        }
    });
    Ok(found.collect())
}
