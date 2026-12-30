//! `/api/v1/auth/login` and `/logout`.

use axum::extract::State;
use axum::http::header::SET_COOKIE;
use axum::http::{HeaderMap, HeaderName, HeaderValue, Method, StatusCode};
use axum::{Extension, Json};

use super::me::{self, Me};
use super::rules::stored_username;
use crate::answers::Failure;
use crate::app::App;
use crate::callers::{check_write_header, end_session, start_session};
use crate::client;
use crate::fields::text;
use crate::forward::Peer;
use crate::passwords::{hash_password, is_outdated, is_password};
use crate::sent::{Anyone, Sent};

/// These only keep out what is no username or password at all. The rules are in rules.rs.
pub const LONGEST_USERNAME: usize = 64;
pub const LONGEST_PASSWORD: usize = 256;

/// The header with the session's cookie.
pub type Cookie = [(HeaderName, HeaderValue); 1];

pub async fn login(
    State(app): State<App>,
    Extension(Peer(peer)): Extension<Peer>,
    method: Method,
    headers: HeaderMap,
    Sent { mut fields, .. }: Sent<Anyone>,
) -> Result<(Cookie, Json<Me>), Failure> {
    let username = fields.required("username", text(1, LONGEST_USERNAME));
    let password = fields.required("password", text(1, LONGEST_PASSWORD));
    let (username, password) = fields.finish(|| Some((username?, password?)))?;
    check_write_header(&method, &headers)?;
    let settings = &app.settings;
    if settings.cookie_secure && !client::keeps_secure_cookies(peer.ip(), &headers, settings) {
        // The browser would drop the cookie, and seem signed out again at once. The sign-in form
        // looks for this text, and says to use the HTTPS address.
        let why = "sign-in needs https";
        return Err(Failure::Refused(StatusCode::FORBIDDEN, why));
    }

    let username = stored_username(&username);
    let address = client::address(peer.ip(), &headers, settings);
    if app.sign_ins.is_blocked(&username, address) {
        return Err(too_many());
    }
    let user = sqlx::query!(
        r#"SELECT id, password_hash, disabled_at IS NOT NULL AS "disabled: bool"
           FROM user WHERE username = ?"#,
        username
    )
    .fetch_optional(app.database.connections())
    .await?;
    let stored = user.as_ref().map(|user| user.password_hash.as_str());
    let is_right = is_password(&password, stored).await?;
    let Some(user) = user.filter(|user| is_right && !user.disabled) else {
        app.sign_ins.failed(&username, address);
        return Err(Failure::WrongPassword);
    };
    app.sign_ins.succeeded(&username);
    let hash = if is_outdated(&user.password_hash) {
        hash_password(&password).await?
    } else {
        user.password_hash.clone()
    };

    let now = app.now();
    let last_login = now.stored();
    let mut database = app.database.write().await?;
    // Unless the password was changed, or the user disabled, since it was checked.
    let signed_in = sqlx::query!(
        "UPDATE user SET last_login_at = ?, password_hash = ?
         WHERE id = ? AND password_hash = ? AND disabled_at IS NULL",
        last_login,
        hash,
        user.id,
        user.password_hash
    )
    .execute(&mut *database)
    .await?;
    if signed_in.rows_affected() == 0 {
        return Err(Failure::WrongPassword);
    }
    let cookie = start_session(&mut database, user.id, now, &app).await?;
    let me = me::read(&mut database, user.id, &app).await?;
    database.commit().await?;
    Ok(([(SET_COOKIE, cookie)], Json(me)))
}

pub fn too_many() -> Failure {
    let why = "too many failed attempts; try again later";
    Failure::Refused(StatusCode::TOO_MANY_REQUESTS, why)
}

/// End this browser's session. It succeeds also if the session had already ended.
pub async fn logout(
    State(app): State<App>,
    method: Method,
    headers: HeaderMap,
) -> Result<(StatusCode, Cookie), Failure> {
    check_write_header(&method, &headers)?;
    let cookie = end_session(&headers, &app).await?;
    Ok((StatusCode::NO_CONTENT, [(SET_COOKIE, cookie)]))
}
