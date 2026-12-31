//! The web app's sessions: one for each browser a user signed in with.

use std::sync::{Arc, OnceLock};

use axum::http::header::COOKIE;
use axum::http::request::Parts;
use axum::http::{HeaderMap, HeaderValue};
use sqlx::SqliteConnection;
use sqlx::sqlite::SqliteExecutor;
use time::Duration;

use super::{Role, check_write_header};
use crate::answers::Failure;
use crate::app::App;
use crate::hash::hash;
use crate::headers::latin1;
use crate::numbers::whole_number;
use crate::random;
use crate::saved;
use crate::times::Time;

const SESSION_COOKIE: &str = "rc_session";
/// A session's last use is saved at most this often, not on every request.
const LAST_SEEN_STEP: Duration = Duration::minutes(5);
/// When the number of days has been cleared in the app.
const DEFAULT_DAYS: i64 = 30;

/// Where the cookie of a renewed session waits, on the request, until there is an answer to put
/// it on (`around.rs`).
#[derive(Clone, Default)]
pub struct RenewedCookie(pub Arc<OnceLock<HeaderValue>>);

/// Who signed in.
pub struct User {
    pub id: i64,
    pub username: String,
    pub role: Role,
    /// Whether they may ask for prints, which no role allows (ADR-0017).
    pub requester: bool,
    /// The session of this request.
    pub session: i64,
}

/// Check that the request has the cookie of a session that hasn't ended, and keep it going.
pub async fn check(request: &Parts, app: &App) -> Result<User, Failure> {
    let token = session_cookie(&request.headers).ok_or(Failure::NotSignedIn)?;
    let token_hash = hash(&token);
    let connections = app.database.connections();
    let session = sqlx::query!(
        r#"SELECT session.id AS "id!", expires_at AS "expires_at: Time",
                  last_seen_at AS "last_seen_at: Time",
                  disabled_at IS NOT NULL AS "disabled: bool",
                  user_id, username, role AS "role: Role",
                  requester AS "requester: bool"
           FROM session JOIN user ON user.id = session.user_id WHERE token_hash = ?"#,
        token_hash
    )
    .fetch_optional(connections)
    .await?
    .ok_or(Failure::NotSignedIn)?;

    let now = app.now();
    if session.expires_at <= now || session.disabled {
        sqlx::query!("DELETE FROM session WHERE id = ?", session.id)
            .execute(connections)
            .await?;
        return Err(Failure::NotSignedIn);
    }
    if now.since(session.last_seen_at) >= LAST_SEEN_STEP {
        let now = now.stored();
        sqlx::query!(
            "UPDATE session SET last_seen_at = ? WHERE id = ?",
            now,
            session.id
        )
        .execute(connections)
        .await?;
    }
    check_write_header(&request.method, &request.headers)?;

    // A session in use is renewed once less than half its time is left, so only one that isn't
    // used ends by itself.
    let days = session_days(connections, app).await?;
    if session.expires_at.since(now) < Duration::days(days) / 2 {
        let end = now.plus_days(days).stored();
        sqlx::query!(
            "UPDATE session SET expires_at = ? WHERE id = ?",
            end,
            session.id
        )
        .execute(connections)
        .await?;
        if let Some(RenewedCookie(waiting)) = request.extensions.get() {
            // Only this sets it, once for each request.
            let _ = waiting.set(cookie(&token, days, app.settings.cookie_secure)?);
        }
    }
    Ok(User {
        id: session.user_id,
        username: session.username,
        role: session.role,
        requester: session.requester,
        session: session.id,
    })
}

/// A session that starts `now`, and its cookie. The caller saves the same time as the user's last
/// sign-in.
pub async fn start_session(
    database: &mut SqliteConnection,
    user_id: i64,
    now: Time,
    app: &App,
) -> Result<HeaderValue, Failure> {
    let days = session_days(&mut *database, app).await?;
    let token = random::token()?;
    let token_hash = hash(&token);
    let end = now.plus_days(days).stored();
    let now = now.stored();
    sqlx::query!(
        "INSERT INTO session (token_hash, user_id, created_at, last_seen_at, expires_at)
         VALUES (?, ?, ?, ?, ?)",
        token_hash,
        user_id,
        now,
        now,
        end
    )
    .execute(database)
    .await?;
    cookie(&token, days, app.settings.cookie_secure)
}

/// End the session of the request's cookie, if it has one. Returns the header that deletes the
/// cookie.
pub async fn end_session(headers: &HeaderMap, app: &App) -> Result<HeaderValue, Failure> {
    if let Some(token) = session_cookie(headers) {
        let token_hash = hash(&token);
        sqlx::query!("DELETE FROM session WHERE token_hash = ?", token_hash)
            .execute(app.database.connections())
            .await?;
    }
    let now = app.now().in_a_cookie();
    set_cookie(&format!(
        "{SESSION_COOKIE}=\"\"; expires={now}; HttpOnly; Max-Age=0{}",
        attributes(app.settings.cookie_secure)
    ))
}

/// How many days a sign-in lasts: the number saved in the app, or else the setting.
async fn session_days(database: impl SqliteExecutor<'_>, app: &App) -> Result<i64, Failure> {
    let set = app.settings.session_days.to_string();
    let days = saved::text(database, "session_days", Some(&set)).await?;
    match days.as_deref() {
        None => Ok(DEFAULT_DAYS),
        Some(days) => whole_number(days)
            .ok_or_else(|| Failure::broken("the saved session_days", "not a whole number")),
    }
}

/// The session's token. If the cookie was sent more than once, the last one counts.
fn session_cookie(headers: &HeaderMap) -> Option<String> {
    let cookies: Vec<String> = headers.get_all(COOKIE).iter().map(latin1).collect();
    let last = cookies
        .iter()
        .flat_map(|header| header.split(';'))
        .filter_map(|cookie| cookie.split_once('='))
        .filter(|(name, _)| name.trim() == SESSION_COOKIE)
        .map(|(_, value)| without_quotes(value.trim()).to_owned())
        .next_back()?;
    (!last.is_empty()).then_some(last)
}

fn without_quotes(value: &str) -> &str {
    value
        .strip_prefix('"')
        .and_then(|value| value.strip_suffix('"'))
        .unwrap_or(value)
}

/// The `Set-Cookie` header that keeps the cookie for as long as the session.
fn cookie(token: &str, days: i64, secure: bool) -> Result<HeaderValue, Failure> {
    let seconds = days * 24 * 3600;
    set_cookie(&format!(
        "{SESSION_COOKIE}={token}; HttpOnly; Max-Age={seconds}{}",
        attributes(secure)
    ))
}

fn attributes(secure: bool) -> &'static str {
    if secure {
        "; Path=/; SameSite=strict; Secure"
    } else {
        "; Path=/; SameSite=strict"
    }
}

fn set_cookie(cookie: &str) -> Result<HeaderValue, Failure> {
    HeaderValue::from_str(cookie).map_err(|error| Failure::broken("the session cookie", error))
}
