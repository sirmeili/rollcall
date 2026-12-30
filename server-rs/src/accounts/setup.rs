//! `/api/v1/setup`: the first Admin makes their own account when the server is new (ADR-0008).
//!
//! Setup is open until there is an Admin. It takes the setup code, which each start writes to
//! the log, so only someone who can read the log can finish it. From outside the LAN it is as if
//! it didn't exist.

use std::net::IpAddr;
use std::sync::Arc;

use axum::extract::State;
use axum::http::header::SET_COOKIE;
use axum::http::{HeaderMap, Method, StatusCode};
use axum::{Extension, Json};
use serde::Serialize;
use sqlx::sqlite::SqliteExecutor;
use tokio::sync::Mutex;

use super::me::{self, Me};
use super::rules::{
    PASSWORD_RULE, TAKEN, USERNAME_RULE, is_good_password, is_good_username, stored_username,
};
use super::sign_in::{Cookie, LONGEST_PASSWORD, LONGEST_USERNAME};
use super::throttle::Throttle;
use super::users::insert;
use crate::answers::Failure;
use crate::app::App;
use crate::callers::{Role, check_write_header, start_session};
use crate::client;
use crate::clock::Clock;
use crate::database::Database;
use crate::fields::text;
use crate::forward::Peer;
use crate::hash::hash;
use crate::passwords::hash_password;
use crate::random;
use crate::seal::Key;
use crate::sent::{Anyone, Sent};
use crate::spaces::without_spaces;
use crate::time_zones::is_time_zone;

/// No I, L, O, U, 0 or 1, so the code is easy to read in a log and type.
const LETTERS: &[u8] = b"ABCDEFGHJKMNPQRSTVWXYZ23456789";
/// The wrong codes are counted under this name: there is one code, not one for each user.
const EVERYONE: &str = "setup";
const LONGEST_CODE: usize = 64;
const LONGEST_VALUE: usize = 512;

/// The names of the settings that setup asks for.
const TIME_ZONE: &str = "tz";
const TAG_KEY_CONSTANT: &str = "bambu_kdf_salt";

pub struct Setup {
    /// This start's code. None if setup was closed then.
    code: Option<String>,
    wrong_codes: Throttle,
    /// Held while setup is being finished, so only one person can finish it.
    turn: Mutex<()>,
}

impl Setup {
    /// Make a new code and write it to the log, if there is no Admin yet.
    pub async fn start(database: &Database, clock: Arc<dyn Clock>) -> Result<Self, Failure> {
        let code = if is_open(database.connections()).await? {
            let code = new_code()?;
            // The deployment guide says to look for this line.
            eprintln!(
                "First-start setup is open. Open the web app from your LAN and enter the setup \
                 code: {code}"
            );
            Some(code)
        } else {
            None
        };
        Ok(Self {
            code,
            wrong_codes: Throttle::new(clock),
            turn: Mutex::default(),
        })
    }

    fn is_code(&self, entered: &str) -> bool {
        // Comparing hashes tells someone who measures the time nothing about the code.
        let hash_of = |code: &str| hash(&code.to_uppercase().replace([' ', '-'], ""));
        let code = self.code.as_deref();
        code.is_some_and(|code| hash_of(code) == hash_of(entered))
    }
}

/// Such as `K7QM-X3RD-9PTA`.
fn new_code() -> Result<String, Failure> {
    let mut code = String::new();
    for place in 0..12 {
        if place > 0 && place % 4 == 0 {
            code.push('-');
        }
        code.push(random::letter(LETTERS)?);
    }
    Ok(code)
}

async fn is_open(database: impl SqliteExecutor<'_>) -> Result<bool, sqlx::Error> {
    sqlx::query_scalar!(
        r#"SELECT NOT EXISTS (SELECT * FROM user WHERE role = 'admin') AS "open!: bool""#
    )
    .fetch_one(database)
    .await
}

/// Which settings nothing has set yet, neither in the app nor in `.env`.
struct Needed {
    time_zone: bool,
    tag_key_constant: bool,
}

impl Needed {
    async fn read(app: &App) -> Result<Self, Failure> {
        let saved = sqlx::query_scalar!(
            "SELECT key FROM setting WHERE key IN (?, ?)",
            TIME_ZONE,
            TAG_KEY_CONSTANT
        )
        .fetch_all(app.database.connections())
        .await?;
        let is_saved = |name: &str| saved.iter().any(|saved| saved == name);
        Ok(Self {
            time_zone: app.settings.time_zone.is_none() && !is_saved(TIME_ZONE),
            tag_key_constant: !app.settings.has_tag_key_constant && !is_saved(TAG_KEY_CONSTANT),
        })
    }
}

fn lan_only(peer: IpAddr, headers: &HeaderMap, app: &App) -> Result<(), Failure> {
    if client::is_on_lan(peer, headers, &app.settings) {
        Ok(())
    } else {
        Err(Failure::Refused(StatusCode::NOT_FOUND, "Not Found"))
    }
}

/// Whether setup is open, and which settings its form asks for.
#[derive(Serialize)]
pub struct Status {
    open: bool,
    time_zone_needed: bool,
    kdf_salt_needed: bool,
}

pub async fn get_setup(
    State(app): State<App>,
    Extension(Peer(peer)): Extension<Peer>,
    headers: HeaderMap,
) -> Result<Json<Status>, Failure> {
    lan_only(peer.ip(), &headers, &app)?;
    let open = is_open(app.database.connections()).await?;
    let needed = Needed::read(&app).await?;
    Ok(Json(Status {
        open,
        time_zone_needed: open && needed.time_zone,
        kdf_salt_needed: open && needed.tag_key_constant,
    }))
}

