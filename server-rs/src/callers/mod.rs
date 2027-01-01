//! Who is calling, and what they may do (ADR-0006, ADR-0017, ADR-0026).
//!
//! A caller sends a bearer token, which is accepted only from the LAN, or the web app's session
//! cookie, which is accepted from anywhere. A session's request that changes something must also
//! have the `X-Requested-With` header, which a page on another site can't send.
//!
//! A handler says who may call it by taking one of `Viewer`, `Editor`, `Admin`, `SignedIn`,
//! `Scanner`, `EditorOrScanner` or `MachineToken`. It is run only for such a caller; anyone else is
//! refused before it starts.

mod role;
mod sessions;
mod tokens;

use axum::extract::FromRequestParts;
use axum::http::header::AUTHORIZATION;
use axum::http::request::Parts;
use axum::http::{HeaderMap, HeaderName, Method};

use crate::answers::Failure;
use crate::app::App;
use crate::client::is_on_lan;
use crate::connections::Peer;
use crate::headers::latin1;

pub use role::Role;
pub use sessions::{RenewedCookie, User, end_session, start_session};
pub use tokens::{Device, new_device_token, new_machine_token};

/// Every kind of caller.
pub enum Caller {
    /// Someone who signed in.
    User(User),
    /// Home Assistant or a script.
    Machine { id: i64, role: Role },
    /// ADMIN_TOKEN, which acts as an Admin.
    AdminToken,
    /// A phone, or a handheld scanner.
    Scanner(Device),
}

impl Caller {
    /// The signed-in user. A token acts for no user.
    pub fn user_id(&self) -> Option<i64> {
        match self {
            Self::User(user) => Some(user.id),
            _ => None,
        }
    }

    /// The machine token. ADMIN_TOKEN isn't one.
    pub fn token_id(&self) -> Option<i64> {
        match self {
            Self::Machine { id, .. } => Some(*id),
            _ => None,
        }
    }

    /// Being a Requester isn't looked at here: it is no role (ADR-0017).
    fn role(&self) -> Result<Role, Failure> {
        match self {
            Self::User(user) => Ok(user.role),
            Self::Machine { role, .. } => Ok(*role),
            Self::AdminToken => Ok(Role::Admin),
            Self::Scanner(_) => Err(Failure::ScannerMayNot),
        }
    }

    /// Whether they may do what this role may.
    pub fn may(&self, needed: Role) -> bool {
        self.role().is_ok_and(|role| role >= needed)
    }

    pub fn is_editor(&self) -> bool {
        self.may(Role::Editor)
    }

    pub fn is_admin(&self) -> bool {
        self.may(Role::Admin)
    }

    fn must_be(self, needed: Role) -> Result<Self, Failure> {
        if self.role()? >= needed {
            Ok(self)
        } else {
            Err(Failure::RoleNeeded(needed))
        }
    }
}

impl FromRequestParts<App> for Caller {
    type Rejection = Failure;

    async fn from_request_parts(request: &mut Parts, app: &App) -> Result<Self, Failure> {
        let Some(token) = bearer_token(&request.headers) else {
            return Ok(Self::User(sessions::check(request, app).await?));
        };
        // Without the client's address, the caller isn't on the LAN.
        let peer = request.extensions.get::<Peer>();
        if !peer.is_some_and(|Peer(peer)| is_on_lan(peer.ip(), &request.headers, &app.settings)) {
            return Err(Failure::TokenFromOutside);
        }
        tokens::find(&token, app).await
    }
}

/// A caller who may read what a Viewer may, which is every role.
pub struct Viewer {
    pub caller: Caller,
    /// For a route that shows some roles more than others.
    pub role: Role,
}

impl FromRequestParts<App> for Viewer {
    type Rejection = Failure;

    async fn from_request_parts(request: &mut Parts, app: &App) -> Result<Self, Failure> {
        let caller = Caller::from_request_parts(request, app).await?;
        let role = caller.role()?;
        Ok(Self { caller, role })
    }
}

/// A caller who may do what an Editor may.
pub struct Editor(pub Caller);

impl FromRequestParts<App> for Editor {
    type Rejection = Failure;

    async fn from_request_parts(request: &mut Parts, app: &App) -> Result<Self, Failure> {
        let caller = Caller::from_request_parts(request, app).await?;
        Ok(Self(caller.must_be(Role::Editor)?))
    }
}

/// A caller who may do what an Admin may.
pub struct Admin(pub Caller);

impl FromRequestParts<App> for Admin {
    type Rejection = Failure;

    async fn from_request_parts(request: &mut Parts, app: &App) -> Result<Self, Failure> {
        let caller = Caller::from_request_parts(request, app).await?;
        Ok(Self(caller.must_be(Role::Admin)?))
    }
}

/// A user of any role, and not a token.
pub struct SignedIn(pub User);

impl FromRequestParts<App> for SignedIn {
    type Rejection = Failure;

    async fn from_request_parts(request: &mut Parts, app: &App) -> Result<Self, Failure> {
        match Caller::from_request_parts(request, app).await? {
            Caller::User(user) => Ok(Self(user)),
            _ => Err(Failure::OnlySignedIn),
        }
    }
}

/// A scanner. A session isn't looked at: to this route, a caller without a token is nobody.
pub struct Scanner(pub Device);

impl FromRequestParts<App> for Scanner {
    type Rejection = Failure;

    async fn from_request_parts(request: &mut Parts, app: &App) -> Result<Self, Failure> {
        match with_token(request, app).await? {
            Caller::Scanner(device) => Ok(Self(device)),
            _ => Err(Failure::OnlyScanners),
        }
    }
}

/// A machine token: an agent that uses the MCP tools. A session isn't looked at, as for a scanner.
pub struct MachineToken(pub Caller);

impl FromRequestParts<App> for MachineToken {
    type Rejection = Failure;

    async fn from_request_parts(request: &mut Parts, app: &App) -> Result<Self, Failure> {
        match with_token(request, app).await? {
            machine @ Caller::Machine { .. } => Ok(Self(machine)),
            _ => Err(Failure::OnlyMachineTokens),
        }
    }
}

/// The caller, who must have sent a token.
async fn with_token(request: &mut Parts, app: &App) -> Result<Caller, Failure> {
    if bearer_token(&request.headers).is_none() {
        return Err(Failure::NotSignedIn);
    }
    Caller::from_request_parts(request, app).await
}

/// A scanner, or a caller who may do what an Editor may.
pub struct EditorOrScanner(pub Caller);

impl FromRequestParts<App> for EditorOrScanner {
    type Rejection = Failure;

    async fn from_request_parts(request: &mut Parts, app: &App) -> Result<Self, Failure> {
        match Caller::from_request_parts(request, app).await? {
            scanner @ Caller::Scanner(_) => Ok(Self(scanner)),
            caller => Ok(Self(caller.must_be(Role::Editor)?)),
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

/// Refuse a request to change something that doesn't say it comes from the web app. Every
/// session is checked; a handler that takes no session, such as signing in, calls this itself.
pub fn check_write_header(method: &Method, headers: &HeaderMap) -> Result<(), Failure> {
    const HEADER: HeaderName = HeaderName::from_static("x-requested-with");
    // The second is what the web app sent before the rename to RollCall (ADR-0026).
    const VALUES: [&str; 2] = ["rollcall", "filament-tracker"];
    let sent = headers.get(HEADER);
    if method.is_safe() || sent.is_some_and(|sent| VALUES.iter().any(|value| sent == value)) {
        Ok(())
    } else {
        Err(Failure::NoWriteHeader)
    }
}
