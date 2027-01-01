//! What is saved in the app, and which value counts.

use std::collections::HashMap;

use serde::Serialize;

use super::{Definition, Starting, group};
use crate::answers::Failure;
use crate::app::App;
use crate::callers::Caller;
use crate::database::Database;
use crate::sealed::SettingsKey;
use crate::settings::Settings;

#[derive(Clone, Copy, PartialEq, Serialize)]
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

/// A saved setting: its value, and whether that is a sealed secret.
pub type Saved = HashMap<String, (String, bool)>;

/// Every setting of a group.
pub async fn read_group(
    name: &str,
    database: &Database,
    settings: &Settings,
) -> Result<Vec<Current>, Failure> {
    let rows = sqlx::query!(r#"SELECT key, value, secret AS "secret: bool" FROM setting"#)
        .fetch_all(database.connections())
        .await?;
    let saved: Saved = rows
        .into_iter()
        .map(|row| (row.key, (row.value, row.secret)))
        .collect();
    // The key is needed only to open a sealed secret.
    let is_sealed = |definition: &Definition| {
        let stored = saved.get(definition.key);
        stored.is_some_and(|(value, is_secret)| *is_secret && !value.is_empty())
    };
    let key = if group(name).any(is_sealed) {
        Some(SettingsKey::of(settings)?)
    } else {
        None
    };
    Ok(current_settings(
        name,
        saved,
        &settings.starting,
        |name, sealed| key.as_ref()?.open(name, sealed),
    ))
}

/// Every setting of a group, from what is saved and what the environment and `.env` set. `open`
/// opens a sealed secret, or gives None.
pub fn current_settings(
    name: &str,
    mut saved: Saved,
    starting: &Starting,
    open: impl Fn(&str, &str) -> Option<String>,
) -> Vec<Current> {
    let current = |definition| current(definition, saved.remove(definition.key), starting, &open);
    group(name).map(current).collect()
}

fn current(
    definition: &'static Definition,
    saved: Option<(String, bool)>,
    starting: &Starting,
    open: impl Fn(&str, &str) -> Option<String>,
) -> Current {
    let starting = starting.get(definition.key);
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
    if let Some((value, is_secret)) = saved {
        current.source = Source::App;
        current.value = Some(value).filter(|value| !value.is_empty());
        if let (Some(sealed), true) = (&current.value, is_secret) {
            current.value = open(definition.key, sealed);
            current.is_unreadable = current.value.is_none();
        }
    }
    current
}

fn known(name: &str, key: &str) -> Result<&'static Definition, String> {
    let found = group(name).find(|definition| definition.key == key);
    found.ok_or_else(|| "not a setting here".to_owned())
}

/// The values to store, or what is wrong with each.
pub fn check(
    name: &str,
    values: Vec<(String, String)>,
) -> Result<Vec<(&'static Definition, String)>, Failure> {
    let mut checked = Vec::new();
    let mut problems: Vec<(String, String)> = Vec::new();
    for (key, value) in values {
        let clean = known(name, &key);
        match clean.and_then(|definition| Ok((definition, definition.clean(&value)?))) {
            Ok(value) => checked.push(value),
            Err(why) => problems.push((key, why)),
        }
    }
    if !problems.is_empty() {
        return Err(Failure::InSettings(problems));
    }
    Ok(checked)
}

/// Each setting to turn off must be one of the group's.
pub fn check_cleared(name: &str, clear: &[String]) -> Result<(), Failure> {
    let problems: Vec<(String, String)> = clear
        .iter()
        .filter_map(|key| Some((key.clone(), known(name, key).err()?)))
        .collect();
    if problems.is_empty() {
        Ok(())
    } else {
        Err(Failure::InSettings(problems))
    }
}

/// Save new values, and turn off the settings in `clear`. An empty secret stays as it is, so
/// that the page need not know it. Nothing is saved if anything is wrong. Whether anything was
/// written.
pub async fn save(
    name: &str,
    values: Vec<(String, String)>,
    mut clear: Vec<String>,
    caller: &Caller,
    app: &App,
) -> Result<bool, Failure> {
    clear.sort();
    clear.dedup();
    check_cleared(name, &clear)?;
    let mut rows = Vec::new();
    for (definition, value) in check(name, values)? {
        if !definition.is_secret {
            rows.push((definition, value));
        } else if !value.is_empty() && !clear.iter().any(|key| key == definition.key) {
            let sealed = SettingsKey::of(&app.settings)?.seal(definition.key, &value)?;
            rows.push((definition, sealed));
        }
    }
    let cleared = group(name).filter(|definition| clear.iter().any(|key| key == definition.key));
    rows.extend(cleared.map(|definition| (definition, String::new())));

    let written = !rows.is_empty();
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
    Ok(written)
}

/// Forget what is saved, so the environment, `.env` or the default counts again. Whether
/// anything was saved.
pub async fn reset(definition: &Definition, app: &App) -> Result<bool, Failure> {
    let done = sqlx::query!("DELETE FROM setting WHERE key = ?", definition.key)
        .execute(app.database.connections())
        .await?;
    Ok(done.rows_affected() > 0)
}
