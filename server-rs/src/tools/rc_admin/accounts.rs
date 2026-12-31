//! Making an account, and giving one a new password, which signs its user out everywhere. The
//! rules are those of the Users page.

use std::path::PathBuf;

use time::OffsetDateTime;

use super::password::ask;
use super::{Stop, prepare};
use crate::accounts::rules::{
    PASSWORD_RULE, TAKEN, USERNAME_RULE, is_good_password, is_good_username, stored_username,
};
use crate::accounts::users::insert;
use crate::callers::Role;
use crate::passwords::hash_password;
use crate::python::repr_text;
use crate::times::Time;

/// The new password, typed twice.
async fn new_password() -> Result<String, Stop> {
    let password = ask("Password: ").await?;
    if !is_good_password(&password) {
        return Err(PASSWORD_RULE.into());
    }
    if ask("Repeat password: ").await? != password {
        return Err("the passwords do not match".into());
    }
    Ok(password)
}

/// How the user is shown: `frank (admin)`, or `sam (viewer, requester)`.
fn shown(username: &str, role: &str, requester: bool) -> String {
    let requester = if requester { ", requester" } else { "" };
    format!("{username} ({role}{requester})")
}

fn role(name: &str) -> Role {
    match name {
        "viewer" => Role::Viewer,
        "editor" => Role::Editor,
        _ => Role::Admin,
    }
}

pub async fn create(
    username: &str,
    role_name: &str,
    requester: bool,
    database: Result<PathBuf, String>,
) -> Result<String, Stop> {
    let (database, _) = prepare(database).await?;
    let password = new_password().await?;
    let username = stored_username(username);
    if !is_good_username(&username) {
        return Err(USERNAME_RULE.into());
    }
    let known = sqlx::query_scalar!("SELECT id FROM user WHERE username = ?", username)
        .fetch_optional(database.connections())
        .await?;
    if known.is_some() {
        return Err(TAKEN.into());
    }
    let hash = hash_password(&password).await?;
    let now = Time::of(OffsetDateTime::now_utc());
    let mut transaction = database.write().await?;
    let made = insert(
        &mut transaction,
        &username,
        &hash,
        role(role_name),
        requester,
        now,
    )
    .await?;
    made.ok_or(TAKEN)?;
    transaction.commit().await?;
    database.close().await;
    Ok(format!(
        "created {}",
        shown(&username, role_name, requester)
    ))
}

pub async fn reset(username: &str, database: Result<PathBuf, String>) -> Result<String, Stop> {
    let (database, _) = prepare(database).await?;
    let username = stored_username(username);
    let user = sqlx::query!(
        r#"SELECT id, role, requester AS "requester: bool" FROM user WHERE username = ?"#,
        username
    )
    .fetch_optional(database.connections())
    .await?;
    let Some(user) = user else {
        return Err(format!("no user named {}", repr_text(&username)).into());
    };
    let password = new_password().await?;
    let hash = hash_password(&password).await?;
    let now = Time::of(OffsetDateTime::now_utc()).stored();
    let mut transaction = database.write().await?;
    sqlx::query!(
        "UPDATE user SET password_hash = ?, password_changed_at = ? WHERE id = ?",
        hash,
        now,
        user.id
    )
    .execute(&mut *transaction)
    .await?;
    sqlx::query!("DELETE FROM session WHERE user_id = ?", user.id)
        .execute(&mut *transaction)
        .await?;
    transaction.commit().await?;
    database.close().await;
    Ok(format!(
        "updated {}",
        shown(&username, &user.role, user.requester)
    ))
}
