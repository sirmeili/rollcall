//! What each print job took from each spool, made to add up (ADR-0029).
//!
//! The figures for a job are rough. But once a spool is empty, its jobs together used what it
//! held when RollCall first saw it, so their figures are scaled to add up to that:
//!
//! - It held its net weight, if it was full: it was received, or first opened by a person.
//! - Otherwise the AMS saw it first. It held what the AMS said when its first job started.
//! - If nothing says what it held, the figures stay as they are.
//!
//! A figure set by hand stays, and the other jobs share the rest. If there are no others, or they
//! used nothing, the rest is no job's, and counts on the day the spool went empty.

use std::collections::BTreeMap;

use serde_json::json;
use sqlx::SqliteConnection;

use super::Product;
use super::tally::Tally;
use crate::answers::Failure;
use crate::times::Time;

pub struct Spool {
    pub product: Product,
    pub filament_type: String,
    pub opened_at: Option<Time>,
    /// When it went empty, if it is empty now.
    pub emptied_at: Option<Time>,
    net_weight_g: Option<i64>,
    price_minor: Option<i64>,
    was_full: bool,
}

impl Spool {
    pub fn emptied_in(&self, start: Time, end: Time) -> bool {
        self.emptied_at.is_some_and(|at| start <= at && at < end)
    }

    /// Grams of this spool, with what they cost.
    pub fn amount(&self, grams: f64) -> Tally {
        let per_gram = match (self.price_minor, self.net_weight_g) {
            (Some(price), Some(weight)) if weight != 0 => Some(number(price) / number(weight)),
            _ => None,
        };
        Tally::of(grams, per_gram, self.emptied_at.is_none())
    }

    /// What it held when RollCall first saw it, if anything says. Its jobs are in the order they
    /// started.
    fn held(&self, jobs: &[Job]) -> Option<f64> {
        let weight = self.net_weight_g?;
        if self.was_full {
            return Some(number(weight));
        }
        let first_pct = jobs.iter().find_map(|job| job.start_pct)?;
        Some(number(first_pct * weight) / 100.0)
    }
}

/// Grams used of a spool.
pub struct Part {
    pub spool: i64,
    pub at: Time,
    pub grams: f64,
    /// None: no job accounts for it.
    pub job: Option<UsedBy>,
}

#[derive(Clone, Copy)]
pub struct UsedBy {
    pub job: i64,
    /// The user who was set on the job by hand.
    pub person: Option<i64>,
}

pub struct GramsUsed {
    /// By ID.
    pub spools: BTreeMap<i64, Spool>,
    /// Spool by spool, and then what no job accounts for.
    pub parts: Vec<Part>,
}

/// What one job did to one spool.
struct Job {
    id: i64,
    spool_id: i64,
    ended_at: Option<Time>,
    person_id: Option<i64>,
    /// What the AMS said was left when the job started.
    start_pct: Option<i64>,
    ams_g: Option<i64>,
    estimate_g: Option<i64>,
    admin_g: Option<i64>,
}

impl Job {
    /// The figure that counts: the one set by hand, or else the estimate, or else the AMS's. The
    /// AMS's can be negative, because it only knows whole percents.
    fn grams(&self) -> f64 {
        let ams = self.ams_g.map(|grams| grams.max(0));
        number(self.admin_g.or(self.estimate_g).or(ams).unwrap_or(0))
    }

    fn is_by_hand(&self) -> bool {
        self.admin_g.is_some()
    }
}

/// Read the spools that went empty or were used from `start` until `end`, and everything that was
/// ever used of them: a job before the range takes its share too.
pub async fn read(
    database: &mut SqliteConnection,
    start: Time,
    end: Time,
) -> Result<GramsUsed, Failure> {
    let (start, end) = (start.stored(), end.stored());
    let spools = sqlx::query_scalar!(
        r#"SELECT id AS "id!" FROM spool
           WHERE (state = 'empty' AND emptied_at >= ?1 AND emptied_at < ?2)
              OR id IN (
                   SELECT spool_id FROM print_job_slot JOIN print_job ON print_job.id = print_job_id
                   WHERE ended_at >= ?1 AND ended_at < ?2)"#,
        start,
        end
    )
    .fetch_all(&mut *database)
    .await?;
    of_spools(database, &spools).await
}

