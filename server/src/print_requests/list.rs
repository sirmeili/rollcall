//! `GET /api/v1/requests`: the requests that the caller may see, on one of two tabs. The Active
//! one has those that need doing first at the top, and the Closed one those that were closed last.

use std::collections::HashMap;

use axum::Json;
use axum::extract::{RawQuery, State};
use serde::Serialize;
use serde_json::json;
use sqlx::SqliteConnection;

use super::access::{may_see_collection, sees_every_request};
use super::detail::Requester;
use super::gates::Opens;
use super::model_details::from_json;
use super::print_jobs::Progress;
use super::shown_choices::{color_name, main_color};
use super::status::{Priority, Status};
use crate::answers::Failure;
use crate::app::App;
use crate::callers::{Caller, Editor};
use crate::query::Query;
use crate::times::Time;

const CLOSED: &str = "closed";

#[derive(Serialize)]
pub struct Row {
    id: i64,
    title: String,
    quantity: i64,
    needed_by: Option<String>,
    priority: Priority,
    status: Status,
    requester: Requester,
    /// Where its model is: file, link, both, or only in the notes.
    model: &'static str,
    choices: Vec<Swatch>,
    created_at: Time,
    progress: Option<Progress>,
}

/// A filament as it was called when it was chosen.
#[derive(Serialize)]
struct Swatch {
    name: String,
    /// RRGGBB, the main color first.
    hexes: Vec<String>,
}

pub async fn list_requests(
    Opens(caller): Opens,
    State(app): State<App>,
    RawQuery(query): RawQuery,
) -> Result<Json<Vec<Row>>, Failure> {
    let mut query = Query::parse(&query.unwrap_or_default());
    let filter = Filter {
        is_closed: query.choice("tab", &["active", CLOSED]) == CLOSED,
        statuses: query.chosen("status"),
        mine: query.flag("mine"),
        collection: query.number("collection"),
    };
    query.check()?;
    read_requests(&app, &caller, filter).await.map(Json)
}

/// Which requests to list.
pub struct Filter {
    /// Those on the Closed tab, or those on the Active one.
    pub is_closed: bool,
    /// Only these, if there are any. Only who sees every request picks from them.
    pub statuses: Vec<Status>,
    /// Only the caller's own.
    pub mine: bool,
    pub collection: Option<i64>,
}

/// For the route and the MCP tool.
pub async fn read_requests(
    app: &App,
    caller: &Caller,
    filter: Filter,
) -> Result<Vec<Row>, Failure> {
    let Filter {
        is_closed,
        statuses,
        mine,
        collection,
    } = filter;
    if statuses.iter().any(|status| status.is_closed()) {
        let why = "Filter by open statuses only.";
        return Err(Failure::InForm(vec![("status", why)]));
    }

    // One transaction, so every query sees the same requests.
    let mut database = app.database.connections().begin().await?;
    if let Some(collection) = collection {
        check_collection(&mut database, caller, collection).await?;
    }
    let sees_all = sees_every_request(caller);
    let whose = if sees_all && !mine {
        None
    } else {
        // A token has no requests of its own.
        Some(caller.user_id().unwrap_or(-1))
    };
    let filter = Selection {
        is_closed,
        whose,
        collection,
    };
    let mut rows = read(&mut database, &filter).await?;
    database.commit().await?;
    if sees_all && !is_closed && !statuses.is_empty() {
        rows.retain(|row| statuses.contains(&row.status));
    }
    Ok(rows)
}

async fn check_collection(
    database: &mut SqliteConnection,
    caller: &Caller,
    collection: i64,
) -> Result<(), Failure> {
    let owner = sqlx::query_scalar!("SELECT owner_id FROM collection WHERE id = ?", collection)
        .fetch_optional(database)
        .await?;
    if owner.is_some_and(|owner| may_see_collection(caller, owner)) {
        Ok(())
    } else {
        let why = "Choose one of your collections.";
        Err(Failure::InForm(vec![("collection", why)]))
    }
}

struct Selection {
    is_closed: bool,
    /// Only those of this user.
    whose: Option<i64>,
    collection: Option<i64>,
}

