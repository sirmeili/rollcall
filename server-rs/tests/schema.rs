//! The database's tables: made for a new install, taken over from release 1.4.0, and refused as
//! any earlier release left them.

mod support;

use std::collections::BTreeMap;
use std::fs;
use std::path::Path;
use std::process::{Child, Command, Output, Stdio};
use std::thread::sleep;
use std::time::Duration;

use rstest::rstest;
use serde_json::json;
use sqlx::sqlite::{SqliteConnectOptions, SqliteConnection, SqliteJournalMode};
use sqlx::{AssertSqlSafe, Connection};
use support::answer::send;
use support::callers::{cookie, session_in};
use support::fake_mail::{FakeMail, USER};
use support::fake_push::FakePush;
use support::phones::WebPushPhone;
use support::program::{ADMIN_TOKEN, DATABASE};
use support::server::Server;
use support::tool::without_profile;
use tempfile::TempDir;

const OLD_NAME: &str = "filament.db";
/// The settings key that filled.db's secrets are sealed with.
const SETTINGS_KEY: &str = "dGhlIHNldHRpbmdzIGtleSBvZiBhIDEuNC4wIHRlc3Q=";

// Databases as release 1.4.0 left them, as SQL text. The code of tag v1.4.0 (c5df80ea) made them
// once, with its own migrations and its own locked packages, run by
// server-rs/tests/databases_of_1_4_0.py as it was in commit 9291dd27. The text is what
// `iterdump()` of Python's sqlite3 gives. Don't edit or make them again: they are what an
// install of 1.4.0 has.

/// A new install.
const EMPTY: &str = include_str!("databases_of_1_4_0/empty.sql");
/// What was then stored in it: values of every kind that the server stores.
const FILLED: &str = include_str!("databases_of_1_4_0/filled.sql");
/// A release before 1.4.0: every migration but the last.
const EARLIER: &str = include_str!("databases_of_1_4_0/earlier.sql");

/// A folder with one of these databases, under the name `file`.
async fn folder_with(name: &str, file: &str) -> TempDir {
    let parts: &[&'static str] = match name {
        "empty.db" => &[EMPTY],
        "filled.db" => &[EMPTY, FILLED],
        "earlier.db" => &[EARLIER],
        _ => panic!("no database {name}"),
    };
    let folder = tempfile::tempdir().unwrap();
    let options = SqliteConnectOptions::new()
        .filename(folder.path().join(file))
        .create_if_missing(true)
        // The text doesn't say it.
        .journal_mode(SqliteJournalMode::Wal);
    let mut connection = SqliteConnection::connect_with(&options).await.unwrap();
    for part in parts {
        sqlx::raw_sql(*part).execute(&mut connection).await.unwrap();
    }
    // It is then one whole file, without a -wal file.
    connection.close().await.unwrap();
    folder
}

/// The schema and the rows of one of these databases.
async fn contents(name: &str) -> (Vec<String>, BTreeMap<String, Vec<String>>) {
    let folder = folder_with(name, DATABASE).await;
    let database = folder.path().join(DATABASE);
    (schema(&database).await, rows(&database).await)
}

fn rollcall(folder: &Path, arguments: &[&str]) -> Command {
    let database = format!("sqlite:///{}", folder.join(DATABASE).display());
    let mut command = Command::new(env!("CARGO_BIN_EXE_rollcall"));
    command
        .args(arguments)
        .current_dir(folder)
        .env("DATABASE_URL", database)
        .stderr(Stdio::piped());
    command
}

/// Only bring the database up to date, as rc-admin does.
fn migrate(folder: &Path) -> Output {
    rollcall(folder, &["--migrate-only"]).output().unwrap()
}

/// Start it with a stand-in for the Python server that says so and ends.
fn start(folder: &Path) -> Output {
    let python = "echo python was started >&2; exit 7";
    let arguments = ["--listen", "127.0.0.1:0", "--", "sh", "-c", python];
    rollcall(folder, &arguments).output().unwrap()
}

