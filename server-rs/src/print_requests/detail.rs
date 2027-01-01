//! `GET /api/v1/requests/{id}`: a request with everything about it, as the caller may see it, and
//! what they may do to it now. The answer to every change of a request is this too.

use axum::Json;
use axum::extract::State;
use axum::http::Uri;
use serde::Serialize;
use sqlx::{Sqlite, SqliteConnection, Transaction};

use super::access::{
    may_change_holds, may_collect, may_see_collection, movers, runs_printing, sees_every_request,
};
use super::edit::why_not_editable;
use super::gates::Opens;
use super::model_details::ModelDetails;
use super::photos;
use super::pipeline::{Move, offered};
use super::print_jobs::{self, Attempt, Progress, progress};
use super::request::PrintRequest;
use super::shown_choices;
use super::status::{Priority, Status};
use super::{files, history};
use crate::answers::Failure;
use crate::app::App;
use crate::callers::Caller;
use crate::catalog::{CatalogSettings, Stock};
use crate::query::id_in_path;
use crate::stats::Cost;
use crate::times::Time;

pub type Answer = Result<Json<Detail>, Failure>;

#[derive(Serialize)]
pub struct Detail {
    pub id: i64,
    pub title: String,
    notes: String,
    quantity: i64,
    needed_by: Option<String>,
    priority: Priority,
    link: Option<String>,
    pub status: Status,
    requester: Requester,
    file: Option<ModelFile>,
    model_details: Option<ModelDetails>,
    photos: Vec<photos::Shown>,
    pub choices: Vec<shown_choices::Shown>,
    history: Vec<history::Shown>,
    created_at: Time,
    updated_at: Time,
    can_edit: bool,
    can_change_priority: bool,
    can_change_photos: bool,
    can_change_holds: bool,
    /// What they can move it to, the main next step first.
    moves: Vec<Move>,
    attempt: i64,
    /// Where Find in store looks.
    store_address: String,
    job_count: i64,
    progress: Option<Progress>,
    print_jobs: Vec<Attempt>,
    /// Of all its print jobs, whichever attempt they are of.
    filament_cost: Option<Cost>,
    next_to_print: Vec<Mark>,
    can_mark_next_to_print: bool,
    can_change_job_count: bool,
    can_link_print_job: bool,
    can_fix_print_jobs: bool,
    can_correct_usage: bool,
    collection: Option<Collection>,
    can_change_collection: bool,
}

#[derive(Serialize)]
pub struct Requester {
    pub id: i64,
    pub username: String,
}

#[derive(Serialize)]
struct ModelFile {
    name: String,
    size: i64,
    /// 3mf or stl.
    kind: String,
    /// It isn't on disk, so it can't be downloaded.
    missing: bool,
}

/// A printer that it is next to print on.
#[derive(Serialize)]
struct Mark {
    printer_id: i64,
    printer_name: String,
}

#[derive(Serialize)]
struct Collection {
    id: i64,
    name: String,
    /// Whether they may see the rest of it.
    can_open: bool,
}

pub async fn get_request(Opens(caller): Opens, State(app): State<App>, uri: Uri) -> Answer {
    let id = id_in_path("request_id", &uri)?;
    read_request(&app, &caller, id).await.map(Json)
}

/// For the route and the MCP tools.
pub async fn read_request(app: &App, caller: &Caller, id: i64) -> Result<Detail, Failure> {
    let settings = CatalogSettings::read(app).await?;
    // One transaction, so every part is as it was at one moment.
    let mut database = app.database.connections().begin().await?;
    let request = PrintRequest::find(&mut database, caller, id).await?;
    let detail = Detail::read(&mut database, app, settings, caller, request).await?;
    database.commit().await?;
    Ok(detail)
}

/// The request after a change, which this commits.
pub async fn answer(
    mut database: Transaction<'static, Sqlite>,
    app: &App,
    settings: CatalogSettings,
    caller: &Caller,
    request: i64,
) -> Answer {
    let request = PrintRequest::find(&mut database, caller, request).await?;
    let detail = Detail::read(&mut database, app, settings, caller, request).await?;
    database.commit().await?;
    Ok(Json(detail))
}