async fn read(database: &mut SqliteConnection, filter: &Selection) -> Result<Vec<Row>, Failure> {
    let rows = sqlx::query!(
        r#"WITH shown AS (
               SELECT *, 1 + (
                   SELECT count(*) FROM request_history
                   WHERE request_id = print_request.id AND kind = 'status_changed'
                     AND from_value = 'failed'
                     AND to_value IN ('queued', 'waiting_on_filament')
               ) AS attempt, coalesce((
                   SELECT max(at) FROM request_history
                   WHERE request_id = print_request.id AND kind = 'status_changed'
               ), updated_at) AS moved_at
               FROM print_request
               WHERE (status IN ('picked_up', 'rejected', 'cancelled')) = ?1
                 AND (?2 IS NULL OR requester_id = ?2)
                 AND (?3 IS NULL OR collection_id = ?3)
           )
           SELECT shown.id AS "id!", title, quantity, needed_by AS "needed_by?: String",
                  priority AS "priority: Priority", status AS "status: Status",
                  requester_id, username, file_stored_name IS NOT NULL AS "has_file!: bool",
                  link IS NOT NULL AS "has_link!: bool", shown.created_at AS "created_at: Time",
                  job_count, count(job.id) AS "jobs!: i64",
                  count(*) FILTER (WHERE result = 'finished') AS "finished!: i64",
                  count(*) FILTER (WHERE result = 'failed') AS "failed!: i64"
           FROM shown JOIN user ON user.id = requester_id
           LEFT JOIN request_print_job AS link_to
               ON link_to.request_id = shown.id AND link_to.attempt = shown.attempt
           LEFT JOIN print_job AS job ON job.id = print_job_id
           GROUP BY shown.id
           ORDER BY CASE WHEN ?1 THEN moved_at END DESC, CASE WHEN ?1 THEN shown.id END DESC,
                    CASE priority WHEN 'urgent' THEN 0 WHEN 'normal' THEN 1 ELSE 2 END,
                    needed_by IS NULL, needed_by, shown.created_at, shown.id"#,
        filter.is_closed,
        filter.whose,
        filter.collection
    )
    .fetch_all(&mut *database)
    .await?;
    let ids: Vec<i64> = rows.iter().map(|row| row.id).collect();
    let mut swatches = swatches(database, &ids).await?;
    let rows = rows.into_iter().map(|row| Row {
        id: row.id,
        title: row.title,
        quantity: row.quantity,
        needed_by: row.needed_by,
        priority: row.priority,
        status: row.status,
        requester: Requester {
            id: row.requester_id,
            username: row.username,
        },
        model: match (row.has_file, row.has_link) {
            (true, true) => "both",
            (true, false) => "file",
            (false, true) => "link",
            (false, false) => "notes",
        },
        choices: swatches.remove(&row.id).unwrap_or_default(),
        created_at: row.created_at,
        progress: (row.jobs > 0).then_some(Progress {
            finished: row.finished,
            failed: row.failed,
            job_count: row.job_count,
        }),
    });
    Ok(rows.collect())
}

/// The filaments of each request, in the order in which they were chosen.
async fn swatches(
    database: &mut SqliteConnection,
    requests: &[i64],
) -> Result<HashMap<i64, Vec<Swatch>>, Failure> {
    let requests = json!(requests).to_string();
    let rows = sqlx::query!(
        r#"SELECT request_id, display_name AS "product?", color_rgba AS "color?",
                  catalog_line AS line, catalog_name AS name, catalog_hexes AS "hexes: String"
           FROM filament_choice LEFT JOIN product ON product.id = product_id
           WHERE request_id IN (SELECT value FROM json_each(?))
           ORDER BY position, filament_choice.id"#,
        requests
    )
    .fetch_all(database)
    .await?;
    let mut swatches: HashMap<i64, Vec<Swatch>> = HashMap::new();
    for row in rows {
        let swatch = match (row.product, row.color) {
            (Some(name), Some(color)) => Swatch {
                name,
                hexes: vec![main_color(&color)],
            },
            _ => Swatch {
                name: color_name(row.name.as_deref(), row.line.as_deref()),
                hexes: from_json(row.hexes.as_deref())?.unwrap_or_default(),
            },
        };
        swatches.entry(row.request_id).or_default().push(swatch);
    }
    Ok(swatches)
}

#[derive(Serialize)]
pub struct Count {
    submitted: i64,
}

/// `GET /api/v1/requests/count`: how many wait for an answer.
pub async fn count_requests(_: Editor, State(app): State<App>) -> Result<Json<Count>, Failure> {
    let submitted =
        sqlx::query_scalar!("SELECT count(*) FROM print_request WHERE status = 'submitted'")
            .fetch_one(app.database.connections())
            .await?;
    Ok(Json(Count { submitted }))
}
