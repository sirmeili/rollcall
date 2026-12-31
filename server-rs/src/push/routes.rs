//! `/api/v1/push`: a user's phone registers for phone notifications, with the signed-in session.
//!
//! That counts from anywhere, unlike a phone's own token (ADR-0006), so a phone can also
//! register away from home. Each route takes only the user's own phone that isn't revoked.

use axum::Json;
use axum::extract::{Path, State};
use axum::http::StatusCode;
use axum::http::header::CACHE_CONTROL;
use axum::response::IntoResponse;
use serde::Serialize;

use super::firebase::{Client, saved_firebase};
use super::payload::PhoneNotification;
use super::registration::{Registration, read_registration};
use super::sender::{Outcome, Push};
use crate::answers::Failure;
use crate::app::App;
use crate::callers::SignedIn;
use crate::devices::must_be_own_phone;
use crate::sent::Sent;
use crate::times::Time;

const NOT_REGISTERED: &str = "This phone isn't registered for phone notifications.";

/// What a phone registers with.
#[derive(Serialize)]
struct Config {
    vapid_public_key: String,
    /// None: Firebase is off, so a phone can only register for Web Push.
    firebase: Option<Client>,
}

pub async fn get_config(State(app): State<App>, _: SignedIn) -> Result<impl IntoResponse, Failure> {
    let firebase = saved_firebase(&app.database, &app.settings).await?;
    let config = Config {
        vapid_public_key: app.push.keys.public.clone(),
        firebase: firebase.map(|firebase| firebase.client),
    };
    Ok(([(CACHE_CONTROL, "no-store")], Json(config)))
}

#[derive(Serialize)]
pub struct Registered {
    device_id: String,
    route: &'static str,
    registered_at: Time,
}

/// Register the phone, or change where it is reached. The app sends this each time it starts.
/// When nothing changed, what is known about earlier messages is kept, so that a phone that
/// stopped getting them is still dropped (stale.rs).
pub async fn register(
    State(app): State<App>,
    Path(phone): Path<String>,
    Sent {
        caller: SignedIn(user),
        fields,
    }: Sent<SignedIn>,
) -> Result<Json<Registered>, Failure> {
    let new = read_registration(fields)?;
    let mut database = app.database.write().await?;
    must_be_own_phone(&phone, &user, &mut database).await?;
    let Registration {
        route,
        endpoint,
        public_key,
        auth,
    } = new;
    let now = app.now();
    let stored = now.stored();
    sqlx::query!(
        "INSERT INTO push_endpoint
             (device_id, route, endpoint, p256dh, auth, registered_at, failures)
         VALUES (?, ?, ?, ?, ?, ?, 0)
         ON CONFLICT (device_id) DO UPDATE
         SET route = excluded.route, endpoint = excluded.endpoint, p256dh = excluded.p256dh,
             auth = excluded.auth, registered_at = excluded.registered_at,
             last_success_at = NULL, failures = 0, failing_since = NULL
         WHERE (route, endpoint, p256dh, auth) IS NOT
               (excluded.route, excluded.endpoint, excluded.p256dh, excluded.auth)",
        phone,
        route,
        endpoint,
        public_key,
        auth,
        stored
    )
    .execute(&mut *database)
    .await?;
    let registered_at = sqlx::query_scalar!(
        r#"SELECT registered_at AS "at: Time" FROM push_endpoint WHERE device_id = ?"#,
        phone
    )
    .fetch_one(&mut *database)
    .await?;
    database.commit().await?;
    Ok(Json(Registered {
        device_id: phone,
        route,
        registered_at,
    }))
}

/// Forget where the phone is reached, as the app asks when it is unlinked or signed out. Doing
/// it again changes nothing.
pub async fn remove(
    State(app): State<App>,
    Path(phone): Path<String>,
    SignedIn(user): SignedIn,
) -> Result<StatusCode, Failure> {
    let mut database = app.database.write().await?;
    must_be_own_phone(&phone, &user, &mut database).await?;
    sqlx::query!("DELETE FROM push_endpoint WHERE device_id = ?", phone)
        .execute(&mut *database)
        .await?;
    database.commit().await?;
    Ok(StatusCode::NO_CONTENT)
}

#[derive(Serialize)]
pub struct TestResult {
    ok: bool,
    message: String,
}

/// Send a test notification to the phone, and wait for the result.
pub async fn send_test(
    State(app): State<App>,
    Path(phone): Path<String>,
    SignedIn(user): SignedIn,
) -> Result<Json<TestResult>, Failure> {
    let mut database = app.database.connections().acquire().await?;
    must_be_own_phone(&phone, &user, &mut database).await?;
    let registered = sqlx::query!("SELECT route FROM push_endpoint WHERE device_id = ?", phone)
        .fetch_optional(&mut *database)
        .await?;
    // Given back before sending, which can take a while.
    drop(database);
    if registered.is_none() {
        return Err(Failure::Refused(StatusCode::CONFLICT, NOT_REGISTERED));
    }
    if !app.test_phone_notifications.begin_for(&phone) {
        let why = "Wait a few seconds before sending another test notification.";
        return Err(Failure::Refused(StatusCode::TOO_MANY_REQUESTS, why));
    }
    let payload = test_notification().payload();
    // In a task of its own, so it is also sent if the client doesn't wait for the answer.
    let sending = tokio::spawn(async move { app.push.send_now(&Push { phone, payload }).await });
    let outcome = sending.await;
    let outcome = outcome.map_err(|error| Failure::broken("sending a test", error))?;
    let message = match outcome {
        Outcome::Sent => {
            let message = "Sent a test notification to this phone.".to_owned();
            return Ok(Json(TestResult { ok: true, message }));
        }
        Outcome::NotRegistered => NOT_REGISTERED.to_owned(),
        Outcome::NoFirebase => "Firebase isn't set up on this server.".to_owned(),
        Outcome::Gone => "This phone's push endpoint is gone.".to_owned(),
        Outcome::Failed(why) | Outcome::Refused(why) => why,
    };
    Ok(Json(TestResult { ok: false, message }))
}

fn test_notification() -> PhoneNotification {
    PhoneNotification {
        kind: "test".to_owned(),
        title: "Test notification".to_owned(),
        text: "Phone notifications work on this phone.".to_owned(),
        path: "/".to_owned(),
        photo: None,
    }
}
