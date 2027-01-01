//! The move from the database's old name: an install from before RollCall's name kept its data in
//! `filament.db`, which becomes `rollcall.db`.
//!
//! Only a database configured as `rollcall.db` is moved to, from `filament.db` in the same folder.

use std::fs;
use std::path::{Path, PathBuf};

use crate::database::beside;

pub const NEW_NAME: &str = "rollcall.db";
pub const OLD_NAME: &str = "filament.db";
/// SQLite's files beside a database: changes that aren't in the main file yet.
const SIDE_FILES: [&str; 2] = ["-wal", "-shm"];

/// The database under its old name, if it is the one to use.
pub fn old_database(file: &Path) -> Option<PathBuf> {
    let old = file.with_file_name(OLD_NAME);
    if file.file_name()? != NEW_NAME || !old.exists() {
        return None;
    }
    if file.exists() {
        let (file, old) = (file.display(), old.display());
        eprintln!("rollcall: using {file}; {old} is left as it was, unused");
        return None;
    }
    Some(old)
}

/// Whether a move was cut short, so that the last changes already have the new name.
pub fn is_half_moved(file: &Path) -> bool {
    beside(file, "-wal").exists()
}

pub fn move_old_database(old: &Path, file: &Path) -> Result<(), String> {
    move_quietly(old, file)?;
    eprintln!("rollcall: moved {} to {}", old.display(), file.display());
    Ok(())
}

/// The same, without saying so, as `rc-admin backup` did.
pub fn move_quietly(old: &Path, file: &Path) -> Result<(), String> {
    // The main file goes last: until it moves, the next start carries on with the move.
    for suffix in SIDE_FILES {
        let side = beside(old, suffix);
        if side.exists() {
            rename(&side, &beside(file, suffix))?;
        }
    }
    rename(old, file)
}

fn rename(from: &Path, to: &Path) -> Result<(), String> {
    fs::rename(from, to).map_err(|error| {
        let (from, to) = (from.display(), to.display());
        format!("could not rename {from} to {to}: {error}")
    })
}
