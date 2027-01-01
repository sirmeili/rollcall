//! Changing by hand what a request holds: the grams of one of its filaments, or one hold.
//!
//! The request takes no more by itself then, or the change would be undone at once. If it holds
//! all it needs, it is queued. Other requests can take what it let go of.

use axum::Json;
use axum::extract::{RawQuery, State};
use axum::http::Uri;

use super::FILAMENT_CHOICE;
use super::access::may_change_holds;
use super::choices::{self, Choice};
use super::detail::{Answer, Detail, answer};
use super::gates::{ChangesHolds, forbidden};
use super::history::{self, Entry, Kind, Who};
use super::moves::{GRAMS, GRAMS_RANGE, hold_again};
use super::pipeline::{changed, check_seen};
use super::reaction;
use super::request::{PrintRequest, touch};
use super::status::Status;
use crate::answers::Failure;
use crate::app::App;
use crate::callers::Caller;
use crate::catalog::CatalogSettings;
use crate::fields::choice;
use crate::holds;
use crate::query::{
    Query, number_before_last, number_before_three, number_before_two, number_in_path,
};
use crate::sent::Sent;
use crate::spools::grams::with_commas;
use crate::stock::Change;
use crate::values::number;

/// Why a hold ended that somebody changed.
const CHANGED: &str = "changed";

/// `PUT /api/v1/requests/{id}/choices/{choice}/grams`: hold a filament anew, with other grams.
pub async fn set_grams(
    State(app): State<App>,
    uri: Uri,
    Sent {
        caller: ChangesHolds(caller),
        mut fields,
    }: Sent<ChangesHolds>,
) -> Answer {
    let id = fields.of_path(number_before_three("request_id", &uri));
    let choice_id = fields.of_path(number_before_last("choice_id", &uri));
    let seen = fields.required("from_status", choice);
    let grams = fields.required("grams", number);
    let (id, choice_id, seen, grams) = fields.finish(|| Some((id?, choice_id?, seen?, grams?)))?;

    let mut changing = Changing::start(&app, &caller, id, seen).await?;
    let choice = changing.choice(choice_id).await?;
    check_grams(grams)?;
    let change = &mut changing.change;
    let released = holds::release(change, FILAMENT_CHOICE, choice.id, CHANGED).await?;
    hold_again(change, &choice, grams).await?;
    changing.finish(released).await
}

/// `POST /api/v1/requests/{id}/choices/{choice}/holds`: hold grams of one spool, whatever its
/// product is.
pub async fn add_hold(
    State(app): State<App>,
    uri: Uri,
    Sent {
        caller: ChangesHolds(caller),
        mut fields,
    }: Sent<ChangesHolds>,
) -> Answer {
    let id = fields.of_path(number_before_three("request_id", &uri));
    let choice_id = fields.of_path(number_before_last("choice_id", &uri));
    let seen = fields.required("from_status", choice);
    let spool = fields.required("spool_id", number);
    let grams = fields.required("grams", number);
    let (id, choice_id, seen, spool, grams) =
        fields.finish(|| Some((id?, choice_id?, seen?, spool?, grams?)))?;

    let change = HoldChange::Add {
        choice: choice_id,
        spool,
        grams,
    };
    change_holds(&app, &caller, id, seen, change)
        .await
        .map(Json)
}

/// `PUT /api/v1/requests/{id}/holds/{hold}`: hold something else instead.
pub async fn change_hold(
    State(app): State<App>,
    uri: Uri,
    Sent {
        caller: ChangesHolds(caller),
        mut fields,
    }: Sent<ChangesHolds>,
) -> Answer {
    let id = fields.of_path(number_before_two("request_id", &uri));
    let hold = fields.of_path(number_in_path("hold_id", &uri));
    let seen = fields.required("from_status", choice);
    let spool = fields.required("spool_id", number);
    let grams = fields.required("grams", number);
    let (id, hold, seen, spool, grams) =
        fields.finish(|| Some((id?, hold?, seen?, spool?, grams?)))?;

    let change = HoldChange::Replace { hold, spool, grams };
    change_holds(&app, &caller, id, seen, change)
        .await
        .map(Json)
}

/// `DELETE /api/v1/requests/{id}/holds/{hold}`
pub async fn remove_hold(
    ChangesHolds(caller): ChangesHolds,
    State(app): State<App>,
    uri: Uri,
    RawQuery(query): RawQuery,
) -> Answer {
    let mut query = Query::parse(&query.unwrap_or_default());
    let id = query.of_path(number_before_two("request_id", &uri));
    let hold = query.of_path(number_in_path("hold_id", &uri));
    let seen = query.required_choice("from_status");
    let (id, hold, seen) = query.finish(|| Some((id?, hold?, seen?)))?;

    let change = HoldChange::Remove { hold };
    change_holds(&app, &caller, id, seen, change)
        .await
        .map(Json)
}

