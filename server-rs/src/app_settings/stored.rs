//! What is saved in the app, and which value counts.

use std::collections::HashMap;

use serde::Serialize;

use super::{Definition, group};
use crate::answers::Failure;
use crate::app::App;
use crate::callers::Caller;
use crate::database::Database;
use crate::sealed::SettingsKey;
use crate::settings::Settings;

#[derive(Clone, Copy, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Source {
    App,
    Env,
    Default,
}

/// A setting as it is now.
pub struct Current {
    pub definition: &'static Definition,
    /// None: it is off, or there is none. A secret is here as it is, so this has no `Debug`.
    pub value: Option<String>,
    pub source: Source,
    /// Whether the environment or `.env` sets it.
    pub has_env: bool,
    /// It is a saved secret that this server's key doesn't open, so it must be entered again.
    pub is_unreadable: bool,
}

struct Row {
    value: String,
    is_secret: bool,
}

/// Every setting of a group.
pub async fn read_group(
    name: &str,
    database: &Database,
    settings: &Settings,
) -> Result<Vec<Current>, Failure> {
    let rows = sqlx::query!(r#"SELECT key, value, secret AS "secret: bool" FROM setting"#)
        .fetch_all(database.connections())
        .await?;
    let mut saved: HashMap<String, Row> = rows
        .into_iter()
        .map(|row| {
            let (value, is_secret) = (row.value, row.secret);
            (row.key, Row { value, is_secret })
        })
        .collect();
    group(name)
        .map(|definition| current(definition, saved.remove(definition.key), settings))
        .collect()
}

fn current(
    definition: &'static Definition,
    saved: Option<Row>,
    settings: &Settings,
) -> Result<Current, Failure> {
    let starting = settings.starting.get(definition.key);
    let mut current = Current {
        definition,
        value: starting.or(definition.default).map(str::to_owned),
        source: if starting.is_some() {
            Source::Env
        } else {
            Source::Default
        },
        has_env: starting.is_some(),
        is_unreadable: false,
    };
    if let Some(row) = saved {
        current.source = Source::App;
        current.value = Some(row.value).filter(|value| !value.is_empty());
        if let (Some(sealed), true) = (&current.value, row.is_secret) {
            current.value = SettingsKey::of(settings)?.open(definition.key, sealed);
            current.is_unreadable = current.value.is_none();
        }
    }
    Ok(current)
}

/// Save new values, and turn off the settings in `clear`. An empty secret stays as it is, so
/// that the page need not know it. Nothing is saved if anything is wrong.
pub async fn save(
    name: &str,
    values: Vec<(String, String)>,
    mut clear: Vec<String>,
    caller: &Caller,
    app: &App,
) -> Result<(), Failure> {
    let known = |key: &str| {
        let found = group(name).find(|definition| definition.key == key);
        found.ok_or("not a setting here")
    };
    clear.sort();
    clear.dedup();
    let mut problems: Vec<(String, String)> = Vec::new();
    for key in &clear {
        if let Err(why) = known(key) {
            problems.push((key.clone(), why.to_owned()));
        }
    }
    if !problems.is_empty() {
        return Err(Failure::InSettings(problems));
    }
    let mut rows = Vec::new();
    for (key, value) in values {
        let clean = known(&key).map_err(str::to_owned);
        match clean.and_then(|definition| Ok((definition, definition.clean(&value)?))) {
            Ok((definition, value)) => {
                if !definition.is_secret {
                    rows.push((definition, value));
                } else if !value.is_empty() && !clear.contains(&key) {
                    let sealed = SettingsKey::of(&app.settings)?.seal(definition.key, &value)?;
                    rows.push((definition, sealed));
                }
            }
            Err(why) => problems.push((key, why)),
        }
    }
    if !problems.is_empty() {
        return Err(Failure::InSettings(problems));
    }
    let cleared = group(name).filter(|definition| clear.iter().any(|key| key == definition.key));
    rows.extend(cleared.map(|definition| (definition, String::new())));

    let (now, user, token) = (app.now().stored(), caller.user_id(), caller.token_id());
    let mut database = app.database.write().await?;
    for (definition, value) in rows {
        sqlx::query!(
            "INSERT OR REPLACE INTO setting
                 (key, value, secret, updated_at, updated_by, updated_by_token_id)
             VALUES (?, ?, ?, ?, ?, ?)",
            definition.key,
            value,
            definition.is_secret,
            now,
            user,
            token
        )
        .execute(&mut *database)
        .await?;
    }
    database.commit().await?;
    Ok(())
}

/// Forget what is saved, so the environment, `.env` or the default counts again.
pub async fn reset(definition: &Definition, app: &App) -> Result<(), Failure> {
    sqlx::query!("DELETE FROM setting WHERE key = ?", definition.key)
        .execute(app.database.connections())
        .await?;
    Ok(())
}
