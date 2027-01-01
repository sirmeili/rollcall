//! The tools for print requests: reading them, moving one, and changing what one holds.

use serde::{Deserialize, Serialize};

use crate::answers::Failure;
use crate::app::App;
use crate::callers::Caller;
use crate::fields::{Choice, Fields, any_text, choice, flag};
use crate::holds::Held;
use crate::print_requests::{
    Detail, Filter, HoldChange, MOST_CHOICES, MoveAsked, Row, ShownChoice, Status, change_holds,
    make_move, read_request, read_requests,
};
use crate::values::number;

#[derive(Deserialize, PartialEq)]
#[serde(rename_all = "snake_case")]
enum Tab {
    Active,
    Closed,
}

impl Choice for Tab {
    const NAMES: &'static str = "'active' or 'closed'";
}

pub async fn list(app: &App, caller: &Caller, mut fields: Fields) -> Result<Vec<Row>, Failure> {
    let tab = fields.or_default("tab", Tab::Active, choice);
    let statuses = fields.values_if_any("status", usize::MAX, choice);
    let mine = fields.or_default("mine", false, flag);
    let filter = fields.finish_with_others(|| {
        Some(Filter {
            is_closed: tab? == Tab::Closed,
            statuses,
            mine: mine?,
            collection: None,
        })
    })?;
    read_requests(app, caller, filter).await
}

pub async fn get(app: &App, caller: &Caller, mut fields: Fields) -> Result<Detail, Failure> {
    let id = fields.required("request_id", number);
    let id = fields.finish_with_others(|| id)?;
    read_request(app, caller, id).await
}

/// Whether there is filament enough for a request.
#[derive(Serialize)]
pub struct Check {
    id: i64,
    title: String,
    status: Status,
    choices: Vec<ChoiceCheck>,
}

/// One of its filaments. The grams are None while the request holds nothing: before it is
/// approved, and once it is printed or closed.
#[derive(Serialize)]
struct ChoiceCheck {
    id: i64,
    name: String,
    product_id: Option<i64>,
    catalog_color: Option<String>,
    /// For all the copies.
    wanted_g: Option<i64>,
    held_g: Option<i64>,
    short_g: Option<i64>,
    covered: Option<bool>,
    /// When it is short: what isn't held of its product.
    available_g: Option<i64>,
}

impl From<ShownChoice> for ChoiceCheck {
    fn from(choice: ShownChoice) -> Self {
        let held = |holds: Vec<Held>| holds.iter().map(|hold| hold.grams).sum();
        Self {
            id: choice.id,
            name: choice.filament.name,
            product_id: choice.filament.product_id,
            catalog_color: choice.filament.catalog_color,
            wanted_g: choice.grams,
            held_g: choice.holds.map(held),
            short_g: choice.short_g,
            covered: choice.short_g.map(|short| short == 0),
            available_g: choice
                .available_g
                .filter(|_| choice.short_g.is_some_and(|short| short != 0)),
        }
    }
}

pub async fn check(app: &App, caller: &Caller, fields: Fields) -> Result<Check, Failure> {
    let request = get(app, caller, fields).await?;
    Ok(Check {
        id: request.id,
        title: request.title,
        status: request.status,
        choices: request.choices.into_iter().map(ChoiceCheck::from).collect(),
    })
}

pub async fn set_status(app: &App, caller: &Caller, mut fields: Fields) -> Result<Detail, Failure> {
    let request = fields.required("request_id", number);
    let from = fields.required("from_status", choice);
    let to = fields.required("to_status", choice);
    let note = fields.or_default("note", String::new(), any_text);
    let grams = fields.numbers_by_number("grams", MOST_CHOICES);
    let asked = fields.finish_with_others(|| {
        Some(MoveAsked {
            request: request?,
            from: from?,
            to: to?,
            note: note?,
            photos: Vec::new(),
            grams,
        })
    })?;
    make_move(app, caller, asked).await
}

pub async fn add_hold(app: &App, caller: &Caller, mut fields: Fields) -> Result<Detail, Failure> {
    let request = fields.required("request_id", number);
    let choice_id = fields.required("choice_id", number);
    let seen = fields.required("from_status", choice);
    let spool = fields.required("spool_id", number);
    let grams = fields.required("grams", number);
    let (request, seen, change) = fields.finish_with_others(|| {
        let (choice, spool, grams) = (choice_id?, spool?, grams?);
        Some((
            request?,
            seen?,
            HoldChange::Add {
                choice,
                spool,
                grams,
            },
        ))
    })?;
    change_holds(app, caller, request, seen, change).await
}

pub async fn set_hold(app: &App, caller: &Caller, mut fields: Fields) -> Result<Detail, Failure> {
    let request = fields.required("request_id", number);
    let hold = fields.required("hold_id", number);
    let seen = fields.required("from_status", choice);
    let spool = fields.required("spool_id", number);
    let grams = fields.required("grams", number);
    let (request, seen, change) = fields.finish_with_others(|| {
        let (hold, spool, grams) = (hold?, spool?, grams?);
        Some((request?, seen?, HoldChange::Replace { hold, spool, grams }))
    })?;
    change_holds(app, caller, request, seen, change).await
}

pub async fn release_hold(
    app: &App,
    caller: &Caller,
    mut fields: Fields,
) -> Result<Detail, Failure> {
    let request = fields.required("request_id", number);
    let hold = fields.required("hold_id", number);
    let seen = fields.required("from_status", choice);
    let (request, hold, seen) = fields.finish_with_others(|| Some((request?, hold?, seen?)))?;
    change_holds(app, caller, request, seen, HoldChange::Remove { hold }).await
}