fn log(output: &Output) -> String {
    String::from_utf8(output.stderr.clone()).unwrap()
}

fn migrated(folder: &Path) {
    let output = migrate(folder);
    assert!(output.status.success(), "{}", log(&output));
}

async fn open(database: &Path) -> SqliteConnection {
    let options = SqliteConnectOptions::new().filename(database);
    SqliteConnection::connect_with(&options).await.unwrap()
}

async fn run(database: &Path, statements: &'static str) {
    let mut connection = open(database).await;
    sqlx::raw_sql(statements)
        .execute(&mut connection)
        .await
        .unwrap();
    connection.close().await.unwrap();
}

async fn texts(connection: &mut SqliteConnection, query: String) -> Vec<String> {
    sqlx::query_scalar(AssertSqlSafe(query))
        .fetch_all(connection)
        .await
        .unwrap()
}

/// The SQL of a table or index, with a table's constraints sorted. Alembic wrote them in a random
/// order whenever it changed a table, so no two databases made by 1.4.0 have the same.
fn with_sorted_constraints(sql: &str) -> String {
    let (mut constraints, mut lines): (Vec<&str>, Vec<&str>) = sql
        .lines()
        .map(|line| line.trim_end_matches([',', ' ']))
        .partition(|line| line.starts_with("\tCONSTRAINT"));
    constraints.sort_unstable();
    lines.append(&mut constraints);
    lines.join("\n")
}

/// Every table and index, as it was written, and what else a file's schema has.
async fn schema(database: &Path) -> Vec<String> {
    let mut connection = open(database).await;
    let mut schema = texts(
        &mut connection,
        "SELECT type || ' ' || name || ' on ' || tbl_name || ': ' || coalesce(sql, 'automatic')
         FROM sqlite_master WHERE tbl_name <> '_sqlx_migrations' ORDER BY 1"
            .to_owned(),
    )
    .await
    .iter()
    .map(|sql| with_sorted_constraints(sql))
    .collect::<Vec<_>>();
    for pragma in ["user_version", "application_id", "page_size", "encoding"] {
        let query = format!("SELECT '{pragma} ' || {pragma} FROM pragma_{pragma}");
        schema.append(&mut texts(&mut connection, query).await);
    }
    let query = "SELECT 'journal_mode ' || journal_mode FROM pragma_journal_mode".to_owned();
    schema.append(&mut texts(&mut connection, query).await);
    connection.close().await.unwrap();
    schema
}

/// Every row of every table. quote() shows a value's type too: 1, 1.0, '1' and X'31' differ.
async fn rows(database: &Path) -> BTreeMap<String, Vec<String>> {
    let mut connection = open(database).await;
    let tables = "SELECT name FROM sqlite_master
                  WHERE type = 'table' AND name <> '_sqlx_migrations'";
    let mut rows = BTreeMap::new();
    for table in texts(&mut connection, tables.to_owned()).await {
        let columns =
            format!("SELECT 'quote(\"' || name || '\")' FROM pragma_table_info('{table}')");
        let columns = texts(&mut connection, columns).await.join(" || ', ' || ");
        let values = format!("SELECT {columns} FROM \"{table}\" ORDER BY rowid");
        rows.insert(table, texts(&mut connection, values).await);
    }
    connection.close().await.unwrap();
    rows
}

/// Every file in the folder and its bytes, but for SQLite's index of the -wal file, which any
/// reader may write again.
fn files(folder: &Path) -> BTreeMap<String, Vec<u8>> {
    fs::read_dir(folder)
        .unwrap()
        .map(|entry| entry.unwrap().path())
        .map(|file| {
            let name = file.file_name().unwrap().to_str().unwrap().to_owned();
            (name, fs::read(file).unwrap())
        })
        .filter(|(name, _)| !name.ends_with("-shm"))
        .collect()
}

