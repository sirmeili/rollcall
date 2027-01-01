//! `POST /api/v1/requests/{id}/moves`: moving a request to another status.
//!
//! Approving a request, or printing a failed one again, says how many grams of each filament it
//! needs. They are held at once, and if there aren't enough, the request waits for filament.

use std::collections::HashMap;

use axum::Json;
use axum::extract::State;
use axum::http::Uri;
use uuid::Uuid;

use super::access::movers;
use super::active::product_of;
use super::choices::{self, Choice};
use super::detail::{Answer, Detail, answer};
use super::gates::Opens;
use super::history::Who;
use super::notices::{self, Moved};
use super::pipeline::{check, move_on, record};
use super::request::PrintRequest;
use super::status::Status;
use super::{FILAMENT_CHOICE, photos};
use crate::answers::Failure;
use crate::app::App;
use crate::callers::Caller;
use crate::catalog::CatalogSettings;
use crate::fields::{any_text, choice};
use crate::holds;
use crate::query::number_before_last;
use crate::sent::Sent;
use crate::shopping_list::product_for_color;
use crate::stock::Change;
use crate::values::uuid;

/// The most filaments that a request has.
pub const MOST_CHOICES: usize = 20;
/// The grams of one filament, or of one hold.
pub const GRAMS: std::ops::RangeInclusive<i64> = 1..=100_000;
pub const GRAMS_RANGE: &str = "Grams must be 1 to 100,000.";

pub async fn move_request(
    State(app): State<App>,
    uri: Uri,
    Sent {
        caller: Opens(caller),
        mut fields,
    }: Sent<Opens>,
) -> Answer {
    let id = fields.of_path(number_before_last("request_id", &uri));
    let from = fields.required("from_status", choice);
    let to = fields.required("to_status", choice);
    let note = fields.or_default("note", String::new(), any_text);
    let photos = fields.values_if_any("photo_ids", photos::MOST_PHOTOS, uuid);
    let grams = fields.numbers_by_number("grams", MOST_CHOICES);
    let asked = fields.finish(|| {
        Some(MoveAsked {
            request: id?,
            from: from?,
            to: to?,
            note: note?,
            photos,
            grams,
        })
    })?;
    make_move(&app, &caller, asked).await.map(Json)
}

/// A move that somebody wants to make.
pub struct MoveAsked {
    pub request: i64,
    /// The status that they saw it in.
    pub from: Status,
    pub to: Status,
    pub note: String,
    /// Photos that were uploaded.
    pub photos: Vec<Uuid>,
    /// Of each filament, by its ID.
    pub grams: HashMap<i64, i64>,
}

/// For the route and the MCP tool.
pub async fn make_move(app: &App, caller: &Caller, asked: MoveAsked) -> Result<Detail, Failure> {
    let MoveAsked {
        request: id,
        from,
        to,
        note,
        photos: photo_ids,
        grams,
    } = asked;
    let settings = CatalogSettings::read(app).await?;
    let mut change = Change::start(app).await?;
    let request = PrintRequest::find(&mut change, caller, id).await?;
    let (the_move, note) = check(&request, from, to, movers(caller, &request), &note)?;
    let who = Who::of(caller);
    let mut then = None;
    match (from, to) {
        (_, Status::Approved) => {
            record(&mut change, &request, to, who, &note).await?;
            let choices = choices::read(&mut change, id).await?;
            check_grams(&choices, &grams)?;
            give_products(&mut change, &choices, caller).await?;
            let next = hold(&mut change, &choices, &grams).await?;
            let now = change.now;
            move_on(&mut change, id, Status::Approved, next, now, None).await?;
            then = Some(next);
        }
        // It is printed again. This is one move, whichever of the two statuses it goes to.
        (Status::Failed, Status::Queued) => {
            let choices = choices::read(&mut change, id).await?;
            check_grams(&choices, &grams)?;
            let next = hold(&mut change, &choices, &grams).await?;
            sqlx::query!("UPDATE print_request SET job_count = 1 WHERE id = ?", id)
                .execute(&mut *change)
                .await?;
            record(&mut change, &request, next, who, &note).await?;
        }
        _ if !grams.is_empty() => {
            let why = "Grams are given only when approving or reprinting.";
            return Err(Failure::InForm(vec![("grams", why)]));
        }
        _ => record(&mut change, &request, to, who, &note).await?,
    }
    let photos = if photo_ids.is_empty() {
        Vec::new()
    } else if the_move.photos {
        photos::add(&mut change, id, &photo_ids, caller.user_id()).await?
    } else {
        let why = "Photos can be added only when moving a request to Done.";
        return Err(photos::refused(why));
    };

    let database = change.finish().await?;
    let Json(shown) = answer(database, app, settings, caller, id).await?;
    let moved = Moved {
        the_move,
        then,
        note,
        by: caller.user_id(),
        photos,
    };
    notices::moved(app, &request, &moved).await;
    Ok(shown)
}

/// Each of the request's filaments needs its grams, and nothing else has any.
fn check_grams(choices: &[Choice], grams: &HashMap<i64, i64>) -> Result<(), Failure> {
    let is_known = |id: &i64| choices.iter().any(|choice| choice.id == *id);
    if !grams.keys().all(is_known) {
        let why = "Give grams only for its filaments.";
        return Err(Failure::InForm(vec![("grams", why)]));
    }
    let problems: Vec<(String, String)> = choices
        .iter()
        .filter_map(|choice| {
            let problem = match grams.get(&choice.id) {
                None => "Give the grams for this filament.",
                Some(grams) if !GRAMS.contains(grams) => GRAMS_RANGE,
                Some(_) => return None,
            };
            Some((format!("grams.{}", choice.id), problem.to_owned()))
        })
        .collect();
    if problems.is_empty() {
        Ok(())
    } else {
        Err(Failure::InSettings(problems))
    }
}

/// Give each color that no product is linked to one, so that what is short of it is on the
/// shopping list. A color that has left the catalog gets none.
async fn give_products(
    change: &mut Change,
    choices: &[Choice],
    caller: &Caller,
) -> Result<(), Failure> {
    for color in choices.iter().filter_map(|choice| choice.color.as_deref()) {
        product_for_color(change, color, caller).await?;
    }
    Ok(())
}

/// Hold these grams of each filament, which must have some. Returns where the request goes: it is
/// queued if there were enough.
async fn hold(
    change: &mut Change,
    choices: &[Choice],
    grams: &HashMap<i64, i64>,
) -> Result<Status, Failure> {
    let mut next = Status::Queued;
    for choice in choices {
        let grams = grams.get(&choice.id).copied().unwrap_or(0);
        if hold_again(change, choice, grams).await? > 0 {
            next = Status::WaitingOnFilament;
        }
    }
    Ok(next)
}

/// Give a filament that holds nothing its grams, and hold them. Returns how many are missing.
pub async fn hold_again(change: &mut Change, choice: &Choice, grams: i64) -> Result<i64, Failure> {
    sqlx::query!(
        "UPDATE filament_choice SET grams = ? WHERE id = ?",
        grams,
        choice.id
    )
    .execute(&mut **change)
    .await?;
    let product = product_of(change, choice.product, choice.color.as_deref()).await?;
    let Some(product) = product else {
        return Ok(grams);
    };
    let now = change.now;
    holds::place(change, FILAMENT_CHOICE, choice.id, product, grams, now).await
}