impl Detail {
    async fn read(
        database: &mut SqliteConnection,
        app: &App,
        settings: CatalogSettings,
        caller: &Caller,
        request: PrintRequest,
    ) -> Result<Self, Failure> {
        let status = request.status;
        let runs_printing = runs_printing(caller);
        let sees_every_request = sees_every_request(caller);
        let is_printed = matches!(
            status,
            Status::WaitingOnFilament | Status::Queued | Status::Printing
        );
        let is_ready = is_printed && status != Status::Printing;

        let stock = Stock::read(database).await?;
        let mut model_details = ModelDetails::read(request.model_details.as_deref())?;
        if let Some(details) = &mut model_details {
            details.suggest(&stock, settings.cutoff);
        }
        let details = model_details.as_ref();
        let choices =
            shown_choices::read(database, caller, &request, details, &stock, &settings).await?;
        let progress = progress(database, &request).await?;
        let (print_jobs, filament_cost) =
            print_jobs::read(database, &request, runs_printing).await?;
        let next_to_print = if sees_every_request {
            marks(database, request.id).await?
        } else {
            Vec::new()
        };
        Ok(Self {
            photos: photos::read(database, request.id).await?,
            history: history::read(database, request.id, caller).await?,
            collection: collection(database, caller, &request).await?,
            can_edit: why_not_editable(caller, &request).is_none(),
            can_change_priority: sees_every_request && !status.is_closed(),
            can_change_photos: runs_printing && matches!(status, Status::Done | Status::PickedUp),
            can_change_holds: may_change_holds(caller, status),
            moves: offered(status, movers(caller, &request)),
            can_mark_next_to_print: runs_printing && is_markable(status, progress.as_ref()),
            can_change_job_count: runs_printing && is_printed,
            can_link_print_job: runs_printing && is_ready,
            can_fix_print_jobs: runs_printing && is_printed,
            can_correct_usage: runs_printing,
            can_change_collection: may_collect(caller, &request),
            model_details,
            choices,
            progress,
            print_jobs,
            filament_cost,
            next_to_print,
            file: model_file(app, &request),
            store_address: settings.store_address,
            id: request.id,
            title: request.title,
            notes: request.notes,
            quantity: request.quantity,
            needed_by: request.needed_by,
            priority: request.priority,
            link: request.link,
            status,
            requester: Requester {
                id: request.requester_id,
                username: request.requester,
            },
            created_at: request.created_at,
            updated_at: request.updated_at,
            attempt: request.attempt,
            job_count: request.job_count,
        })
    }
}

/// Whether a request can be marked next to print: it is queued, or it ran out of filament between
/// two of its print jobs.
pub fn is_markable(status: Status, progress: Option<&Progress>) -> bool {
    status == Status::Queued || (status == Status::WaitingOnFilament && progress.is_some())
}

fn model_file(app: &App, request: &PrintRequest) -> Option<ModelFile> {
    let stored_name = request.file_stored_name.as_deref()?;
    Some(ModelFile {
        kind: request.file_kind.clone()?,
        name: request.file_name.clone().unwrap_or_default(),
        size: request.file_size.unwrap_or(0),
        missing: !files::is_there(app, stored_name),
    })
}

async fn marks(database: &mut SqliteConnection, request: i64) -> Result<Vec<Mark>, Failure> {
    let marks = sqlx::query_as!(
        Mark,
        "SELECT printer_id, printer_name FROM next_to_print
         WHERE request_id = ? ORDER BY printer_name",
        request
    )
    .fetch_all(database)
    .await?;
    Ok(marks)
}

/// Its collection, by name. A token reads none (ADR-0031).
async fn collection(
    database: &mut SqliteConnection,
    caller: &Caller,
    request: &PrintRequest,
) -> Result<Option<Collection>, Failure> {
    if caller.user_id().is_none() {
        return Ok(None);
    }
    let found = sqlx::query!(
        "SELECT id, name, owner_id FROM collection WHERE id = ?",
        request.collection_id
    )
    .fetch_optional(database)
    .await?;
    Ok(found.map(|it| Collection {
        id: it.id,
        name: it.name,
        can_open: may_see_collection(caller, it.owner_id),
    }))
}