#[tokio::test]
async fn a_new_install_has_the_schema_of_1_4_0() {
    let folder = tempfile::tempdir().unwrap();

    migrated(folder.path());

    let new = folder.path().join(DATABASE);
    let (expected, old_rows) = contents("empty.db").await;
    assert!(expected.len() > 80, "{expected:?}");
    assert_eq!(schema(&new).await, expected);
    // Alembic's revision included, so that 1.4.0 opens it too.
    assert_eq!(rows(&new).await, old_rows);
}

/// Times, enums, JSON and sealed settings, all as the Python server wrote them.
#[tokio::test]
async fn a_1_4_0_database_is_taken_over_with_every_value_as_it_was() {
    let folder = folder_with("filled.db", DATABASE).await;
    let database = folder.path().join(DATABASE);
    let before = (schema(&database).await, rows(&database).await);
    assert!(before.1["setting"][1].contains("'v1:"), "{before:?}");

    // The second time there is nothing left to do.
    for _ in 0..2 {
        migrated(folder.path());

        assert_eq!((schema(&database).await, rows(&database).await), before);
        let mut connection = open(&database).await;
        let done = "SELECT version || ' ' || success FROM _sqlx_migrations".to_owned();
        assert_eq!(texts(&mut connection, done).await, ["1 1"]);
    }
}

#[tokio::test]
async fn both_servers_read_a_1_4_0_database() {
    let folder = folder_with("filled.db", DATABASE).await;
    let database = folder.path().join(DATABASE);
    let push_key = rows(&database).await.remove("vapid_key");

    let server = Server::start_in(
        folder,
        &[("SETTINGS_KEY", SETTINGS_KEY), ("COOKIE_SECURE", "false")],
    );
    let viewer = server.machine_token("viewer").await;
    let spools = send(server.get("/api/v1/spools?sort=id").bearer_auth(viewer)).await;
    let sign_in = json!({"username": "frank", "password": "correct horse battery"});
    let signed_in = server
        .request(reqwest::Method::POST, "/api/v1/auth/login")
        .header("X-Requested-With", "rollcall")
        .json(&sign_in);
    let signed_in = send(signed_in).await;
    assert_eq!(signed_in.status, 200, "{}", signed_in.text);
    let cookie = signed_in.header("set-cookie").unwrap().to_owned();
    let email = send(
        server
            .get("/api/v1/settings/email")
            .header("Cookie", cookie),
    )
    .await;

    // In Rust.
    let spools = spools.json();
    assert_eq!(spools["total"], 2, "{spools}");
    let mut spools = spools["items"].as_array().unwrap().clone();
    spools.sort_by_key(|spool| spool["id"].as_i64());
    assert_eq!(spools[0]["state"], "sealed");
    assert_eq!(spools[0]["received_at"], "2026-11-01T09:30:15.123456Z");
    assert_eq!(spools[1]["state"], "open");
    assert_eq!(spools[1]["opened_at"], "2026-11-02T08:00:00Z");
    assert_eq!(spools[1]["product"]["display_name"], "Schwarz — PLA 黒");
    // A sealed one that the settings key doesn't open is unreadable.
    let email = email.json();
    let password = email["settings"]
        .as_array()
        .unwrap()
        .iter()
        .find(|setting| setting["key"] == "smtp_password")
        .unwrap();
    assert_eq!(password["set"], true, "{email}");
    assert_eq!(password["unreadable"], false, "{email}");
    // The phones' key would be made again if it couldn't be opened.
    assert_eq!(
        rows(&server.program.folder.path().join(DATABASE))
            .await
            .remove("vapid_key"),
        push_key
    );
}

