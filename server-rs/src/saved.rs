//! Settings saved in the app (ADR-0007).
//!
//! One that is saved wins over the environment and `.env`. Saved without a value, it is turned
//! off, also if they set it.

use sqlx::sqlite::SqliteExecutor;

use crate::settings::Settings;

/// The value that counts, if there is one. `set` is what the environment or `.env` gives. Not
/// for secrets, which are saved sealed (sealed.rs).
pub async fn text(
    database: impl SqliteExecutor<'_>,
    name: &str,
    set: Option<&str>,
) -> Result<Option<String>, sqlx::Error> {
    let saved = sqlx::query_scalar!("SELECT value FROM setting WHERE key = ?", name)
        .fetch_optional(database)
        .await?;
    let value = saved.or_else(|| set.map(str::to_owned));
    Ok(value.filter(|value| !value.is_empty()))
}

/// The name of the time zone whose days count.
pub async fn time_zone(
    database: impl SqliteExecutor<'_>,
    settings: &Settings,
) -> Result<String, sqlx::Error> {
    let name = text(database, "tz", settings.time_zone.as_deref()).await?;
    Ok(name.unwrap_or("UTC".to_owned()))
}
