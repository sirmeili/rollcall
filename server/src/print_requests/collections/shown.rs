//! Collections as a caller sees them: a row of the list, and a collection with what is in it.

use std::collections::HashMap;

use serde::Serialize;
use serde_json::json;
use sqlx::SqliteConnection;

use super::labels;
use super::totals::{Totals, totals_of};
use crate::answers::Failure;
use crate::callers::Caller;
use crate::print_jobs::JobResult;
use crate::print_requests::access::{may_see, runs_printing};
use crate::print_requests::status::Status;
use crate::stats::{Cost, Tally, job_costs, rounded};
use crate::times::Time;

/// A collection as it is stored.
pub struct Collection {
    pub id: i64,
    pub name: String,
    pub description: String,
    pub owner_id: Option<i64>,
    pub owner: Option<String>,
    pub created_at: Time,
}

impl Collection {
    /// Every collection, or those of one owner.
    pub async fn all(
        database: &mut SqliteConnection,
        owner: Option<i64>,
    ) -> Result<Vec<Self>, Failure> {
        let found = sqlx::query_as!(
            Self,
            r#"SELECT collection.id AS "id!", name, description, owner_id, username AS "owner?",
                      collection.created_at AS "created_at: Time"
               FROM collection LEFT JOIN user ON user.id = owner_id
               WHERE ?1 IS NULL OR owner_id = ?1
               ORDER BY collection.id"#,
            owner
        )
        .fetch_all(database)
        .await?;
        Ok(found)
    }

    pub async fn find(database: &mut SqliteConnection, id: i64) -> Result<Option<Self>, Failure> {
        let found = sqlx::query_as!(
            Self,
            r#"SELECT collection.id AS "id!", name, description, owner_id, username AS "owner?",
                      collection.created_at AS "created_at: Time"
               FROM collection LEFT JOIN user ON user.id = owner_id
               WHERE collection.id = ?"#,
            id
        )
        .fetch_optional(database)
        .await?;
        Ok(found)
    }

    pub fn owner(&self) -> Option<Owner> {
        let (id, username) = (self.owner_id?, self.owner.clone()?);
        Some(Owner { id, username })
    }
}

#[derive(Clone, Serialize)]
pub struct Owner {
    pub id: i64,
    pub username: String,
}

/// A row of the list.
#[derive(Serialize)]
pub struct Row {
    id: i64,
    name: String,
    /// None once the owner's account is deleted.
    owner: Option<Owner>,
    last_activity: Time,
    labels: Vec<String>,
}

/// The collections as rows, the one with the latest news first.
pub async fn rows_of(
    database: &mut SqliteConnection,
    collections: Vec<Collection>,
) -> Result<Vec<Row>, Failure> {
    let ids: Vec<i64> = collections.iter().map(|it| it.id).collect();
    let activity = last_activity(database, &ids).await?;
    let mut labels = labels::of(database, &ids).await?;
    let mut rows: Vec<Row> = collections
        .into_iter()
        .map(|collection| Row {
            id: collection.id,
            last_activity: activity_of(&activity, &collection),
            labels: labels.remove(&collection.id).unwrap_or_default(),
            owner: collection.owner(),
            name: collection.name,
        })
        .collect();
    rows.sort_by(|one, other| {
        let other_first = other.last_activity.partial_cmp(&one.last_activity);
        other_first.map_or(std::cmp::Ordering::Equal, |order| {
            order.then(other.id.cmp(&one.id))
        })
    });
    Ok(rows)
}

/// A collection with all that is in it, as the caller sees it.
#[derive(Serialize)]
pub struct Detail {
    id: i64,
    name: String,
    description: String,
    owner: Option<Owner>,
    created_at: Time,
    last_activity: Time,
    /// Rename it, describe it, label it, delete it.
    can_edit: bool,
    /// Hand it to another owner.
    can_change_owner: bool,
    /// The last put in first.
    requests: Vec<Request>,
    /// Those put in directly, the newest first.
    print_jobs: Vec<Job>,
    totals: Totals,
    labels: Vec<String>,
}

/// A request in a collection. Everyone who sees the collection sees this much of it.
#[derive(Serialize)]
struct Request {
    id: i64,
    title: String,
    status: Status,
    requester: String,
    /// Whether they may open it.
    can_open: bool,
    /// What its print jobs of every attempt cost. None until one has ended.
    filament_cost: Option<Cost>,
}

/// A print job put in a collection directly, such as a test print.
#[derive(Serialize)]
struct Job {
    id: i64,
    /// As the printer was named then.
    printer_name: String,
    name: Option<String>,
    started_at: Time,
    ended_at: Option<Time>,
    result: Option<JobResult>,
    /// None while it runs.
    grams_used: Option<Grams>,
}

#[derive(Serialize)]
struct Grams {
    grams: i64,
    /// On a spool that isn't empty yet, so it may still change.
    provisional: bool,
}