/// The password that 1.4.0 sealed is the one the mail server gets.
#[tokio::test]
async fn a_password_that_1_4_0_sealed_is_still_used() {
    let mail = FakeMail::start();
    let server = Server::start_in(
        folder_with("filled.db", DATABASE).await,
        &[("SETTINGS_KEY", SETTINGS_KEY)],
    );
    let mut values = json!({"smtp_host": "127.0.0.1"});
    for (name, value) in mail.settings() {
        if name != "SMTP_PASSWORD" {
            values[name.to_lowercase()] = json!(value);
        }
    }
    let save = server.request(reqwest::Method::PUT, "/api/v1/settings/email");
    let save = save.json(&json!({"values": values}));
    let saved = send(save.bearer_auth(ADMIN_TOKEN)).await;
    assert_eq!(saved.status, 200, "{}", saved.text);
    let boss = server.session("admin").await;
    server
        .sql("UPDATE user SET email = 'boss@example.com'")
        .await;

    let test = server.write(reqwest::Method::POST, "/api/v1/settings/email/test", &boss);
    let answer = send(test).await;

    assert_eq!(answer.json()["ok"], true, "{}", answer.text);
    let [email] = mail.wait_for().await;
    let password = "a sealed password".to_owned();
    assert_eq!(email.login, Some((USER.to_owned(), password)));
}

#[tokio::test]
async fn the_database_is_ready_before_the_python_server_starts() {
    let folder = tempfile::tempdir().unwrap();
    let copy = "cp rollcall.db* copy/; exit 7";
    fs::create_dir(folder.path().join("copy")).unwrap();

    let arguments = ["--listen", "127.0.0.1:0", "--", "sh", "-c", copy];
    let output = rollcall(folder.path(), &arguments).output().unwrap();

    assert_eq!(output.status.code(), Some(7), "{}", log(&output));
    let (expected, _) = contents("empty.db").await;
    assert_eq!(
        schema(&folder.path().join("copy").join(DATABASE)).await,
        expected
    );
}

/// Both servers sign with the one stored key, so there is one before the Python server, which
/// would make its own, starts.
#[tokio::test]
async fn the_push_key_is_made_before_the_python_server_starts() {
    let folder = tempfile::tempdir().unwrap();
    let copy = "mkdir copy; cp rollcall.db* copy/; exit 7";

    let arguments = ["--listen", "127.0.0.1:0", "--", "sh", "-c", copy];
    let output = rollcall(folder.path(), &arguments).output().unwrap();

    assert_eq!(output.status.code(), Some(7), "{}", log(&output));
    let mut copy = open(&folder.path().join("copy").join(DATABASE)).await;
    let keys = "SELECT CAST(id AS TEXT) FROM vapid_key".to_owned();
    assert_eq!(texts(&mut copy, keys).await, ["1"]);
}

#[rstest]
#[case::an_earlier_release("earlier.db", "", "revision is 3e7a1c5d9b20, not 3a7e1c5d9b42")]
#[case::an_unknown_revision(
    "empty.db",
    "UPDATE alembic_version SET version_num = 'later'",
    "revision is later, not"
)]
#[case::two_revisions(
    "empty.db",
    "INSERT INTO alembic_version VALUES ('another')",
    "revision is 3a7e1c5d9b42, another, not"
)]
#[case::no_revision("empty.db", "DELETE FROM alembic_version", "revision is none, not")]
#[case::another_programs_database(
    "empty.db",
    "DROP TABLE alembic_version",
    "revision is none, not"
)]
#[tokio::test]
async fn any_other_database_is_refused_and_left_as_it_is(
    #[case] name: &str,
    #[case] change: &'static str,
    #[case] reason: &str,
    #[values(DATABASE, OLD_NAME)] file: &str,
) {
    let folder = folder_with(name, file).await;
    run(&folder.path().join(file), change).await;
    let before = files(folder.path());
    assert_eq!(before.len(), 1);

    let refusals = [start(folder.path()), migrate(folder.path())];

    for refused in refusals {
        let log = log(&refused);
        assert_eq!(refused.status.code(), Some(1), "{log}");
        assert!(log.contains(reason), "{log}");
        assert!(log.contains(&format!("{file} can't be used")), "{log}");
        assert!(!log.contains("python was started"), "{log}");
    }
    assert!(files(folder.path()) == before, "a file was changed");
    let left: Vec<_> = fs::read_dir(folder.path()).unwrap().collect();
    assert_eq!(left.len(), 1, "{left:?}");
}

