//! `rc-admin`: manage web app accounts, and the database, from the server's command line.
//!
//! The first Admin is made here, so the app never has a default account. Passwords are always
//! asked for, never given as arguments, so they stay out of the shell's history.
//!
//! ```text
//! rc-admin create-user USERNAME [--role viewer|editor|admin] [--requester]
//! rc-admin reset-password USERNAME
//! rc-admin backup
//! rc-admin restore --for-test BACKUPS_DIR   (test servers only, never the live server)
//! rc-admin reparse-model-files
//! ```

mod accounts;
mod password;
mod restore;

use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::sync::Arc;

use time::OffsetDateTime;

use super::arguments::{Command, Opt, Positional, Takes, Tool, invalid_choice};
use super::failed;
use crate::answers::Failure;
use crate::backups::{KEEP, back_up, prune};
use crate::clock::SystemClock;
use crate::database::Database;
use crate::old_name::{NEW_NAME, OLD_NAME, move_quietly};
use crate::print_requests::reread_model_files;
use crate::python;
use crate::schema::migrate;
use crate::settings::{DATABASE_URL, database_file};
use crate::variables::Variables;

const ROLES: [&str; 3] = ["viewer", "editor", "admin"];
/// What a shell says for a program that Ctrl+C ended.
const INTERRUPTED: u8 = 130;

const TOOL: Tool = Tool {
    itself: Command {
        name: "rc-admin",
        help: include_str!("../help/rc-admin.txt"),
        options: &[],
        positional: None,
    },
    commands: &[
        ("create-user", CREATE_USER),
        ("reset-password", RESET_PASSWORD),
        ("backup", BACKUP),
        ("restore", RESTORE),
        ("reparse-model-files", REPARSE),
    ],
};

const CREATE_USER: Command = Command {
    name: "rc-admin create-user",
    help: include_str!("../help/rc-admin-create-user.txt"),
    options: &[
        Opt {
            name: "--role",
            takes: Takes::One(role),
            required: false,
        },
        Opt {
            name: "--requester",
            takes: Takes::Nothing,
            required: false,
        },
    ],
    positional: USERNAME,
};

const RESET_PASSWORD: Command = Command {
    name: "rc-admin reset-password",
    help: include_str!("../help/rc-admin-reset-password.txt"),
    options: &[],
    positional: USERNAME,
};

const BACKUP: Command = Command {
    name: "rc-admin backup",
    help: include_str!("../help/rc-admin-backup.txt"),
    options: &[],
    positional: None,
};

const RESTORE: Command = Command {
    name: "rc-admin restore",
    help: include_str!("../help/rc-admin-restore.txt"),
    options: &[Opt {
        name: "--for-test",
        takes: Takes::Nothing,
        required: true,
    }],
    positional: Some(Positional {
        name: "backups_dir",
        several: false,
    }),
};

const REPARSE: Command = Command {
    name: "rc-admin reparse-model-files",
    help: include_str!("../help/rc-admin-reparse-model-files.txt"),
    options: &[],
    positional: None,
};

const USERNAME: Option<Positional> = Some(Positional {
    name: "username",
    several: false,
});

fn role(value: &str) -> Result<(), String> {
    if ROLES.contains(&value) {
        return Ok(());
    }
    Err(invalid_choice(value, &ROLES))
}

/// Why a command didn't do what it was asked.
enum Stop {
    /// Said after `rc-admin: `.
    Because(String),
    /// Ctrl+C was pressed.
    Interrupted,
}

impl From<String> for Stop {
    fn from(reason: String) -> Self {
        Self::Because(reason)
    }
}

impl From<&str> for Stop {
    fn from(reason: &str) -> Self {
        Self::Because(reason.to_owned())
    }
}

impl From<sqlx::Error> for Stop {
    fn from(error: sqlx::Error) -> Self {
        Self::Because(error.to_string())
    }
}

impl From<Failure> for Stop {
    fn from(failure: Failure) -> Self {
        match failure {
            Failure::Broken(reason) => Self::Because(reason),
            other => Self::Because(format!("{other:?}")),
        }
    }
}

pub async fn run(arguments: &[String]) -> ExitCode {
    let (command, given) = match TOOL.parse(arguments) {
        Ok(parsed) => parsed,
        Err(stop) => return stop.tell(),
    };
    let variables = Variables::read();
    // Not a file: refused by each command in its turn.
    let database = database_file(&variables.get_or("DATABASE_URL", DATABASE_URL));
    let done = match command {
        "create-user" => {
            let role = given.one("--role").unwrap_or("admin");
            let requester = given.has("--requester");
            accounts::create(&given.positional[0], role, requester, database).await
        }
        "reset-password" => accounts::reset(&given.positional[0], database).await,
        "backup" => backup(variables.get("BACKUP_DIR"), database.ok()).await,
        "restore" => restore::restore(Path::new(&given.positional[0]), database.ok()).await,
        _ => reread(database).await,
    };
    match done {
        Ok(said) => {
            println!("{said}");
            ExitCode::SUCCESS
        }
        Err(Stop::Because(reason)) => failed("rc-admin", reason),
        Err(Stop::Interrupted) => ExitCode::from(INTERRUPTED),
    }
}

/// Bring the database up to date, or make it, as the server does when it starts: it may not have
/// started yet. It says itself why it can't.
async fn prepare(database: Result<PathBuf, String>) -> Result<(Database, PathBuf), Stop> {
    let migrated = match database {
        Ok(file) => migrate(&file)
            .await
            .map(|()| file)
            .map_err(|error| error.to_string()),
        Err(error) => Err(error),
    };
    match migrated {
        Ok(file) => Ok((Database::new(&file), file)),
        Err(error) => {
            eprintln!("rollcall: {error}");
            Err("the database could not be brought up to date".into())
        }
    }
}

fn now() -> OffsetDateTime {
    OffsetDateTime::now_utc()
}

/// Give `filament.db` its new name, when it is beside a `rollcall.db` that is missing.
fn move_old_database(file: &Path) -> Result<(), String> {
    let old = file.with_file_name(OLD_NAME);
    if file.file_name().is_none_or(|name| name != NEW_NAME) || !old.exists() {
        return Ok(());
    }
    if file.exists() {
        let (file, old) = (python::path(file), python::path(&old));
        eprintln!("using {file}; {old} is left as it was, unused");
        return Ok(());
    }
    move_quietly(&old, file)
}

/// A backup now, as the nightly one is taken.
async fn backup(folder: Option<String>, database: Option<PathBuf>) -> Result<String, Stop> {
    if let Some(file) = &database {
        move_old_database(file)?;
    }
    let (Some(folder), Some(file)) = (folder, database.filter(|file| file.exists())) else {
        return Err("set BACKUP_DIR, and use a database file that exists".into());
    };
    let folder = PathBuf::from(folder);
    let written = back_up(&file, &folder, now()).await?;
    let removed = prune(&folder, KEEP).map_err(|error| error.to_string())?;
    let written = python::path(&written);
    Ok(format!(
        "backup written: {written} ({} old removed)",
        removed.len()
    ))
}

/// Read every request's 3MF again.
async fn reread(database: Result<PathBuf, String>) -> Result<String, Stop> {
    let (connections, file) = prepare(database).await?;
    let clock = Arc::new(SystemClock::start());
    let count = reread_model_files(&connections, &file, clock).await;
    connections.close().await;
    Ok(count?.to_string())
}