/// Read these spools, and everything that was ever used of them.
pub async fn of_spools(
    database: &mut SqliteConnection,
    spools: &[i64],
) -> Result<GramsUsed, Failure> {
    let mut jobs = jobs(database, spools).await?;
    let spools = read_spools(database, spools).await?;

    let mut parts = Vec::new();
    let mut no_jobs = Vec::new();
    for (id, spool) in &spools {
        let jobs = jobs.remove(id).unwrap_or_default();
        let (used, rest) = made_to_add_up(spool, &jobs);
        for (job, grams) in jobs.iter().zip(used) {
            // A job that is still running doesn't count yet.
            let Some(at) = job.ended_at else { continue };
            let by = UsedBy {
                job: job.id,
                person: job.person_id,
            };
            parts.push(Part {
                spool: *id,
                at,
                grams,
                job: Some(by),
            });
        }
        if let Some(at) = spool.emptied_at
            && rest > 0.0
        {
            no_jobs.push(Part {
                spool: *id,
                at,
                grams: rest,
                job: None,
            });
        }
    }
    parts.extend(no_jobs);
    Ok(GramsUsed { spools, parts })
}

/// The grams each job used, and those that no job accounts for.
fn made_to_add_up(spool: &Spool, jobs: &[Job]) -> (Vec<f64>, f64) {
    let figures = || jobs.iter().map(Job::grams).collect();
    let held = spool.emptied_at.and_then(|_| spool.held(jobs));
    let Some(held) = held else {
        return (figures(), 0.0);
    };
    let ended = || jobs.iter().filter(|job| job.ended_at.is_some());
    let by_hand: f64 = ended().filter(|job| job.is_by_hand()).map(Job::grams).sum();
    let others: f64 = ended()
        .filter(|job| !job.is_by_hand())
        .map(Job::grams)
        .sum();
    let rest = (held - by_hand).max(0.0);
    if others == 0.0 {
        return (figures(), rest);
    }
    let factor = rest / others;
    let scaled = jobs.iter().map(|job| {
        if job.is_by_hand() {
            job.grams()
        } else {
            job.grams() * factor
        }
    });
    (scaled.collect(), 0.0)
}

async fn read_spools(
    database: &mut SqliteConnection,
    spools: &[i64],
) -> Result<BTreeMap<i64, Spool>, Failure> {
    let spools = json!(spools).to_string();
    let rows = sqlx::query!(
        r#"
        SELECT
            spool.id AS "id!",
            product.id AS "product_id!",
            product.display_name,
            product.color_rgba,
            product.filament_type,
            spool.opened_at AS "opened_at: Time",
            CASE WHEN spool.state = 'empty' THEN spool.emptied_at END AS "emptied_at?: Time",
            spool.net_weight_g,
            coalesce(spool.spool_price_minor, product.default_price_minor) AS "price_minor?: i64",
            -- What happened first, of the events in effect.
            coalesce((
                SELECT type = 'received' OR (type = 'opened' AND source <> 'ams') FROM event
                WHERE spool_id = spool.id AND reverted_by IS NULL
                  AND type IN ('received', 'opened', 'empty')
                ORDER BY occurred_at, recorded_at LIMIT 1
            ), 0) AS "was_full!: bool"
        FROM spool JOIN product ON product.id = spool.product_id
        WHERE spool.id IN (SELECT value FROM json_each(?))
        "#,
        spools
    )
    .fetch_all(database)
    .await?;
    let spools = rows.into_iter().map(|row| {
        let product = Product {
            id: row.product_id,
            display_name: row.display_name,
            color_rgba: row.color_rgba,
        };
        let spool = Spool {
            product,
            filament_type: row.filament_type,
            opened_at: row.opened_at,
            emptied_at: row.emptied_at,
            net_weight_g: row.net_weight_g,
            price_minor: row.price_minor,
            was_full: row.was_full,
        };
        (row.id, spool)
    });
    Ok(spools.collect())
}

/// Each spool's jobs, in the order they started.
async fn jobs(
    database: &mut SqliteConnection,
    spools: &[i64],
) -> Result<BTreeMap<i64, Vec<Job>>, Failure> {
    let spools = json!(spools).to_string();
    let rows = sqlx::query_as!(
        Job,
        r#"SELECT print_job.id AS "id!", spool_id AS "spool_id!", ended_at AS "ended_at: Time",
                  person_id, start_pct, ams_g, estimate_g, admin_g
           FROM print_job_slot JOIN print_job ON print_job.id = print_job_id
           WHERE spool_id IN (SELECT value FROM json_each(?))
           ORDER BY started_at, print_job.id, print_job_slot.id"#,
        spools
    )
    .fetch_all(database)
    .await?;
    let mut jobs: BTreeMap<i64, Vec<Job>> = BTreeMap::new();
    for job in rows {
        jobs.entry(job.spool_id).or_default().push(job);
    }
    Ok(jobs)
}

/// Grams, percents and prices are far below 2^53, where a float stops being exact.
#[expect(clippy::cast_precision_loss, reason = "the numbers are small")]
fn number(number: i64) -> f64 {
    number as f64
}