/// Copy a database while it is open, so that `change` is only in the -wal file, as when the
/// container was killed.
async fn killed_after(change: &'static str, name: &str, file: &str) -> TempDir {
    let source = folder_with(name, file).await;
    let mut connection = open(&source.path().join(file)).await;
    sqlx::raw_sql(change)
        .execute(&mut connection)
        .await
        .unwrap();
    let folder = tempfile::tempdir().unwrap();
    for (name, bytes) in files(source.path()) {
        fs::write(folder.path().join(name), bytes).unwrap();
    }
    assert!(folder.path().join(format!("{file}-wal")).exists());
    folder
}

#[tokio::test]
async fn a_refused_database_keeps_the_changes_not_yet_in_its_main_file() {
    for file in [DATABASE, OLD_NAME] {
        let to_earlier = "UPDATE alembic_version SET version_num = 'earlier'";
        let folder = killed_after(to_earlier, "empty.db", file).await;
        let before = files(folder.path());

        let refused = start(folder.path());

        assert!(
            log(&refused).contains("revision is earlier"),
            "{}",
            log(&refused)
        );
        assert!(files(folder.path()) == before, "a file was changed");
    }
}

#[tokio::test]
async fn changes_not_yet_in_the_main_file_are_taken_over() {
    let last = "UPDATE alembic_version SET version_num = '3a7e1c5d9b42';
                INSERT INTO setting (key, value, secret, updated_at)
                VALUES ('tz', 'only in the wal', 0, '2026-11-01 08:00:00.000000')";
    for file in [DATABASE, OLD_NAME] {
        let folder = killed_after(last, "empty.db", file).await;

        migrated(folder.path());

        assert!(!folder.path().join(OLD_NAME).exists());
        let rows = rows(&folder.path().join(DATABASE)).await;
        assert!(rows["setting"][0].contains("only in the wal"), "{rows:?}");
    }
}

#[tokio::test]
async fn a_database_by_the_old_name_is_moved() {
    let folder = folder_with("filled.db", OLD_NAME).await;
    let before = rows(&folder.path().join(OLD_NAME)).await;

    let output = migrate(folder.path());

    assert!(log(&output).contains("rollcall: moved"), "{}", log(&output));
    assert!(!folder.path().join(OLD_NAME).exists());
    assert_eq!(rows(&folder.path().join(DATABASE)).await, before);
}

/// The -wal file is renamed first, and holds the last changes: here, the ones that brought the
/// database to 1.4.0's revision.
#[tokio::test]
async fn a_move_that_was_cut_short_is_finished() {
    let last = "UPDATE alembic_version SET version_num = '3a7e1c5d9b42'";
    let folder = killed_after(last, "earlier.db", OLD_NAME).await;
    let wal = |file: &str| folder.path().join(format!("{file}-wal"));
    fs::rename(wal(OLD_NAME), wal(DATABASE)).unwrap();

    migrated(folder.path());

    assert!(!folder.path().join(OLD_NAME).exists());
    let rows = rows(&folder.path().join(DATABASE)).await;
    assert_eq!(rows["alembic_version"], ["'3a7e1c5d9b42'"]);
}

#[tokio::test]
async fn a_move_that_fails_opens_no_new_database() {
    let folder = folder_with("empty.db", OLD_NAME).await;
    fs::write(folder.path().join("filament.db-shm"), "").unwrap();
    // In the way of the new name, and not to be replaced by a file.
    fs::create_dir_all(folder.path().join("rollcall.db-shm/inside")).unwrap();

    let output = start(folder.path());

    assert_eq!(output.status.code(), Some(1));
    assert!(
        log(&output).contains("could not rename"),
        "{}",
        log(&output)
    );
    assert!(!log(&output).contains("python was started"));
    assert!(folder.path().join(OLD_NAME).exists());
    assert!(!folder.path().join(DATABASE).exists());
}

