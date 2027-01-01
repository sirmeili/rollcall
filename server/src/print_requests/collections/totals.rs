//! What the print jobs in collections used and cost: those put in directly, and those of the
//! requests in them, of every attempt, failed ones too. A print job still running adds nothing.

use serde::Serialize;
use serde_json::json;
use sqlx::SqliteConnection;

use crate::answers::Failure;
use crate::stats::{Tally, job_costs, rounded};

/// Print jobs' grams and cost, added up.
#[derive(Clone, Default)]
pub struct Sum {
    grams: f64,
    provisional: bool,
    known_minor: f64,
    /// Print jobs with grams on a spool that has no price.
    unpriced_jobs: i64,
}

impl Sum {
    fn add_job(&mut self, cost: &Tally) {
        self.add(&Self {
            grams: cost.grams,
            provisional: cost.provisional,
            known_minor: cost.known_minor(),
            unpriced_jobs: i64::from(cost.has_unpriced_grams()),
        });
    }

    fn add(&mut self, other: &Self) {
        self.grams += other.grams;
        self.provisional |= other.provisional;
        self.known_minor += other.known_minor;
        self.unpriced_jobs += other.unpriced_jobs;
    }

    fn shown(&self) -> Shown {
        Shown {
            grams: rounded(self.grams),
            provisional: self.provisional,
            known_minor: rounded(self.known_minor),
            unpriced_jobs: self.unpriced_jobs,
        }
    }
}

#[derive(Serialize)]
struct Shown {
    grams: i64,
    /// Some of it is on a spool that isn't empty yet, so it may still change.
    provisional: bool,
    known_minor: i64,
    /// The cost is at least what is known.
    unpriced_jobs: i64,
}

/// The totals of some collections together.
pub struct Totals {
    /// The print jobs put in directly.
    direct: Sum,
    /// Those of the requests in them.
    requests: Sum,
}

impl Serialize for Totals {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        let mut total = Sum::default();
        total.add(&self.direct);
        total.add(&self.requests);
        Parts {
            direct: self.direct.shown(),
            requests: self.requests.shown(),
            total: total.shown(),
        }
        .serialize(serializer)
    }
}

#[derive(Serialize)]
struct Parts {
    direct: Shown,
    requests: Shown,
    total: Shown,
}

pub async fn totals_of(
    database: &mut SqliteConnection,
    collections: &[i64],
) -> Result<Totals, Failure> {
    let ids = json!(collections).to_string();
    let direct = sqlx::query_scalar!(
        "SELECT print_job_id FROM collection_print_job
         WHERE collection_id IN (SELECT value FROM json_each(?)) ORDER BY id",
        ids
    )
    .fetch_all(&mut *database)
    .await?;
    let of_requests = sqlx::query_scalar!(
        "SELECT print_job_id FROM request_print_job AS link
         JOIN print_request ON print_request.id = link.request_id
         WHERE collection_id IN (SELECT value FROM json_each(?)) ORDER BY link.id",
        ids
    )
    .fetch_all(&mut *database)
    .await?;
    let every: Vec<i64> = direct.iter().chain(&of_requests).copied().collect();
    let costs = job_costs(database, &every).await?;
    let sum = |jobs: &[i64]| {
        let mut sum = Sum::default();
        for cost in jobs.iter().filter_map(|job| costs.get(job)) {
            sum.add_job(cost);
        }
        sum
    };
    Ok(Totals {
        direct: sum(&direct),
        requests: sum(&of_requests),
    })
}