/// The collection as the caller sees it, who may see it.
pub async fn detail_of(
    database: &mut SqliteConnection,
    caller: &Caller,
    collection: Collection,
) -> Result<Detail, Failure> {
    let ids = [collection.id];
    let activity = last_activity(database, &ids).await?;
    let mut labels = labels::of(database, &ids).await?;
    Ok(Detail {
        id: collection.id,
        last_activity: activity_of(&activity, &collection),
        labels: labels.remove(&collection.id).unwrap_or_default(),
        requests: requests_in(database, caller, collection.id).await?,
        print_jobs: jobs_in(database, collection.id).await?,
        totals: totals_of(database, &ids).await?,
        owner: collection.owner(),
        can_edit: true,
        can_change_owner: runs_printing(caller),
        name: collection.name,
        description: collection.description,
        created_at: collection.created_at,
    })
}

async fn requests_in(
    database: &mut SqliteConnection,
    caller: &Caller,
    collection: i64,
) -> Result<Vec<Request>, Failure> {
    let rows = sqlx::query!(
        r#"SELECT request.id AS "id!", title, status AS "status: Status", requester_id,
                  username AS requester
           FROM print_request AS request JOIN user ON user.id = requester_id
           WHERE collection_id = ?
           ORDER BY collection_put_in_at DESC, request.id DESC"#,
        collection
    )
    .fetch_all(&mut *database)
    .await?;
    let ids: Vec<i64> = rows.iter().map(|row| row.id).collect();
    let ids = json!(ids).to_string();
    let links = sqlx::query!(
        r#"SELECT request_id, print_job_id FROM request_print_job
           WHERE request_id IN (SELECT value FROM json_each(?)) ORDER BY id"#,
        ids
    )
    .fetch_all(&mut *database)
    .await?;
    let jobs: Vec<i64> = links.iter().map(|link| link.print_job_id).collect();
    let costs = job_costs(database, &jobs).await?;
    let mut by_request: HashMap<i64, Tally> = HashMap::new();
    for link in &links {
        if let Some(cost) = costs.get(&link.print_job_id) {
            by_request.entry(link.request_id).or_default().add(cost);
        }
    }
    let requests = rows.into_iter().map(|row| Request {
        id: row.id,
        title: row.title,
        status: row.status,
        requester: row.requester,
        can_open: may_see(caller, row.requester_id),
        filament_cost: by_request.get(&row.id).map(Tally::cost),
    });
    Ok(requests.collect())
}

async fn jobs_in(database: &mut SqliteConnection, collection: i64) -> Result<Vec<Job>, Failure> {
    let rows = sqlx::query!(
        r#"SELECT print_job.id AS "id!", printer_name, name, started_at AS "started_at: Time",
                  ended_at AS "ended_at: Time", result AS "result: JobResult"
           FROM collection_print_job AS link JOIN print_job ON print_job.id = print_job_id
           WHERE collection_id = ?
           ORDER BY started_at DESC, print_job.id DESC"#,
        collection
    )
    .fetch_all(&mut *database)
    .await?;
    let ids: Vec<i64> = rows.iter().map(|row| row.id).collect();
    let costs = job_costs(database, &ids).await?;
    let jobs = rows.into_iter().map(|row| Job {
        grams_used: costs.get(&row.id).map(|cost| Grams {
            grams: rounded(cost.grams),
            provisional: cost.provisional,
        }),
        id: row.id,
        printer_name: row.printer_name,
        name: row.name,
        started_at: row.started_at,
        ended_at: row.ended_at,
        result: row.result,
    });
    Ok(jobs.collect())
}

/// The latest of when each collection was made or renamed, something was put in it, and one of
/// the print jobs in it ended, its requests' included. What becomes of its requests doesn't
/// count.
async fn last_activity(
    database: &mut SqliteConnection,
    collections: &[i64],
) -> Result<HashMap<i64, Time>, Failure> {
    let ids = json!(collections).to_string();
    let rows = sqlx::query!(
        r#"WITH chosen AS (SELECT value AS id FROM json_each(?1)),
                times (collection, at) AS (
                    SELECT collection_id, put_in_at FROM collection_print_job
                    UNION ALL
                    SELECT collection_id, ended_at
                    FROM collection_print_job JOIN print_job ON print_job.id = print_job_id
                    UNION ALL
                    SELECT collection_id, collection_put_in_at FROM print_request
                    UNION ALL
                    SELECT collection_id, ended_at
                    FROM print_request
                    JOIN request_print_job AS link ON link.request_id = print_request.id
                    JOIN print_job ON print_job.id = link.print_job_id
                    UNION ALL
                    SELECT id, created_at FROM collection
                    UNION ALL
                    SELECT id, renamed_at FROM collection
                )
           SELECT collection AS "collection!: i64", max(at) AS "at!: Time"
           FROM times WHERE at IS NOT NULL AND collection IN (SELECT id FROM chosen)
           GROUP BY collection"#,
        ids
    )
    .fetch_all(database)
    .await?;
    Ok(rows
        .into_iter()
        .map(|row| (row.collection, row.at))
        .collect())
}

fn activity_of(activity: &HashMap<i64, Time>, collection: &Collection) -> Time {
    activity
        .get(&collection.id)
        .copied()
        .unwrap_or(collection.created_at)
}