#[tokio::test]
async fn with_both_names_the_new_one_is_used() {
    let folder = folder_with("filled.db", DATABASE).await;
    let old = folder.path().join(OLD_NAME);
    let earlier = folder_with("earlier.db", OLD_NAME).await;
    fs::copy(earlier.path().join(OLD_NAME), &old).unwrap();
    let before = (
        rows(&folder.path().join(DATABASE)).await,
        fs::read(&old).unwrap(),
    );

    let output = migrate(folder.path());

    assert!(output.status.success());
    assert!(
        log(&output).contains("left as it was, unused"),
        "{}",
        log(&output)
    );
    let after = (
        rows(&folder.path().join(DATABASE)).await,
        fs::read(&old).unwrap(),
    );
    assert!(after == before);
}

#[tokio::test]
async fn a_database_by_another_name_moves_nothing() {
    let folder = folder_with("filled.db", OLD_NAME).await;
    let other = folder.path().join("data/other.db");

    let output = rollcall(folder.path(), &["--migrate-only"])
        .env("DATABASE_URL", format!("sqlite:///{}", other.display()))
        .output()
        .unwrap();

    assert!(output.status.success(), "{}", log(&output));
    assert!(folder.path().join(OLD_NAME).exists());
    // Its folder is made too.
    assert_eq!(rows(&other).await["user"], Vec::<String>::new());
}

/// What sqlx leaves when it is stopped between making its own table and the first migration.
#[rstest]
#[case::a_new_install(None, "empty.db")]
#[case::a_1_4_0_database(Some("filled.db"), "filled.db")]
#[tokio::test]
async fn it_carries_on_after_making_only_sqlxs_table(
    #[case] start_from: Option<&str>,
    #[case] result: &str,
) {
    let folder = match start_from {
        Some(name) => folder_with(name, DATABASE).await,
        None => tempfile::tempdir().unwrap(),
    };
    let database = folder.path().join(DATABASE);
    if start_from.is_none() {
        fs::write(&database, "").unwrap();
    }
    let sqlxs_table = "CREATE TABLE _sqlx_migrations (
        version BIGINT PRIMARY KEY, description TEXT NOT NULL,
        installed_on TIMESTAMP NOT NULL DEFAULT CURRENT_TIMESTAMP, success BOOLEAN NOT NULL,
        checksum BLOB NOT NULL, execution_time BIGINT NOT NULL)";
    run(&database, sqlxs_table).await;

    migrated(folder.path());

    let (_, expected) = contents(result).await;
    assert_eq!(rows(&database).await, expected);
}

/// Killed ever later, until it ends by itself. Whatever that leaves, the next start finishes it.
#[rstest]
#[case::a_new_install(None, "empty.db")]
#[case::a_1_4_0_database(Some(DATABASE), "filled.db")]
#[case::a_1_4_0_database_by_its_old_name(Some(OLD_NAME), "filled.db")]
#[tokio::test]
async fn it_can_be_killed_at_any_time(#[case] file: Option<&str>, #[case] result: &str) {
    let expected = contents(result).await;
    let step = Duration::from_millis(1);
    let mut kills = 0;
    for delay in 1.. {
        let folder = match file {
            Some(file) => folder_with(result, file).await,
            None => tempfile::tempdir().unwrap(),
        };
        let mut command = rollcall(folder.path(), &["--migrate-only"]);
        let mut process: Child = without_profile(&mut command).spawn().unwrap();
        sleep(step * delay);
        process.kill().unwrap();
        let ended_by_itself = process.wait().unwrap().success();

        migrated(folder.path());

        let database = folder.path().join(DATABASE);
        assert_eq!((schema(&database).await, rows(&database).await), expected);
        if ended_by_itself {
            break;
        }
        kills += 1;
    }
    assert!(kills > 0);
}