/// A change of one hold.
pub enum HoldChange {
    /// Hold grams of a spool for one of the request's filaments.
    Add {
        choice: i64,
        spool: i64,
        grams: i64,
    },
    /// Hold something else instead.
    Replace {
        hold: i64,
        spool: i64,
        grams: i64,
    },
    Remove {
        hold: i64,
    },
}

/// For the routes and the MCP tools. `seen` is the status that the caller saw the request in.
pub async fn change_holds(
    app: &App,
    caller: &Caller,
    request: i64,
    seen: Status,
    change: HoldChange,
) -> Result<Detail, Failure> {
    let mut changing = Changing::start(app, caller, request, seen).await?;
    let released = match change {
        HoldChange::Add {
            choice,
            spool,
            grams,
        } => {
            let choice = changing.choice(choice).await?;
            changing.hold(choice.id, spool, grams).await?;
            false
        }
        HoldChange::Replace { hold, spool, grams } => {
            let choice = changing.release(hold).await?;
            changing.hold(choice, spool, grams).await?;
            true
        }
        HoldChange::Remove { hold } => {
            changing.release(hold).await?;
            true
        }
    };
    let Json(shown) = changing.finish(released).await?;
    Ok(shown)
}

/// A change of what one request holds.
struct Changing<'a> {
    app: &'a App,
    caller: &'a Caller,
    settings: CatalogSettings,
    change: Change,
    request: i64,
}

impl<'a> Changing<'a> {
    /// Check that its holds can be changed now, and by this caller. `seen` is the status they saw
    /// the request in.
    async fn start(
        app: &'a App,
        caller: &'a Caller,
        request: i64,
        seen: Status,
    ) -> Result<Self, Failure> {
        let settings = CatalogSettings::read(app).await?;
        let mut change = Change::start(app).await?;
        let request = PrintRequest::find(&mut change, caller, request).await?;
        check_seen(&request, seen)?;
        if !request.status.holds_filament() {
            return Err(forbidden(
                "Holds can be changed only while a request is Approved, Waiting on Filament or \
                 Queued.",
            ));
        }
        if !may_change_holds(caller, request.status) {
            return Err(forbidden(
                "Editors change holds only while a request is Waiting on Filament or Queued.",
            ));
        }
        Ok(Self {
            app,
            caller,
            settings,
            change,
            request: request.id,
        })
    }

    async fn choice(&mut self, id: i64) -> Result<Choice, Failure> {
        let choices = choices::read(&mut self.change, self.request).await?;
        let found = choices.into_iter().find(|choice| choice.id == id);
        found.ok_or(Failure::NotFound("no such filament choice"))
    }

    /// Let go of one of the request's holds. Returns the filament that it was for.
    async fn release(&mut self, hold: i64) -> Result<i64, Failure> {
        let found = sqlx::query!(
            r#"SELECT holder_id, released_at IS NOT NULL AS "is_over!: bool"
               FROM spool_hold JOIN filament_choice AS choice ON choice.id = holder_id
               WHERE spool_hold.id = ? AND holder_type = ? AND request_id = ?"#,
            hold,
            FILAMENT_CHOICE,
            self.request
        )
        .fetch_optional(&mut *self.change)
        .await?;
        let found = found.ok_or(Failure::NotFound("no such hold"))?;
        if found.is_over {
            return Err(changed());
        }
        holds::release_one(&mut self.change, hold, CHANGED).await?;
        Ok(found.holder_id)
    }

    /// Hold grams of one spool: no more than it has, if anyone knows how much that is.
    async fn hold(&mut self, choice: i64, spool: i64, grams: i64) -> Result<(), Failure> {
        check_grams(grams)?;
        let Some(available) = holds::available_on(&mut self.change, spool).await? else {
            let why = "Choose a Sealed or Open spool.";
            return Err(Failure::InForm(vec![("spool_id", why)]));
        };
        if let Some(available) = available.filter(|available| grams > *available) {
            let available = with_commas(available);
            let why = format!("This spool has about {available} g available.");
            return Err(Failure::InField("grams", why));
        }
        let now = self.change.now;
        holds::add(&mut self.change, FILAMENT_CHOICE, choice, spool, grams, now).await
    }

    /// `released` is whether there may be something for other requests now.
    async fn finish(mut self, released: bool) -> Answer {
        let change = &mut self.change;
        let (id, now, who) = (self.request, change.now, Who::of(self.caller));
        history::add(change, id, Kind::HoldsChanged, who, now, Entry::default()).await?;
        touch(change, id, now).await?;
        reaction::check(change, id, now).await?;
        if released {
            reaction::holds_changed_by_hand(change, id, now).await?;
        }
        let database = self.change.finish().await?;
        answer(database, self.app, self.settings, self.caller, id).await
    }
}

fn check_grams(grams: i64) -> Result<(), Failure> {
    if GRAMS.contains(&grams) {
        Ok(())
    } else {
        Err(Failure::InForm(vec![("grams", GRAMS_RANGE)]))
    }
}
