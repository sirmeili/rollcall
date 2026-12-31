//! Who is calling, and whether they may read (ADR-0006, ADR-0026).
//!
//! A caller sends a bearer token, which is accepted only from the LAN, or the web app's session
//! cookie, which is accepted from anywhere.
//!
//! A route that changes something needs more than this: a role that may, and for a session the
//! `X-Requested-With` header, which a page on another site can't send. Add both here with the
//! first such route.

mod sessions;
mod tokens;

use axum::extract::FromRequestParts;
use axum::http::HeaderMap;
use axum::http::header::AUTHORIZATION;
use axum::http::request::Parts;

use crate::answers::Failure;
use crate::app::App;
use crate::client::is_on_lan;
use crate::forward::Peer;
use crate::headers::latin1;

pub use sessions::RenewedCookie;

/// Proof that the caller may read what a Viewer may, which is every role. A handler that takes
/// one is run only for such a caller; anyone else is refused before it starts.
pub struct Viewer {
    /// For a route that shows some roles more than others.
    pub role: Role,
}

/// What a user or a machine token may do. Each role may also do what those before it may.
#[derive(Clone, Copy, Debug, PartialEq, PartialOrd, sqlx::Type)]
#[sqlx(rename_all = "lowercase")]
pub enum Role {
    Viewer,
    Editor,
    Admin,
}

impl FromRequestParts<App> for Viewer {
    type Rejection = Failure;

    async fn from_request_parts(request: &mut Parts, app: &App) -> Result<Self, Failure> {
        let Some(token) = bearer_token(&request.headers) else {
            let role = sessions::check(&request.headers, &request.extensions, app).await?;
            return Ok(Self { role });
        };
        // Without the client's address, the caller isn't on the LAN.
        let peer = request.extensions.get::<Peer>();
        if !peer.is_some_and(|Peer(peer)| is_on_lan(peer.ip(), &request.headers, &app.settings)) {
            return Err(Failure::TokenFromOutside);
        }
        match tokens::find(&token, app).await? {
            tokens::Kind::Admin => Ok(Self { role: Role::Admin }),
            tokens::Kind::Machine(role) => Ok(Self { role }),
            tokens::Kind::Scanner => Err(Failure::ScannerMayNot),
        }
    }
}

/// The token in an `Authorization: Bearer <token>` header. None if there is no such header, or
/// it holds something else, so that the session cookie counts.
fn bearer_token(headers: &HeaderMap) -> Option<String> {
    let value = latin1(headers.get(AUTHORIZATION)?);
    let (scheme, token) = value.split_once(' ')?;
    let token = token.trim();
    (scheme.eq_ignore_ascii_case("bearer") && !token.is_empty()).then(|| token.to_owned())
}
