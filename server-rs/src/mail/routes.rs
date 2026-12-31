//! `/api/v1/settings/email/status` and `/test`: whether sending works, and an email to try it.

use axum::Json;
use axum::extract::State;
use axum::http::StatusCode;
use serde::{Deserialize, Serialize};

use super::message::Email;
use super::sender::Last;
use crate::answers::Failure;
use crate::app::App;
use crate::callers::Admin;
use crate::forward::get_from_python;

/// Answered by the Python server's `front_door.py`, only to the front door.
const PYTHONS_LAST: &str = "/front-door/email";

/// When an email last went well, and when one last didn't. The times are as they are shown.
#[derive(Deserialize, Serialize)]
struct Shown {
    last_success: Option<String>,
    last_failure: Option<ShownFailure>,
}

#[derive(Deserialize, Serialize)]
struct ShownFailure {
    at: String,
    message: String,
}

#[derive(Serialize)]
pub struct Status {
    /// Whether email is set up.
    on: bool,
    #[serde(flatten)]
    last: Shown,
}

/// The Python server still sends the notifications, so this shows the last email of either.
pub async fn get_status(State(app): State<App>, _: Admin) -> Result<Json<Status>, Failure> {
    let on = app.mail.is_on().await?;
    let pythons = get_from_python(&app.python, PYTHONS_LAST).await;
    let pythons = pythons
        .map_err(|error| error.to_string())
        .and_then(|body| serde_json::from_slice(&body).map_err(|error| error.to_string()));
    let pythons: Shown = pythons.map_err(|error| {
        eprintln!("rollcall: no email status from the Python server: {error}");
        Failure::Starting
    })?;
    let last = Shown::from(app.mail.last()).or_later(pythons);
    Ok(Json(Status { on, last }))
}

impl From<Last> for Shown {
    fn from(last: Last) -> Self {
        Self {
            last_success: last.success.map(|at| at.shown()),
            last_failure: last.failure.map(|(at, why)| ShownFailure {
                at: at.shown(),
                message: why.to_string(),
            }),
        }
    }
}

impl Shown {
    fn or_later(self, other: Self) -> Self {
        // Without the Z, a whole second comes before its parts.
        let moment = |at: &str| at.trim_end_matches('Z').to_owned();
        Self {
            last_success: [self.last_success, other.last_success]
                .into_iter()
                .flatten()
                .max_by_key(|at| moment(at)),
            last_failure: [self.last_failure, other.last_failure]
                .into_iter()
                .flatten()
                .max_by_key(|failure| moment(&failure.at)),
        }
    }
}

#[derive(Serialize)]
pub struct TestResult {
    ok: bool,
    message: String,
}

/// Send a test email to the signed-in Admin with the saved settings, and wait for the result.
pub async fn send_test_email(
    State(app): State<App>,
    Admin(caller): Admin,
) -> Result<Json<TestResult>, Failure> {
    let result = |ok, message| Ok(Json(TestResult { ok, message }));
    let Some(user) = caller.user_id() else {
        let why = "only a signed-in Admin can send a test email";
        return Err(Failure::Refused(StatusCode::FORBIDDEN, why));
    };
    let address = sqlx::query_scalar!("SELECT email FROM user WHERE id = ?", user)
        .fetch_one(app.database.connections())
        .await?;
    let Some(address) = address else {
        let why = "Add your email address on Account first.";
        return result(false, why.to_owned());
    };
    if !app.test_emails.begin() {
        let why = "Wait a few seconds before sending another test email.";
        return Err(Failure::Refused(StatusCode::TOO_MANY_REQUESTS, why));
    }
    let email = test_email(address.clone());
    // In a task of its own, so it is also sent if the client doesn't wait for the answer.
    let sending = tokio::spawn(async move { app.mail.send_now(&email).await });
    let sent = sending.await;
    match sent.map_err(|error| Failure::broken("sending a test email", error))? {
        Ok(()) => result(true, format!("Sent a test email to {address}.")),
        Err(error) => result(false, error.to_string()),
    }
}

fn test_email(to: String) -> Email {
    let sentence = "This is a test email from RollCall. Email is set up and working.";
    Email {
        to,
        subject: "RollCall test email".to_owned(),
        text: format!("{sentence}\n"),
        html: format!("<!doctype html><html><body><p>{sentence}</p></body></html>"),
        images: Vec::new(),
    }
}
