//! The files of requests: model files and photos. They are in one folder beside the database,
//! under names that say nothing. A backup of the database doesn't have them, so one can be
//! missing.

use std::fs;
use std::io::ErrorKind;
use std::path::{Path, PathBuf};

use crate::app::App;

/// The folder of the files. It isn't there before the first upload.
pub fn folder(app: &App) -> PathBuf {
    folder_beside(&app.settings.database)
}

pub fn folder_beside(database: &Path) -> PathBuf {
    database.with_file_name("request-files")
}

pub fn path(app: &App, stored_name: &str) -> PathBuf {
    folder(app).join(stored_name)
}

pub fn is_there(app: &App, stored_name: &str) -> bool {
    path(app, stored_name).is_file()
}

/// Delete one that no request has any more. Do this after the change is committed.
pub fn delete(app: &App, stored_name: &str) {
    delete_at(&path(app, stored_name));
}

pub fn delete_at(path: &Path) {
    if let Err(error) = fs::remove_file(path)
        && error.kind() != ErrorKind::NotFound
    {
        eprintln!("rollcall: a request's old file couldn't be deleted: {error}");
    }
}

/// What is in those of these files that aren't missing.
pub fn read_those_there<'a>(
    app: &App,
    stored_names: impl Iterator<Item = &'a String>,
) -> Vec<Vec<u8>> {
    stored_names
        .filter_map(|name| fs::read(path(app, name)).ok())
        .collect()
}
