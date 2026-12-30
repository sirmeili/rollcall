//! The web app's sessions: one for each browser a user signed in with.

use std::sync::{Arc, OnceLock};

use axum::http::header::COOKIE;
use axum::http::{Extensions, HeaderMap, HeaderValue};

use time::Duration;

use crate::answers::Failure;
use crate::app::App;
use crate::callers::Role;
use crate::hash::hash;
use crate::headers::latin1;
use crate::numbers::whole_number;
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

/// Check that the request has the cookie of a session that hasn't ended, and keep it going. The
/// role is its user's.
pub async fn check(
    headers: &HeaderMap,
    extensions: &Extensions,
    app: &App,
) -> Result<Role, Failure> {
    let token = session_cookie(headers).ok_or(Failure::NotSignedIn)?;
    let token_hash = hash(&token);
    let connections = app.database.connections();
    let session = sqlx::query!(
        r#"SELECT session.id AS "id!", expires_at AS "expires_at: Time",
                  last_seen_at AS "last_seen_at: Time", user.role AS "role: Role",
                  disabled_at IS NOT NULL AS "disabled: bool"
           FROM session JOIN user ON user.id = session.user_id WHERE token_hash = ?"#,
        token_hash
    )
    .fetch_optional(connections)
    .await?
    .ok_or(Failure::NotSignedIn)?;

    let now = Time::now();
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

    // A session in use is renewed once less than half its time is left, so only one that isn't
    // used ends by itself.
    let days = session_days(app).await?;
    if session.expires_at.since(now) < Duration::days(days) / 2 {
        let end = now.plus_days(days).stored();
        sqlx::query!(
            "UPDATE session SET expires_at = ? WHERE id = ?",
            end,
            session.id
        )
        .execute(connections)
        .await?;
        if let Some(RenewedCookie(waiting)) = extensions.get() {
            // Only this sets it, once for each request.
            let _ = waiting.set(cookie(&token, days, app.settings.cookie_secure)?);
        }
    }
    Ok(session.role)
}

/// How many days a sign-in lasts: the number saved in the app, or else the setting.
async fn session_days(app: &App) -> Result<i64, Failure> {
    let saved = sqlx::query_scalar!("SELECT value FROM setting WHERE key = 'session_days'")
        .fetch_optional(app.database.connections())
        .await?;
    match saved.as_deref() {
        None => Ok(app.settings.session_days),
        Some("") => Ok(DEFAULT_DAYS),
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
    let secure = if secure { "; Secure" } else { "" };
    let cookie = format!(
        "{SESSION_COOKIE}={token}; HttpOnly; Max-Age={seconds}; Path=/; SameSite=strict{secure}"
    );
    HeaderValue::from_str(&cookie).map_err(|error| Failure::broken("the session cookie", error))
}
