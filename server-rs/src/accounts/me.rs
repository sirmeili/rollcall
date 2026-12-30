//! `/api/v1/auth/me` and `/password`: a user's own account.

use axum::Extension;
use axum::Json;
use axum::extract::State;
use axum::http::{HeaderMap, StatusCode};
use serde::Serialize;
use sqlx::SqliteConnection;

use super::email::stored_address;
use super::notifications::{Chosen, Person, Setting, choose, settings};
use super::rules::check_password;
use super::sign_in::{LONGEST_PASSWORD, too_many};
use crate::answers::Failure;
use crate::app::App;
use crate::callers::{Role, SignedIn};
use crate::client;
use crate::fields::text;
use crate::forward::Peer;
use crate::passwords::{hash_password, is_password};
use crate::saved;
use crate::sent::Sent;

/// More than any address. It only keeps out what is no address at all.
pub const LONGEST_EMAIL: usize = 1024;
/// More than there are settings to choose.
const MOST_CHOICES: usize = 64;

/// What the web app must know about the user, and about the server as this user sees it.
#[derive(Serialize)]
pub struct Me {
    id: i64,
    username: String,
    role: Role,
    requester: bool,
    email: Option<String>,
    /// The time zone in which the web app shows every time.
    time_zone: String,
    /// Which currency the prices are in, such as USD. They are never converted.
    currency: String,
    /// Whether they ever made a print request, and so see the Requests page.
    has_requests: bool,
    notifications: Vec<Setting>,
    /// Whether the server can send email.
    email_set_up: bool,
    /// Whether they have a phone that notifications can go to.
    phone_registered: bool,
}

pub async fn read(database: &mut SqliteConnection, user_id: i64, app: &App) -> Result<Me, Failure> {
    let user = sqlx::query!(
        r#"SELECT username, role AS "role: Role", requester AS "requester: bool", email,
                  EXISTS (SELECT * FROM print_request WHERE requester_id = user.id)
                      AS "has_requests!: bool",
                  EXISTS (SELECT * FROM push_endpoint JOIN device ON device.id = device_id
                          WHERE device.user_id = user.id AND revoked_at IS NULL)
                      AS "phone_registered!: bool"
           FROM user WHERE id = ?"#,
        user_id
    )
    .fetch_one(&mut *database)
    .await?;
    let person = Person {
        id: user_id,
        role: user.role,
        requester: user.requester,
        has_requests: user.has_requests,
    };
    let set = &app.settings;
    let time_zone = saved::text(&mut *database, "tz", set.time_zone.as_deref()).await?;
    let currency = saved::text(&mut *database, "currency", Some(&set.currency)).await?;
    let smtp_host = saved::text(&mut *database, "smtp_host", set.smtp_host.as_deref()).await?;
    Ok(Me {
        id: user_id,
        username: user.username,
        role: user.role,
        requester: user.requester,
        email: user.email,
        time_zone: time_zone.unwrap_or("UTC".to_owned()),
        currency: currency.unwrap_or("USD".to_owned()),
        has_requests: user.has_requests,
        notifications: settings(database, &person).await?,
        email_set_up: smtp_host.is_some(),
        phone_registered: user.phone_registered,
    })
}

pub async fn get_me(SignedIn(user): SignedIn, State(app): State<App>) -> Result<Json<Me>, Failure> {
    // One transaction, so every part is as it was at one moment.
    let mut database = app.database.connections().begin().await?;
    let me = read(&mut database, user.id, &app).await?;
    database.commit().await?;
    Ok(Json(me))
}

/// Change the email address and what the user wants to be told. What isn't sent stays.
pub async fn update_me(
    State(app): State<App>,
    Sent {
        caller: SignedIn(user),
        mut fields,
    }: Sent<SignedIn>,
) -> Result<Json<Me>, Failure> {
    let has_email = fields.has("email");
    let email = fields.optional("email", text(0, LONGEST_EMAIL));
    let choices = fields.list("notifications", MOST_CHOICES, Chosen::read)?;
    fields.finish(|| Some(()))?;
    let email = stored_address(email.as_deref())?;

    let mut database = app.database.write().await?;
    if has_email {
        sqlx::query!("UPDATE user SET email = ? WHERE id = ?", email, user.id)
            .execute(&mut *database)
            .await?;
    }
    let person = sqlx::query_as!(
        Person,
        r#"SELECT id, role AS "role: Role", requester AS "requester: bool",
                  EXISTS (SELECT * FROM print_request WHERE requester_id = user.id)
                      AS "has_requests!: bool"
           FROM user WHERE id = ?"#,
        user.id
    )
    .fetch_one(&mut *database)
    .await?;
    choose(&mut database, &person, &choices).await?;
    let me = read(&mut database, user.id, &app).await?;
    database.commit().await?;
    Ok(Json(me))
}

/// Change the user's own password. Their other sessions end; this one stays.
pub async fn change_password(
    State(app): State<App>,
    Extension(Peer(peer)): Extension<Peer>,
    headers: HeaderMap,
    Sent {
        caller: SignedIn(user),
        mut fields,
    }: Sent<SignedIn>,
) -> Result<StatusCode, Failure> {
    let current = fields.required("current_password", text(1, LONGEST_PASSWORD));
    let new = fields.required("new_password", text(1, LONGEST_PASSWORD));
    let (current, new) = fields.finish(|| Some((current?, new?)))?;

    let address = client::address(peer.ip(), &headers, &app.settings);
    if app.sign_ins.is_blocked(&user.username, address) {
        return Err(too_many());
    }
    let stored = sqlx::query_scalar!("SELECT password_hash FROM user WHERE id = ?", user.id)
        .fetch_one(app.database.connections())
        .await?;
    if !is_password(&current, Some(&stored)).await? {
        app.sign_ins.failed(&user.username, address);
        return Err(wrong_password());
    }
    check_password(&new)?;
    let new = hash_password(&new).await?;

    let now = app.now().stored();
    let mut database = app.database.write().await?;
    // Hashing took a while. If the password was changed or the user disabled meanwhile, the
    // current one is no longer right.
    let changed = sqlx::query!(
        "UPDATE user SET password_hash = ?, password_changed_at = ?
         WHERE id = ? AND password_hash = ? AND disabled_at IS NULL",
        new,
        now,
        user.id,
        stored
    )
    .execute(&mut *database)
    .await?;
    if changed.rows_affected() == 0 {
        return Err(wrong_password());
    }
    sqlx::query!(
        "DELETE FROM session WHERE user_id = ? AND id != ?",
        user.id,
        user.session
    )
    .execute(&mut *database)
    .await?;
    database.commit().await?;
    Ok(StatusCode::NO_CONTENT)
}

fn wrong_password() -> Failure {
    Failure::Refused(StatusCode::FORBIDDEN, "current password is wrong")
}