/// SQLite undoes a change that was cut short when it next opens the database, for which it must
/// be allowed to write.
#[tokio::test]
async fn a_change_that_was_cut_short_is_undone_first() {
    let source = folder_with("filled.db", DATABASE).await;
    let database = source.path().join(DATABASE);
    let before = rows(&database).await;
    let mut connection = open(&database).await;
    let unfinished = "PRAGMA journal_mode = DELETE; PRAGMA cache_size = 1; BEGIN;
                      UPDATE alembic_version SET version_num = 'unfinished';
                      UPDATE product SET display_name = hex(zeroblob(9000));
                      UPDATE setting SET value = hex(zeroblob(9000));";
    sqlx::raw_sql(unfinished)
        .execute(&mut connection)
        .await
        .unwrap();
    let folder = tempfile::tempdir().unwrap();
    for (name, bytes) in files(source.path()) {
        fs::write(folder.path().join(name), bytes).unwrap();
    }
    assert!(folder.path().join("rollcall.db-journal").exists());
    drop(connection);

    migrated(folder.path());

    assert_eq!(rows(&folder.path().join(DATABASE)).await, before);
}

#[test]
fn a_file_that_cannot_be_a_database_ends_the_program() {
    let folder = tempfile::tempdir().unwrap();
    let text = folder.path().join("text");
    fs::write(&text, "not a database ".repeat(100)).unwrap();
    let below_text = text.join("rollcall.db");
    for (file, reason) in [
        (folder.path(), "could not read the database"),
        (&text, "could not read the database"),
        (&below_text, "could not make the folder"),
    ] {
        let output = rollcall(folder.path(), &["--migrate-only"])
            .env("DATABASE_URL", format!("sqlite:///{}", file.display()))
            .output()
            .unwrap();

        assert_eq!(output.status.code(), Some(1));
        assert!(log(&output).contains(reason), "{}", log(&output));
    }
}

/// So a second server, started by mistake, leaves the first one's database alone.
#[test]
fn an_address_in_use_is_found_before_the_database_is_touched() {
    let folder = tempfile::tempdir().unwrap();
    let taken = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let address = taken.local_addr().unwrap().to_string();

    let output = rollcall(folder.path(), &["--listen", &address])
        .output()
        .unwrap();

    assert!(
        log(&output).contains("could not listen on"),
        "{}",
        log(&output)
    );
    assert!(!folder.path().join(DATABASE).exists());
}

#[tokio::test]
async fn a_database_from_a_newer_release_is_refused() {
    let folder = tempfile::tempdir().unwrap();
    migrated(folder.path());
    let newer = "INSERT INTO _sqlx_migrations SELECT 999, 'newer', installed_on, success, checksum,
                 execution_time FROM _sqlx_migrations";
    run(&folder.path().join(DATABASE), newer).await;
    let before = files(folder.path());

    let output = start(folder.path());

    let log = log(&output);
    assert_eq!(output.status.code(), Some(1), "{log}");
    assert!(log.contains("could not bring the database"), "{log}");
    assert!(log.contains("migration 999"), "{log}");
    assert!(!log.contains("python was started"), "{log}");
    assert!(files(folder.path()) == before, "a file was changed");
}

/// Phones registered with the public half of the key that 1.4.0 made. Another key would never
/// reach them.
#[tokio::test]
async fn a_push_key_that_1_4_0_made_still_signs() {
    let push = FakePush::start();
    let server = Server::start_in(
        folder_with("filled.db", DATABASE).await,
        &[("SETTINGS_KEY", SETTINGS_KEY)],
    );
    let key = "SELECT public_key || ' ' || private_key || ' ' || created_at FROM vapid_key";
    let made = server.value(key).await.unwrap();
    let phone = WebPushPhone::new("pixel", &push);
    phone.register(&server, "frank").await;
    let session = session_in(&server.sign_in("frank", "correct horse battery").await);

    let test = server.write(
        reqwest::Method::POST,
        "/api/v1/push/devices/pixel/test",
        &session,
    );
    let test = send(test).await;

    assert_eq!(test.json()["ok"], true, "{}", test.text);
    let [message] = push.wait_for().await;
    assert_eq!(phone.decrypt(&message)["kind"], "test");
    let (public_key, _) = made.split_once(' ').unwrap();
    phone.vapid_claims(&message, public_key);
    let config = server
        .get("/api/v1/push/config")
        .header("Cookie", cookie(&session));
    assert_eq!(send(config).await.json()["vapid_public_key"], public_key);
    assert_eq!(server.value(key).await, Some(made));
}
