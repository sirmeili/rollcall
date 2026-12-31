//! Bearer tokens: the admin token in the settings, and those of machines and scanners in the
//! database.

use time::Duration;

use crate::answers::Failure;
use crate::app::App;
use crate::callers::Role;
use crate::hash::{Hash, hash};
use crate::times::Time;

/// The second of each pair is on tokens made before the rename to RollCall (ADR-0026).
const MACHINE_PREFIXES: [&str; 2] = ["rcm_", "ftm_"];
const SCANNER_PREFIXES: [&str; 2] = ["rcd_", "ftd_"];

/// A token's last use is saved at most this often, not on every request.
const LAST_USED_STEP: Duration = Duration::minutes(1);

pub enum Kind {
    Admin,
    /// Home Assistant or a script, with its role.
    Machine(Role),
    /// A phone.
    Scanner,
}

/// What a token is for. One that is unknown or revoked is refused like no token at all.
pub async fn find(token: &str, app: &App) -> Result<Kind, Failure> {
    let hash = hash(token);
    // Comparing hashes tells an attacker who measures the time nothing about the token.
    if app.settings.admin_token.as_ref() == Some(&hash) {
        return Ok(Kind::Admin);
    }
    let has = |prefixes: [&str; 2]| prefixes.iter().any(|prefix| token.starts_with(prefix));
    if has(MACHINE_PREFIXES)
        && let Some(role) = use_machine_token(&hash, app).await?
    {
        return Ok(Kind::Machine(role));
    }
    if has(SCANNER_PREFIXES) && is_scanner(&hash, app).await? {
        return Ok(Kind::Scanner);
    }
    Err(Failure::NotSignedIn)
}

/// The role of the machine token with this hash, if it still counts. Saves that it was used now.
async fn use_machine_token(hash: &Hash, app: &App) -> Result<Option<Role>, Failure> {
    let connections = app.database.connections();
    let found = sqlx::query!(
        r#"SELECT id, role AS "role: Role", last_used_at AS "last_used_at: Time"
           FROM machine_token WHERE token_hash = ? AND revoked_at IS NULL"#,
        hash
    )
    .fetch_optional(connections)
    .await?;
    let Some(token) = found else {
        return Ok(None);
    };
    let now = Time::now();
    let saved_lately = token
        .last_used_at
        .is_some_and(|last| now.since(last) < LAST_USED_STEP);
    if !saved_lately {
        let now = now.stored();
        sqlx::query!(
            "UPDATE machine_token SET last_used_at = ? WHERE id = ?",
            now,
            token.id
        )
        .execute(connections)
        .await?;
    }
    Ok(Some(token.role))
}

/// Whether this is a scanner's token that still counts. A disabled user's scanners don't.
async fn is_scanner(hash: &Hash, app: &App) -> Result<bool, Failure> {
    let found = sqlx::query_scalar!(
        "SELECT device.id FROM device LEFT JOIN user ON user.id = device.user_id
         WHERE device.token_hash = ? AND device.revoked_at IS NULL AND user.disabled_at IS NULL",
        hash
    )
    .fetch_optional(app.database.connections())
    .await?;
    Ok(found.is_some())
}