/// Make the first Admin, save the settings, and sign the Admin in.
pub async fn finish_setup(
    State(app): State<App>,
    Extension(Peer(peer)): Extension<Peer>,
    method: Method,
    headers: HeaderMap,
    Sent { mut fields, .. }: Sent<Anyone>,
) -> Result<(StatusCode, Cookie, Json<Me>), Failure> {
    let code = fields.required("code", text(1, LONGEST_CODE));
    let username = fields.required("username", text(1, LONGEST_USERNAME));
    let password = fields.required("password", text(1, LONGEST_PASSWORD));
    let time_zone = fields.optional("time_zone", text(0, LONGEST_VALUE));
    let salt = fields.optional("kdf_salt", text(0, LONGEST_VALUE));
    let (code, username, password) = fields.finish(|| Some((code?, username?, password?)))?;
    check_write_header(&method, &headers)?;
    lan_only(peer.ip(), &headers, &app)?;

    let setup = &app.setup;
    let _turn = setup.turn.lock().await;
    let closed = || {
        let why = "setup is closed: an admin exists";
        Failure::Refused(StatusCode::CONFLICT, why)
    };
    if !is_open(app.database.connections()).await? {
        return Err(closed());
    }
    let address = client::address(peer.ip(), &headers, &app.settings);
    if setup.wrong_codes.is_blocked(EVERYONE, address) {
        let why = "too many wrong setup codes; try again later";
        return Err(Failure::Refused(StatusCode::TOO_MANY_REQUESTS, why));
    }
    if !setup.is_code(&code) {
        setup.wrong_codes.failed(EVERYONE, address);
        eprintln!("first-start setup: a wrong setup code was entered");
        let why = "the setup code is wrong";
        return Err(Failure::Refused(StatusCode::FORBIDDEN, why));
    }

    let needed = Needed::read(&app).await?;
    let new = NewAdmin::check(
        &username,
        password,
        time_zone.filter(|_| needed.time_zone),
        salt.filter(|_| needed.tag_key_constant),
    )?;
    let hash = hash_password(&new.password).await?;
    let sealed = match &new.tag_key_constant {
        Some(salt) => Some(Key::of(&app.settings)?.seal(TAG_KEY_CONSTANT, salt)?),
        None => None,
    };

    let mut database = app.database.write().await?;
    // `rc-admin` may have made an Admin meanwhile.
    if !is_open(&mut *database).await? {
        return Err(closed());
    }
    let now = app.now();
    let id = insert(&mut database, &new.username, &hash, Role::Admin, false, now)
        .await?
        .ok_or_else(|| Failure::InForm(vec![("username", TAKEN)]))?;
    let settings = [
        (TIME_ZONE, new.time_zone, false),
        (TAG_KEY_CONSTANT, sealed, true),
    ];
    let stored_now = now.stored();
    for (name, value, is_secret) in settings {
        let Some(value) = value else { continue };
        sqlx::query!(
            "INSERT INTO setting (key, value, secret, updated_at, updated_by)
             VALUES (?, ?, ?, ?, ?)",
            name,
            value,
            is_secret,
            stored_now,
            id
        )
        .execute(&mut *database)
        .await?;
    }
    sqlx::query!(
        "UPDATE user SET last_login_at = ? WHERE id = ?",
        stored_now,
        id
    )
    .execute(&mut *database)
    .await?;
    let cookie = start_session(&mut database, id, now, &app).await?;
    let me = me::read(&mut database, id, &app).await?;
    database.commit().await?;
    Ok((StatusCode::CREATED, [(SET_COOKIE, cookie)], Json(me)))
}

struct NewAdmin {
    username: String,
    password: String,
    time_zone: Option<String>,
    tag_key_constant: Option<String>,
}

impl NewAdmin {
    /// Check everything, so the form can show each mistake beside its field.
    fn check(
        username: &str,
        password: String,
        time_zone: Option<String>,
        tag_key_constant: Option<String>,
    ) -> Result<Self, Failure> {
        let given = |value: Option<String>| {
            let value = without_spaces(&value?).to_owned();
            (!value.is_empty()).then_some(value)
        };
        let new = Self {
            username: stored_username(username),
            password,
            time_zone: given(time_zone),
            tag_key_constant: given(tag_key_constant).map(|hex| hex.to_uppercase()),
        };
        let mut problems = Vec::new();
        if !is_good_username(&new.username) {
            problems.push(("username", USERNAME_RULE));
        }
        if !is_good_password(&new.password) {
            problems.push(("password", PASSWORD_RULE));
        }
        if new
            .time_zone
            .as_deref()
            .is_some_and(|name| !is_time_zone(name))
        {
            let rule = "use a time zone name such as America/New_York or UTC";
            problems.push(("time_zone", rule));
        }
        if new
            .tag_key_constant
            .as_deref()
            .is_some_and(|hex| !is_salt(hex))
        {
            let rule = "use hex: an even number of digits, at most 128";
            problems.push(("kdf_salt", rule));
        }
        if problems.is_empty() {
            Ok(new)
        } else {
            Err(Failure::InForm(problems))
        }
    }
}

fn is_salt(hex: &str) -> bool {
    hex.len() <= 128 && hex.len().is_multiple_of(2) && hex.bytes().all(|c| c.is_ascii_hexdigit())
}
