//! Reading the stored 3MFs again, after the reader has learned to read more. Nothing else changes
//! the details of a file after it was uploaded: looking at a request reads only what is stored.

use std::fmt;
use std::path::Path;
use std::sync::Arc;

use super::files::folder_beside;
use super::model_reader::UNREADABLE;
use super::uploading::read_details_at;
use crate::answers::Failure;
use crate::clock::Clock;
use crate::database::Database;
use crate::stock::Change;
use crate::times::Time;

/// How many of the files there are of each kind.
#[derive(Debug, Default, PartialEq)]
pub struct Reread {
    /// Everything was read.
    pub read: usize,
    /// Something couldn't be read or isn't in the file. A file that isn't sliced is one of these.
    pub partly_read: usize,
    pub unreadable: usize,
    /// It isn't on the disk. Its details stay as they were.
    pub missing: usize,
}

impl fmt::Display for Reread {
    fn fmt(&self, formatter: &mut fmt::Formatter) -> fmt::Result {
        write!(
            formatter,
            "model files read {}, partly read {}, unreadable {}, missing {}",
            self.read, self.partly_read, self.unreadable, self.missing
        )
    }
}

/// Read the 3MF of every request again, and store its details. A filament that was chosen for one
/// of the file's own keeps that only if the file still has it.
///
/// Each file is stored by itself, so the server can go on with its work between them.
pub async fn reread_model_files(
    database: &Database,
    database_file: &Path,
    clock: Arc<dyn Clock>,
) -> Result<Reread, Failure> {
    let requests = sqlx::query!(
        r#"SELECT id, file_stored_name AS "stored_name!" FROM print_request
           WHERE file_kind = '3mf' AND file_stored_name IS NOT NULL
           ORDER BY id"#
    )
    .fetch_all(database.connections())
    .await?;

    let folder = folder_beside(database_file);
    let mut count = Reread::default();
    for request in requests {
        let path = folder.join(&request.stored_name);
        if !path.is_file() {
            count.missing += 1;
            continue;
        }
        let details = read_details_at(&path, clock.clone()).await;
        if details.warnings.iter().any(|it| it == UNREADABLE) {
            count.unreadable += 1;
        } else if details.warnings.is_empty() {
            count.read += 1;
        } else {
            count.partly_read += 1;
        }

        let stored = details.to_stored()?;
        let mut change = Change::start_at(database, Time::of(clock.now())).await?;
        // Unless it was given another file in the meantime.
        let updated = sqlx::query!(
            "UPDATE print_request SET model_details = ? WHERE id = ? AND file_stored_name = ?",
            stored,
            request.id,
            request.stored_name
        )
        .execute(&mut *change)
        .await?;
        if updated.rows_affected() == 1 {
            sqlx::query!(
                "UPDATE filament_choice SET model_filament = NULL
                 WHERE request_id = ? AND model_filament NOT IN
                       (SELECT value ->> 'number' FROM json_each(?, '$.model_filaments'))",
                request.id,
                stored
            )
            .execute(&mut *change)
            .await?;
        }
        change.commit().await?;
    }
    Ok(count)
}
