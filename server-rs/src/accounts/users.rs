//! `/api/v1/users`: an Admin manages the accounts. There is always an active Admin: the last one
//! can't be disabled or given another role.

use axum::Json;
use axum::extract::State;
use axum::http::{StatusCode, Uri};
use serde::Serialize;
use sqlx::SqliteConnection;

use super::email::stored_address;
use super::me::LONGEST_EMAIL;
use super::rules::{
    TAKEN, USERNAME_RULE, check_password, invalid, is_good_password, is_good_username,
    stored_username,
};
use super::sign_in::{LONGEST_PASSWORD, LONGEST_USERNAME};
use crate::answers::Failure;
use crate::app::App;
use crate::callers::{Admin, Role};
use crate::fields::{choice, flag, text};
use crate::passwords::hash_password;
use crate::sent::Sent;
use crate::times::Time;

#[derive(Serialize)]
pub struct User {
    id: i64,
    username: String,
    role: Role,
    requester: bool,
    email: Option<String>,
    disabled: bool,
    created_at: Time,
    last_login_at: Option<Time>,
}

/// One user, or all of them by name.
async fn read(
    database: &mut SqliteConnection,
    only: Option<i64>,
) -> Result<Vec<User>, sqlx::Error> {
    sqlx::query_as!(
        User,
        r#"SELECT id, username, role AS "role: Role", requester AS "requester: bool", email,
                  disabled_at IS NOT NULL AS "disabled!: bool", created_at AS "created_at: Time",
                  last_login_at AS "last_login_at: Time"
           FROM user WHERE ?1 IS NULL OR id = ?1 ORDER BY username"#,
        only
    )
    .fetch_all(database)
    .await
}

async fn read_one(database: &mut SqliteConnection, id: i64) -> Result<Json<User>, Failure> {
    let user = read(database, Some(id)).await?.pop();
    user.map(Json).ok_or(no_such_user())
}

fn no_such_user() -> Failure {
    Failure::Refused(StatusCode::NOT_FOUND, "no such user")
}

pub async fn list_users(_: Admin, State(app): State<App>) -> Result<Json<Vec<User>>, Failure> {
    let mut database = app.database.connections().acquire().await?;
    Ok(Json(read(&mut database, None).await?))
}

pub async fn add_user(
    State(app): State<App>,
    Sent { mut fields, .. }: Sent<Admin>,
) -> Result<(StatusCode, Json<User>), Failure> {
    let username = fields.required("username", text(1, LONGEST_USERNAME));
    let password = fields.required("password", text(1, LONGEST_PASSWORD));
    let role = fields.required("role", choice);
    let requester = fields.or_default("requester", false, flag);
    let (username, password, role, requester) =
        fields.finish(|| Some((username?, password?, role?, requester?)))?;

    let username = stored_username(&username);
    if !is_good_username(&username) {
        return Err(invalid(USERNAME_RULE));
    }
    let taken = || Failure::Refused(StatusCode::CONFLICT, TAKEN);
    let known = sqlx::query_scalar!("SELECT id FROM user WHERE username = ?", username)
        .fetch_optional(app.database.connections())
        .await?;
    if known.is_some() {
        return Err(taken());
    }
    check_password(&password)?;
    let hash = hash_password(&password).await?;

    let mut database = app.database.write().await?;
    let id = insert(&mut database, &username, &hash, role, requester, app.now())
        .await?
        // Another request took it while the password was hashed.
        .ok_or_else(taken)?;
    let user = read_one(&mut database, id).await?;
    database.commit().await?;
    Ok((StatusCode::CREATED, user))
}

/// Store a new user, and return their ID. None: the username is taken.
pub async fn insert(
    database: &mut SqliteConnection,
    username: &str,
    password_hash: &str,
    role: Role,
    requester: bool,
    now: Time,
) -> Result<Option<i64>, sqlx::Error> {
    let now = now.stored();
    sqlx::query_scalar!(
        r#"INSERT INTO user
               (username, password_hash, role, requester, password_changed_at, created_at)
           VALUES (?1, ?2, ?3, ?4, ?5, ?5)
           ON CONFLICT DO NOTHING RETURNING id AS "id!""#,
        username,
        password_hash,
        role,
        requester,
        now
    )
    .fetch_optional(database)
    .await
}

/// Change what is sent, and leave the rest as it is. Disabling a user or giving them another
/// password ends all their sessions.
pub async fn update_user(
    State(app): State<App>,
    uri: Uri,
    Sent { mut fields, .. }: Sent<Admin>,
) -> Result<Json<User>, Failure> {
    let id = fields.number_in_path("user_id", &uri);
    let role: Option<Role> = fields.optional("role", choice);
    let requester = fields.optional("requester", flag);
    let disabled = fields.optional("disabled", flag);
    let password = fields.optional("password", text(1, LONGEST_PASSWORD));
    let has_email = fields.has("email");
    let email = fields.optional("email", text(0, LONGEST_EMAIL));
    let id = fields.finish(|| id)?;
    // Before the transaction, which must be short. The rule is checked in its turn below.
    let hash = match &password {
        Some(password) if is_good_password(password) => Some(hash_password(password).await?),
        _ => None,
    };

    let mut database = app.database.write().await?;
    let user = sqlx::query!(
        r#"SELECT role AS "role: Role", disabled_at IS NOT NULL AS "disabled: bool"
           FROM user WHERE id = ?"#,
        id
    )
    .fetch_optional(&mut *database)
    .await?
    .ok_or_else(no_such_user)?;
    let is_admin = user.role == Role::Admin && !user.disabled;
    let stays_admin = role.is_none_or(|role| role == Role::Admin) && disabled != Some(true);
    if is_admin && !stays_admin && active_admins(&mut database).await? <= 1 {
        let why = "cannot remove the last active admin";
        return Err(Failure::Refused(StatusCode::CONFLICT, why));
    }
    let email = stored_address(email.as_deref())?;
    if let Some(password) = &password {
        check_password(password)?;
    }

    let now = app.now().stored();
    sqlx::query!(
        "UPDATE user SET role = coalesce(?1, role), requester = coalesce(?2, requester),
             email = iif(?3, ?4, email), password_hash = coalesce(?5, password_hash),
             password_changed_at = iif(?5 IS NULL, password_changed_at, ?6),
             disabled_at = CASE ?7 WHEN TRUE THEN coalesce(disabled_at, ?6)
                                   WHEN FALSE THEN NULL ELSE disabled_at END
         WHERE id = ?8",
        role,
        requester,
        has_email,
        email,
        hash,
        now,
        disabled,
        id
    )
    .execute(&mut *database)
    .await?;
    if hash.is_some() || disabled == Some(true) {
        sqlx::query!("DELETE FROM session WHERE user_id = ?", id)
            .execute(&mut *database)
            .await?;
    }
    let user = read_one(&mut database, id).await?;
    database.commit().await?;
    Ok(user)
}

async fn active_admins(database: &mut SqliteConnection) -> Result<i64, sqlx::Error> {
    sqlx::query_scalar!("SELECT count(*) FROM user WHERE role = 'admin' AND disabled_at IS NULL")
        .fetch_one(database)
        .await
}
