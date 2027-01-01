//! Reading the stored 3MFs again, for when the reader has learned something new. `rc-admin
//! reparse-model-files` does it (tests/rc_admin.rs); this calls what it uses, in the test.

mod support;

use std::fs;
use std::sync::Arc;

use rollcall::clock::SystemClock;
use rollcall::database::Database;
use rollcall::{Reread, reread_model_files};
use serde_json::{Value, json};
use support::model_files::{ASCII_STL, real};
use support::program::DATABASE;
use support::requests::Desk;

const SLICED: &str = "sliced-all-plates.gcode.3mf";

async fn reread(desk: &Desk) -> Reread {
    let file = desk.shelf.server.program.folder.path().join(DATABASE);
    let database = Database::new(&file);
    let clock = Arc::new(SystemClock::start());
    let count = reread_model_files(&database, &file, clock).await.unwrap();
    database.close().await;
    count
}

/// A request with a file. What is stored of its details is then replaced.
async fn request(desk: &Desk, name: &str, file: Vec<u8>, details: &str) -> i64 {
    let upload = desk.uploaded(name, file).await;
    let id = desk.submitted_with(&upload).await["id"].as_i64().unwrap();
    desk.sql(format!(
        "UPDATE print_request SET model_details = '{details}' WHERE id = {id}"
    ))
    .await;
    id
}

/// Where the file of a request is.
async fn path(desk: &Desk, id: i64) -> std::path::PathBuf {
    let name = format!("SELECT file_stored_name FROM print_request WHERE id = {id}");
    desk.files()
        .join(desk.shelf.server.value(&name).await.unwrap())
}

/// The filament of the file that each choice of a request is for.
fn assigned(request: &Value) -> Vec<Option<i64>> {
    let choices = request["choices"].as_array().unwrap().iter();
    choices
        .map(|choice| choice["model_filament"].as_i64())
        .collect()
}

#[tokio::test]
async fn every_stored_3mf_is_read_again() {
    let desk = Desk::new().await;
    let sliced = request(&desk, "a.3mf", real(SLICED), "null").await;
    let project = request(&desk, "b.3mf", real("project.3mf"), "null").await;
    let broken = request(&desk, "c.3mf", real(SLICED), "null").await;
    fs::write(path(&desk, broken).await, "no zip any more").unwrap();
    let missing = request(&desk, "d.3mf", real(SLICED), "null").await;
    fs::remove_file(path(&desk, missing).await).unwrap();
    let stl = request(&desk, "e.stl", ASCII_STL.to_vec(), "null").await;
    desk.submitted(json!({})).await;

    let count = reread(&desk).await;

    let said = "model files read 1, partly read 1, unreadable 1, missing 1";
    assert_eq!(count.to_string(), said);
    let details = async |id| desk.seen(&desk.rita, id).await["model_details"].clone();
    // Just what an upload stores.
    let upload = desk.uploaded("a.3mf", real(SLICED)).await;
    assert_eq!(details(sliced).await, upload["details"]);
    assert_eq!(details(project).await["parts"][0]["name"], "tile.stl");
    assert_eq!(details(broken).await["model_filaments"], json!([]));
    assert_eq!(details(missing).await, Value::Null);
    assert_eq!(details(stl).await, Value::Null);
}

/// An older reader found filaments that this one doesn't.
#[tokio::test]
async fn a_choice_for_a_filament_that_is_gone_is_for_none() {
    let desk = Desk::new().await;
    let sliced = request(&desk, "a.3mf", real(SLICED), "null").await;
    let broken = request(&desk, "b.3mf", real(SLICED), "null").await;
    let missing = request(&desk, "c.3mf", real(SLICED), "null").await;
    desk.sql("UPDATE filament_choice SET model_filament = 9 WHERE model_filament = 3")
        .await;
    fs::write(path(&desk, broken).await, "no zip any more").unwrap();
    fs::remove_file(path(&desk, missing).await).unwrap();

    reread(&desk).await;

    let seen = async |id| assigned(&desk.seen(&desk.rita, id).await);
    assert_eq!(seen(sliced).await, [Some(1), Some(2), None]);
    assert_eq!(seen(broken).await, [None, None, None]);
    // Nobody knows which filaments a missing file has.
    assert_eq!(seen(missing).await, [Some(1), Some(2), Some(9)]);
}
