//! `/api/v1/tokens`: an Admin makes tokens for Home Assistant and scripts. Each is shown once,
//! and only its hash is stored. A revoked one is refused at once, and stays listed.

use axum::Json;
use axum::extract::State;
use axum::http::{StatusCode, Uri};
use serde::Serialize;
use sqlx::SqliteConnection;

use crate::answers::Failure;
use crate::app::App;
use crate::callers::{Admin, Role, new_machine_token};
use crate::fields::{choice, number_in_path, trimmed_text};
use crate::hash::hash;
use crate::sent::Sent;
use crate::times::Time;

const LONGEST_NAME: usize = 100;

#[derive(Serialize)]
pub struct Token {
    id: i64,
    name: String,
    role: Role,
    created_at: Time,
    /// The Admin's username, or the name of the token that made it. "a token" for ADMIN_TOKEN,
    /// or for a token of before the makers were recorded.
    created_by: String,
    last_used_at: Option<Time>,
    revoked: bool,
}

/// A token with the text that is shown once.
#[derive(Serialize)]
pub struct NewToken {
    #[serde(flatten)]
    about: Token,
    token: String,
}

/// One token, or all of them: first those in use, and the newest first.
async fn read(
    database: &mut SqliteConnection,
    only: Option<i64>,
) -> Result<Vec<Token>, sqlx::Error> {
    sqlx::query_as!(
        Token,
        r#"SELECT token.id, token.name, token.role AS "role: Role",
                  token.created_at AS "created_at: Time",
                  coalesce(user.username, maker.name, 'a token') AS "created_by!: String",
                  token.last_used_at AS "last_used_at: Time",
                  token.revoked_at IS NOT NULL AS "revoked!: bool"
           FROM machine_token AS token
           LEFT JOIN user ON user.id = token.created_by
           LEFT JOIN machine_token AS maker ON maker.id = token.created_by_token_id
           WHERE ?1 IS NULL OR token.id = ?1
           ORDER BY token.revoked_at IS NOT NULL, token.id DESC"#,
        only
    )
    .fetch_all(database)
    .await
}

fn no_such_token() -> Failure {
    Failure::Refused(StatusCode::NOT_FOUND, "no such token")
}

pub async fn list_tokens(_: Admin, State(app): State<App>) -> Result<Json<Vec<Token>>, Failure> {
    let mut database = app.database.connections().acquire().await?;
    Ok(Json(read(&mut database, None).await?))
}

pub async fn add_token(
    State(app): State<App>,
    Sent {
        caller: Admin(caller),
        mut fields,
    }: Sent<Admin>,
) -> Result<(StatusCode, Json<NewToken>), Failure> {
    let name = fields.required("name", trimmed_text(1, LONGEST_NAME));
    let role = fields.required("role", choice::<Role>);
    let (name, role) = fields.finish(|| Some((name?, role?)))?;

    let token = new_machine_token()?;
    let token_hash = hash(&token);
    let (user, machine) = (caller.user_id(), caller.token_id());
    let now = app.now().stored();
    let mut database = app.database.write().await?;
    let id = sqlx::query!(
        "INSERT INTO machine_token
             (name, role, token_hash, created_by, created_by_token_id, created_at)
         VALUES (?, ?, ?, ?, ?, ?)",
        name,
        role,
        token_hash,
        user,
        machine,
        now
    )
    .execute(&mut *database)
    .await?
    .last_insert_rowid();
    let about = read(&mut database, Some(id)).await?.pop();
    let about = about.ok_or_else(no_such_token)?;
    database.commit().await?;
    Ok((StatusCode::CREATED, Json(NewToken { about, token })))
}

/// Revoke a token. Doing it again changes nothing.
pub async fn revoke_token(
    _: Admin,
    State(app): State<App>,
    uri: Uri,
) -> Result<StatusCode, Failure> {
    let id = number_in_path("token_id", &uri).map_err(|problem| Failure::Invalid(vec![problem]))?;
    let now = app.now().stored();
    let revoked = sqlx::query!(
        "UPDATE machine_token SET revoked_at = coalesce(revoked_at, ?) WHERE id = ?",
        now,
        id
    )
    .execute(app.database.connections())
    .await?;
    if revoked.rows_affected() == 0 {
        return Err(no_such_token());
    }
    Ok(StatusCode::NO_CONTENT)
}
