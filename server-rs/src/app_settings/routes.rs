//! `/api/v1/settings/{group}`: Admins read and change the settings that are saved in the app.
//!
//! Nothing has to be told that a setting changed: both servers read it each time they need it.
//! Only the Home Assistant links are started again, when theirs change.

use axum::Json;
use axum::extract::State;
use axum::http::{StatusCode, Uri};
use serde::Serialize;

use super::stored::{Current, Source, check, check_cleared, read_group, reset, save};
use super::{Definition, HOME_ASSISTANT, group};
use crate::answers::Failure;
use crate::app::App;
use crate::callers::Admin;
use crate::fields::Fields;
use crate::home_assistant::{self, Entered, Tried};
use crate::paths::decoded;
use crate::query::{Place, Problem};
use crate::sent::Sent;

const LONGEST_NAME: usize = 64;
const MOST_SETTINGS: usize = 32;

#[derive(Serialize)]
pub struct Group {
    group: String,
    settings: Vec<Setting>,
}

#[derive(Serialize)]
struct Setting {
    key: &'static str,
    /// None for a secret, set or not.
    value: Option<String>,
    secret: bool,
    set: bool,
    source: Source,
    has_env: bool,
    unreadable: bool,
}

impl Setting {
    fn shown(current: Current) -> Self {
        let secret = current.definition.is_secret;
        Self {
            key: current.definition.key,
            secret,
            set: current.value.is_some(),
            value: current.value.filter(|_| !secret),
            source: current.source,
            has_env: current.has_env,
            unreadable: current.is_unreadable,
        }
    }
}

async fn show(name: String, app: &App) -> Result<Json<Group>, Failure> {
    let settings = read_group(&name, &app.database, &app.settings).await?;
    Ok(Json(Group {
        group: name,
        settings: settings.into_iter().map(Setting::shown).collect(),
    }))
}

/// The part of `/api/v1/settings/{name}/{key}` with this number.
fn part(uri: &Uri, number: usize) -> String {
    let path = decoded(uri);
    let names = path.strip_prefix("/api/v1/settings/");
    let mut names = names.unwrap_or_default().split('/');
    names.nth(number).unwrap_or_default().to_owned()
}

fn too_long(what: &'static str, name: &str) -> Option<Problem> {
    (name.chars().count() > LONGEST_NAME).then(|| {
        let place = vec![Place::Name("path"), Place::Name(what)];
        let message = format!("String should have at most {LONGEST_NAME} characters");
        Problem::new("string_too_long", place, message)
    })
}

fn in_group(name: &str) -> Result<Vec<&'static Definition>, Failure> {
    let settings: Vec<_> = group(name).collect();
    if settings.is_empty() {
        return Err(Failure::NotFound("No such settings group"));
    }
    Ok(settings)
}

pub async fn get_group(State(app): State<App>, _: Admin, uri: Uri) -> Result<Json<Group>, Failure> {
    let name = part(&uri, 0);
    if let Some(problem) = too_long("name", &name) {
        return Err(Failure::Invalid(vec![problem]));
    }
    in_group(&name)?;
    show(name, &app).await
}

pub async fn save_group(
    State(app): State<App>,
    uri: Uri,
    Sent {
        caller: Admin(caller),
        mut fields,
    }: Sent<Admin>,
) -> Result<Json<Group>, Failure> {
    let name = part(&uri, 0);
    if let Some(problem) = too_long("name", &name) {
        fields.add(problem);
    }
    let (values, clear) = read_changes(fields)?;
    in_group(&name)?;
    if save(&name, values, clear, &caller, &app).await? {
        changed(&name, &app).await;
    }
    show(name, &app).await
}

type Changes = (Vec<(String, String)>, Vec<String>);

fn read_changes(mut fields: Fields) -> Result<Changes, Failure> {
    let values = fields.texts_by_name("values", MOST_SETTINGS);
    let clear = fields.texts("clear", MOST_SETTINGS);
    fields.finish(|| Some((values, clear)))
}

pub async fn reset_setting(
    State(app): State<App>,
    _: Admin,
    uri: Uri,
) -> Result<StatusCode, Failure> {
    let (name, key) = (part(&uri, 0), part(&uri, 1));
    let problems = [too_long("name", &name), too_long("key", &key)];
    let problems: Vec<Problem> = problems.into_iter().flatten().collect();
    if !problems.is_empty() {
        return Err(Failure::Invalid(problems));
    }
    let mut settings = in_group(&name)?.into_iter();
    let definition = settings.find(|definition| definition.key == key);
    let definition = definition.ok_or(Failure::NotFound("No such setting"))?;
    if reset(definition, &app).await? {
        changed(&name, &app).await;
    }
    Ok(StatusCode::NO_CONTENT)
}

/// `POST /api/v1/settings/home-assistant/test`: try the broker and Home Assistant once, with the
/// values entered (not saved) on top of the saved ones. The results are only what went wrong,
/// never a server's own words, which could repeat an address or a user name.
pub async fn test_home_assistant(
    State(app): State<App>,
    Sent {
        caller: Admin(_),
        fields,
    }: Sent<Admin>,
) -> Result<Json<Tried>, Failure> {
    let (values, clear) = read_changes(fields)?;
    let values = check(HOME_ASSISTANT, values)?;
    check_cleared(HOME_ASSISTANT, &clear)?;
    let settings = read_group(HOME_ASSISTANT, &app.database, &app.settings).await?;
    let values = values
        .into_iter()
        .map(|(definition, value)| (definition.key.to_owned(), value));
    let entered = Entered {
        values: values.collect(),
        cleared: clear,
    };
    Ok(Json(home_assistant::test(settings, &entered).await))
}

/// The Home Assistant links start again with the settings saved now.
async fn changed(name: &str, app: &App) {
    if name == HOME_ASSISTANT {
        app.home_assistant.reload(app).await;
    }
}
