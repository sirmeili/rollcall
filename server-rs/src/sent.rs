//! Reading the JSON body of a request that changes something.

use axum::body::{Body, Bytes};
use axum::extract::{FromRequest, FromRequestParts, Request};
use axum::http::header::CONTENT_TYPE;
use axum::http::{HeaderMap, StatusCode};
use http_body_util::{BodyExt, LengthLimitError, Limited};

use crate::answers::Failure;
use crate::app::App;
use crate::around::LARGEST_BODY;
use crate::fields::Fields;
use crate::headers::latin1;
use crate::json::{self, Json, Mistake};

/// Who is asking, and the fields of the body they sent. A handler takes one as its last
/// argument, and says who may ask: `Sent<Admin>`, `Sent<SignedIn>`, or `Sent<Anyone>`.
///
/// It is one argument because of the order in which the mistakes are told: a body that isn't
/// JSON first, then a caller who may not ask, then a field that isn't right.
pub struct Sent<C> {
    pub caller: C,
    pub fields: Fields,
}

/// For a route that asks for no session or token, such as signing in.
pub struct Anyone;

impl FromRequestParts<App> for Anyone {
    type Rejection = Failure;

    async fn from_request_parts(
        _: &mut axum::http::request::Parts,
        _: &App,
    ) -> Result<Self, Failure> {
        Ok(Self)
    }
}

impl<C: FromRequestParts<App, Rejection = Failure>> FromRequest<App> for Sent<C> {
    type Rejection = Failure;

    async fn from_request(request: Request, app: &App) -> Result<Self, Failure> {
        let (mut head, body) = request.into_parts();
        let body = read_body(body, LARGEST_BODY).await?;
        let body = if body.is_empty() {
            None
        } else if is_json(&head.headers) {
            Some(json::parse(&body).map_err(not_json)?)
        } else {
            // Not looked at. A page on another site can send a form or plain text, but can't say
            // that it is JSON.
            Some(Json::BrokenText)
        };
        let caller = C::from_request_parts(&mut head, app).await?;
        let fields = Fields::of_body(body);
        Ok(Self { caller, fields })
    }
}

/// The whole body, unless it is larger than `most` bytes.
pub async fn read_body(body: Body, most: usize) -> Result<Bytes, Failure> {
    let body = Limited::new(body, most).collect().await;
    Ok(body.map_err(not_whole)?.to_bytes())
}

fn not_whole(error: Box<dyn std::error::Error + Send + Sync>) -> Failure {
    if error.is::<LengthLimitError>() {
        Failure::TooLarge
    } else {
        // The client went away, so nobody reads this.
        unreadable()
    }
}

fn not_json(mistake: Mistake) -> Failure {
    match mistake {
        Mistake::At(character) => Failure::NotJson(character),
        Mistake::Unreadable => unreadable(),
    }
}

fn unreadable() -> Failure {
    let why = "There was an error parsing the body";
    Failure::Refused(StatusCode::BAD_REQUEST, why)
}

/// `application/json`, or a kind of it such as `application/geo+json`.
fn is_json(headers: &HeaderMap) -> bool {
    let Some(content_type) = headers.get(CONTENT_TYPE) else {
        return false;
    };
    let content_type = latin1(content_type).to_lowercase();
    let without_parameters = content_type.split(';').next().unwrap_or_default().trim();
    without_parameters
        .strip_prefix("application/")
        .is_some_and(|kind| kind == "json" || (kind.ends_with("+json") && !kind.contains('/')))
}
