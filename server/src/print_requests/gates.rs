//! Who may use each route about print requests. A handler takes one of these, as it would take a
//! `Viewer` (callers/). Which requests they then see, and what they may do to one, is in
//! `access.rs`.

use axum::extract::FromRequestParts;
use axum::http::StatusCode;
use axum::http::request::Parts;

use super::access::{acts_for_staff, collects, runs_printing, sees_every_request};
use super::has_requests;
use crate::answers::Failure;
use crate::app::App;
use crate::callers::Caller;

pub const NOT_A_REQUESTER: &str = "You can no longer submit or edit print requests.";

/// Anyone who has the Requests pages: Editors, Admins, Requesters, and who ever made a request.
/// It is the gate for moving a request too: which moves they make is the pipeline's.
pub struct Opens(pub Caller);

/// A Requester who signed in.
pub struct Submits {
    pub caller: Caller,
    pub user: i64,
}

/// Someone who signed in and has the Requests pages.
pub struct Edits {
    pub caller: Caller,
    pub user: i64,
}

/// An Editor or Admin, or a machine token of such a role.
pub struct ChangesHolds(pub Caller);

/// An Editor or Admin who signed in.
pub struct RunsPrinting(pub Caller);

/// The same: a photo says who uploaded it.
pub struct ChangesPhotos {
    pub caller: Caller,
    pub user: i64,
}

/// A Requester, Editor or Admin who signed in: who has collections (ADR-0031).
pub struct Collects {
    pub caller: Caller,
    pub user: i64,
}

impl FromRequestParts<App> for Opens {
    type Rejection = Failure;

    async fn from_request_parts(request: &mut Parts, app: &App) -> Result<Self, Failure> {
        let caller = Caller::from_request_parts(request, app).await?;
        let opens = match &caller {
            _ if sees_every_request(&caller) => true,
            Caller::User(user) if user.requester => true,
            Caller::User(user) => {
                let mut database = app.database.connections().acquire().await?;
                has_requests(&mut database, user.id).await?
            }
            _ => false,
        };
        if opens {
            Ok(Self(caller))
        } else {
            Err(forbidden("requires Requester or the editor role"))
        }
    }
}

impl FromRequestParts<App> for Submits {
    type Rejection = Failure;

    async fn from_request_parts(request: &mut Parts, app: &App) -> Result<Self, Failure> {
        match Caller::from_request_parts(request, app).await? {
            Caller::User(user) if user.requester => Ok(Self {
                user: user.id,
                caller: Caller::User(user),
            }),
            _ => Err(forbidden(NOT_A_REQUESTER)),
        }
    }
}

impl FromRequestParts<App> for Edits {
    type Rejection = Failure;

    async fn from_request_parts(request: &mut Parts, app: &App) -> Result<Self, Failure> {
        let Opens(caller) = Opens::from_request_parts(request, app).await?;
        match caller.user_id() {
            Some(user) => Ok(Self { caller, user }),
            None => Err(forbidden(NOT_A_REQUESTER)),
        }
    }
}

impl FromRequestParts<App> for ChangesHolds {
    type Rejection = Failure;

    async fn from_request_parts(request: &mut Parts, app: &App) -> Result<Self, Failure> {
        let caller = Caller::from_request_parts(request, app).await?;
        if acts_for_staff(&caller) {
            Ok(Self(caller))
        } else {
            Err(forbidden("Only an Editor or Admin changes holds."))
        }
    }
}

impl FromRequestParts<App> for RunsPrinting {
    type Rejection = Failure;

    async fn from_request_parts(request: &mut Parts, app: &App) -> Result<Self, Failure> {
        let caller = Caller::from_request_parts(request, app).await?;
        if runs_printing(&caller) {
            Ok(Self(caller))
        } else {
            Err(forbidden(
                "Only a signed-in Editor or Admin marks requests, sets job counts, and fixes and \
                 corrects print jobs.",
            ))
        }
    }
}

impl FromRequestParts<App> for ChangesPhotos {
    type Rejection = Failure;

    async fn from_request_parts(request: &mut Parts, app: &App) -> Result<Self, Failure> {
        let caller = Caller::from_request_parts(request, app).await?;
        match caller.user_id() {
            Some(user) if runs_printing(&caller) => Ok(Self { caller, user }),
            _ => Err(forbidden("Only Editors and Admins add or remove photos.")),
        }
    }
}

impl FromRequestParts<App> for Collects {
    type Rejection = Failure;

    async fn from_request_parts(request: &mut Parts, app: &App) -> Result<Self, Failure> {
        let caller = Caller::from_request_parts(request, app).await?;
        match caller.user_id() {
            Some(user) if collects(&caller) => Ok(Self { caller, user }),
            _ => Err(forbidden(
                "Collections are for signed-in Requesters, Editors and Admins.",
            )),
        }
    }
}

pub fn forbidden(why: &'static str) -> Failure {
    Failure::Refused(StatusCode::FORBIDDEN, why)
}
