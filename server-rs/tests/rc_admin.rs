//! `rc-admin`, run as a process: accounts made and passwords set from the server's command line,
//! a backup now, the newest backup restored on a test server, and the model files read again.

mod support;

use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::os::unix::process::ExitStatusExt;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::thread::sleep;
use std::time::Duration;

use insta::assert_snapshot;
use nix::sys::signal::Signal;
use regex::Regex;
use reqwest::Method;
use serde_json::json;
use sqlx::sqlite::{SqliteConnectOptions, SqliteConnection, SqliteJournalMode, SqliteRow};
use sqlx::{AssertSqlSafe, Connection, Row};
use support::answer::send;
use support::callers::session_in;
use support::model_files::{ASCII_STL, real};
use support::program::{ADMIN_TOKEN, DATABASE};
use support::requests::Desk;
use support::server::Server;
use support::terminal::{Terminal, without_terminal};
use support::tool::{Ran, Tool};
use tempfile::TempDir;
use time::OffsetDateTime;
use time::macros::format_description;

const PASSWORD: &str = "correct horse battery";
const NOW: &str = "2026-11-20 08:00:00.000000";
const SAY_THE_PASSWORD: &str = "Password: ";
const SAY_IT_AGAIN: &str = "Repeat password: ";

// Databases of earlier releases (tests/schema.rs says where they come from).
const EMPTY_1_4_0: &str = include_str!("databases_of_1_4_0/empty.sql");
const FILLED_1_4_0: &str = include_str!("databases_of_1_4_0/filled.sql");
/// A release before 1.4.0: every migration but the last.
const EARLIER: &str = include_str!("databases_of_1_4_0/earlier.sql");
const EARLIER_REVISION: &str = "3e7a1c5d9b20";
/// The first release with users, before settings, printer slots, machine tokens and push
/// registrations.
const FIRST_WITH_USERS: &str = include_str!("databases_of_1_4_0/first_with_users.sql");
const FIRST_WITH_USERS_REVISION: &str = "4c7498d5acb1";

fn url(file: &Path) -> String {
    format!("sqlite:///{}", file.display())
}

/// A folder for `rc-admin` to run in, with the server's database in it once it is made.
struct Admin {
    folder: TempDir,
}

impl Admin {
    fn new() -> Self {
        Self {
            folder: tempfile::tempdir().unwrap(),
        }
    }

    /// Where the server whose database it is runs.
    fn of(server: &Server) -> Admin {
        let admin = Admin::new();
        let database = server.program.folder.path().join(DATABASE);
        fs::write(
            admin.folder.path().join(".env"),
            format!("DATABASE_URL={}\n", url(&database)),
        )
        .unwrap();
        admin
    }

    fn database(&self) -> PathBuf {
        self.folder.path().join(DATABASE)
    }

    /// The settings it runs with: the database, unless a `.env` file says where it is.
    fn settings(&self) -> Vec<(&'static str, String)> {
        if self.folder.path().join(".env").exists() {
            return vec![];
        }
        vec![("DATABASE_URL", url(&self.database()))]
    }

    fn tool(&self, arguments: &[&str]) -> Tool {
        let tool = Tool::new("rc-admin", self.folder.path()).arguments(arguments);
        self.settings()
            .iter()
            .fold(tool, |tool, (name, value)| tool.set(name, value))
    }

    /// Run it with nothing to read on its input.
    fn run(&self, arguments: &[&str]) -> Ran {
        self.tool(arguments).run()
    }

    fn at_terminal(&self, arguments: &[&str]) -> Terminal {
        let settings = self.settings();
        let settings: Vec<(&str, &str)> = settings
            .iter()
            .map(|(name, value)| (*name, value.as_str()))
            .collect();
        Terminal::start("rc-admin", self.folder.path(), arguments, &settings)
    }

    /// Run it as someone types the password twice, and return what it showed.
    fn with_passwords(&self, arguments: &[&str], first: &str, second: &str) -> (i32, String) {
        let mut terminal = self.at_terminal(arguments);
        terminal.wait_for(SAY_THE_PASSWORD);
        terminal.type_line(first);
        terminal.wait_for(SAY_IT_AGAIN);
        terminal.type_line(second);
        terminal.ran()
    }

    fn with_password(&self, arguments: &[&str]) -> (i32, String) {
        self.with_passwords(arguments, PASSWORD, PASSWORD)
    }

    /// Run it with no terminal, with `typed` on its input.
    fn typing(&self, arguments: &[&str], typed: &str) -> Ran {
        let settings = self.settings();
        let settings: Vec<(&str, &str)> = settings
            .iter()
            .map(|(name, value)| (*name, value.as_str()))
            .collect();
        without_terminal("rc-admin", self.folder.path(), arguments, &settings, typed)
    }

    async fn users(&self) -> Vec<String> {
        texts(
            &self.database(),
            "SELECT username || ' ' || role || ' ' || requester FROM user ORDER BY id",
        )
        .await
    }
}

async fn open(file: &Path) -> SqliteConnection {
    let options = SqliteConnectOptions::new().filename(file);
    SqliteConnection::connect_with(&options).await.unwrap()
}

/// The first column of each row, as text. NULL is `NULL`.
async fn texts(file: &Path, query: &str) -> Vec<String> {
    let mut database = open(file).await;
    let rows: Vec<SqliteRow> = sqlx::query(AssertSqlSafe(query))
        .fetch_all(&mut database)
        .await
        .unwrap();
    database.close().await.unwrap();
    rows.iter()
        .map(|row| {
            let value: Option<String> = row.try_get_unchecked(0).unwrap();
            value.unwrap_or("NULL".to_owned())
        })
        .collect()
}

async fn run_sql(file: &Path, statements: &str) {
    let mut database = open(file).await;
    sqlx::raw_sql(AssertSqlSafe(statements))
        .execute(&mut database)
        .await
        .unwrap();
    database.close().await.unwrap();
}

/// A database that this release made, at `file`.
fn made(file: &Path) -> PathBuf {
    fs::create_dir_all(file.parent().unwrap()).unwrap();
    let status = Command::new(env!("CARGO_BIN_EXE_rollcall"))
        .arg("--migrate-only")
        .current_dir(file.parent().unwrap())
        .env("DATABASE_URL", url(file))
        .status()
        .unwrap();
    assert!(status.success());
    file.to_owned()
}

/// A database made from SQL text, at `file`, in one whole file.
async fn from_sql(file: &Path, parts: &[&str]) -> PathBuf {
    fs::create_dir_all(file.parent().unwrap()).unwrap();
    let options = SqliteConnectOptions::new()
        .filename(file)
        .create_if_missing(true)
        .journal_mode(SqliteJournalMode::Wal);
    let mut database = SqliteConnection::connect_with(&options).await.unwrap();
    for part in parts {
        sqlx::raw_sql(AssertSqlSafe(*part))
            .execute(&mut database)
            .await
            .unwrap();
    }
    database.close().await.unwrap();
    file.to_owned()
}

async fn add_user(file: &Path, username: &str) {
    run_sql(
        file,
        &format!(
            "INSERT INTO user (username, password_hash, role, password_changed_at, created_at)
             VALUES ('{username}', 'hash', 'admin', '{NOW}', '{NOW}')"
        ),
    )
    .await;
}

// --- Accounts -------------------------------------------------------------------------------

/// What a terminal shows when it asks for the password twice, before `then`.
fn asked_twice(then: &str) -> String {
    format!("{SAY_THE_PASSWORD}\n{SAY_IT_AGAIN}\n{then}")
}

#[tokio::test]
async fn a_new_user_is_an_admin_who_can_sign_in() {
    let server = Server::start();
    let admin = Admin::of(&server);

    let (code, shown) = admin.with_password(&["create-user", "Frank"]);

    assert_eq!((code, shown), (0, asked_twice("created frank (admin)\n")));
    assert_eq!(server.sign_in("frank", PASSWORD).await.status, 200);
    let user = "SELECT role || ' ' || requester || ' ' || (email IS NULL) FROM user";
    assert_eq!(server.value(user).await.unwrap(), "admin 0 1");
}

#[tokio::test]
async fn a_user_can_have_another_role_and_may_request_prints() {
    let admin = Admin::new();

    let sam = admin.with_password(&["create-user", "sam", "--role", "viewer", "--requester"]);
    let eddie = admin.with_password(&["create-user", "eddie", "--role", "editor"]);

    assert_eq!(sam, (0, asked_twice("created sam (viewer, requester)\n")));
    assert_eq!(eddie, (0, asked_twice("created eddie (editor)\n")));
    assert_eq!(admin.users().await, ["sam viewer 1", "eddie editor 0"]);
}

#[tokio::test]
async fn a_password_that_breaks_the_rules_is_refused_at_once() {
    let admin = Admin::new();
    let mut terminal = admin.at_terminal(&["create-user", "frank"]);
    terminal.wait_for(SAY_THE_PASSWORD);

    terminal.type_line("short");

    let said = "rc-admin: passwords must be 12 to 256 characters\n";
    assert_eq!(terminal.ran(), (1, format!("{SAY_THE_PASSWORD}\n{said}")));
    assert!(admin.users().await.is_empty());
}

#[tokio::test]
async fn the_password_must_be_typed_the_same_twice() {
    let admin = Admin::new();

    let shown = admin.with_passwords(
        &["create-user", "frank"],
        PASSWORD,
        "something else entirely",
    );

    let said = "rc-admin: the passwords do not match\n";
    assert_eq!(shown, (1, asked_twice(said)));
    assert!(admin.users().await.is_empty());
}

#[tokio::test]
async fn a_username_is_taken_in_any_case() {
    let admin = Admin::new();
    admin.with_password(&["create-user", "frank"]);

    let shown = admin.with_password(&["create-user", "FRANK"]);

    let said = "rc-admin: that username is taken\n";
    assert_eq!(shown, (1, asked_twice(said)));
    assert_eq!(admin.users().await, ["frank admin 0"]);
}

#[tokio::test]
async fn a_username_that_breaks_the_rules_is_refused() {
    let admin = Admin::new();

    let shown = admin.with_password(&["create-user", "x!", "--role", "viewer"]);

    let said = "rc-admin: usernames are 3 to 32 characters: letters, digits, '.', '_' or '-', \
                starting with a letter or digit\n";
    assert_eq!(shown, (1, asked_twice(said)));
    assert!(admin.users().await.is_empty());
}

#[tokio::test]
async fn a_new_password_signs_the_user_out_everywhere() {
    let server = Server::start();
    let admin = Admin::of(&server);
    admin.with_password(&["create-user", "alice"]);
    let signed_in = server.sign_in("alice", PASSWORD).await;
    let alice = session_in(&signed_in);
    // One that the Users page made.
    let add = server.write(Method::POST, "/api/v1/users", &alice);
    let bob = json!({"username": "bob", "password": PASSWORD, "role": "viewer"});
    assert_eq!(send(add.json(&bob)).await.status, 201);
    let bobs_session = session_in(&server.sign_in("bob", PASSWORD).await);
    let changed = "SELECT password_changed_at FROM user WHERE username = 'bob'";
    let before = server.value(changed).await;

    let new = "a different passphrase";
    let shown = admin.with_passwords(&["reset-password", "Bob"], new, new);

    assert_eq!(shown, (0, asked_twice("updated bob (viewer)\n")));
    assert_eq!(server.sign_in("bob", PASSWORD).await.status, 401);
    assert_eq!(server.sign_in("bob", new).await.status, 200);
    assert_eq!(server.me(&bobs_session).await.status, 401);
    assert_eq!(server.me(&alice).await.status, 200);
    assert_ne!(server.value(changed).await, before);
}

#[tokio::test]
async fn a_requester_keeps_being_one_with_a_new_password() {
    let admin = Admin::new();
    admin.with_password(&["create-user", "sam", "--role", "editor", "--requester"]);

    let shown = admin.with_password(&["reset-password", "sam"]);

    assert_eq!(shown, (0, asked_twice("updated sam (editor, requester)\n")));
}

#[tokio::test]
async fn nobody_is_asked_for_a_password_for_an_unknown_user() {
    let admin = Admin::new();

    let shown = admin.at_terminal(&["reset-password", " Nobody "]).ran();

    assert_eq!(shown, (1, "rc-admin: no user named 'nobody'\n".to_owned()));
}

#[tokio::test]
async fn without_a_terminal_the_passwords_are_read_from_the_input() {
    let admin = Admin::new();

    let ran = admin.typing(
        &["create-user", "frank"],
        &format!("{PASSWORD}\n{PASSWORD}\n"),
    );

    assert_eq!(
        (ran.code, ran.stdout.as_str()),
        (0, "created frank (admin)\n")
    );
    let warned = "Warning: Password input may be echoed.\n";
    assert!(
        ran.stderr
            .contains(&format!("{warned}{SAY_THE_PASSWORD}\n")),
        "{ran:?}"
    );
    assert!(
        ran.stderr.contains(&format!("{warned}{SAY_IT_AGAIN}\n")),
        "{ran:?}"
    );
    assert_eq!(admin.users().await, ["frank admin 0"]);
}

#[tokio::test]
async fn no_user_is_made_when_the_input_ends_before_the_passwords() {
    let admin = Admin::new();

    for typed in [String::new(), format!("{PASSWORD}\n")] {
        let ran = admin.typing(&["create-user", "frank"], &typed);

        assert_eq!((ran.code, ran.stdout.as_str()), (1, ""), "{ran:?}");
    }
    assert!(admin.users().await.is_empty());
}

#[tokio::test]
async fn ctrl_c_at_the_password_leaves_the_terminal_as_it_was() {
    let admin = Admin::new();
    let mut terminal = admin.at_terminal(&["create-user", "frank"]);
    terminal.wait_for(SAY_THE_PASSWORD);
    assert!(!terminal.echoes(), "what is typed is shown");

    terminal.interrupt();

    let (status, _) = terminal.finish();
    // Python ended by the signal itself; the shell says 130 for either.
    let interrupted = status.signal() == Some(Signal::SIGINT as i32) || status.code() == Some(130);
    assert!(interrupted, "{status:?}");
    assert!(terminal.echoes());
    assert!(admin.users().await.is_empty());
}

#[tokio::test]
async fn ctrl_c_after_the_passwords_stops_before_anything_is_written() {
    let admin = Admin::new();
    admin.with_password(&["create-user", "alice"]);
    let hashes = "SELECT password_hash || ' ' || password_changed_at FROM user";
    let before = texts(&admin.database(), hashes).await;

    for arguments in [
        &["create-user", "frank"] as &[&str],
        &["reset-password", "alice"],
    ] {
        // The server is writing, so rc-admin waits to write once the passwords are typed.
        let mut server = open(&admin.database()).await;
        sqlx::raw_sql("BEGIN IMMEDIATE")
            .execute(&mut server)
            .await
            .unwrap();
        let mut terminal = admin.at_terminal(arguments);
        terminal.wait_for(SAY_THE_PASSWORD);
        terminal.type_line(PASSWORD);
        terminal.wait_for(SAY_IT_AGAIN);
        terminal.type_line(PASSWORD);
        terminal.wait_for("\n");
        sleep(Duration::from_millis(500));

        terminal.interrupt();
        sleep(Duration::from_millis(500));
        sqlx::raw_sql("COMMIT").execute(&mut server).await.unwrap();
        server.close().await.unwrap();

        let (status, shown) = terminal.finish();
        let interrupted =
            status.signal() == Some(Signal::SIGINT as i32) || status.code() == Some(130);
        assert!(interrupted, "{arguments:?}: {status:?} {shown:?}");
    }
    assert_eq!(admin.users().await, ["alice admin 0"]);
    assert_eq!(texts(&admin.database(), hashes).await, before);
}

#[tokio::test]
async fn a_new_database_is_made_first() {
    let admin = Admin::new();
    let database = admin.folder.path().join("data/new.db");
    let env = format!("DATABASE_URL={}\n", url(&database));
    fs::write(admin.folder.path().join(".env"), env).unwrap();

    let shown = admin.with_password(&["create-user", "frank"]);

    assert_eq!(shown, (0, asked_twice("created frank (admin)\n")));
    assert_eq!(
        texts(&database, "SELECT username FROM user").await,
        ["frank"]
    );
}

#[tokio::test]
async fn a_database_that_cannot_be_brought_up_to_date_is_left_as_it_was() {
    let admin = Admin::new();
    let database = from_sql(&admin.database(), &[EARLIER]).await;
    let before = fs::read(&database).unwrap();

    for command in [
        &["create-user", "frank"] as &[&str],
        &["reset-password", "frank"],
        &["reparse-model-files"],
    ] {
        let ran = admin.run(command);

        assert_eq!((ran.code, ran.stdout.as_str()), (1, ""), "{command:?}");
        let name = database.display();
        assert!(
            ran.stderr
                .starts_with(&format!("rollcall: the database {name} can't be used: ")),
            "{ran:?}"
        );
        let said = "\nrc-admin: the database could not be brought up to date\n";
        assert!(ran.stderr.ends_with(said), "{ran:?}");
        assert_eq!(fs::read(&database).unwrap(), before);
    }
}

#[tokio::test]
async fn a_database_that_is_not_a_file_cannot_be_used() {
    let admin = Admin::new();

    for command in [
        &["create-user", "frank"] as &[&str],
        &["reparse-model-files"],
    ] {
        let ran = Tool::new("rc-admin", admin.folder.path())
            .arguments(command)
            .set("DATABASE_URL", "sqlite://")
            .run();

        let said = "rollcall: DATABASE_URL must be a SQLite file, such as \
                    sqlite:////data/rollcall.db\n\
                    rc-admin: the database could not be brought up to date\n";
        assert_eq!(
            (ran.code, ran.stdout.as_str(), ran.stderr.as_str()),
            (1, "", said)
        );
    }
}

// --- Backups --------------------------------------------------------------------------------

/// A folder with a database of this release holding three spools, and a settings key beside it.
async fn with_a_database() -> Admin {
    let admin = Admin::new();
    made(&admin.database());
    let spools = "INSERT INTO product (id, filament_type, color_rgba, display_name,
                                       low_stock_threshold, provisional, created_at)
                  VALUES (1, 'PLA', '000000FF', 'Black PLA', 0, 0, '2026-11-01 08:00:00.000000');
                  INSERT INTO spool (product_id, created_at)
                  VALUES (1, '2026-11-01 08:00:00.000000'), (1, '2026-11-01 08:00:00.000000'),
                         (1, '2026-11-01 08:00:00.000000')";
    run_sql(&admin.database(), spools).await;
    fs::write(admin.folder.path().join("settings.key"), "a key").unwrap();
    admin
}

async fn spools(file: &Path) -> Vec<String> {
    texts(file, "SELECT count(*) FROM spool").await
}

fn names(folder: &Path) -> Vec<String> {
    let mut names: Vec<String> = fs::read_dir(folder)
        .unwrap()
        .map(|entry| entry.unwrap().file_name().into_string().unwrap())
        .collect();
    names.sort();
    names
}

/// The file that `backup written: <file> (<n> old removed)` names, and n. The time in its name is
/// now, in UTC.
fn written(ran: &Ran, folder: &str) -> (PathBuf, String) {
    assert_eq!((ran.code, ran.stderr.as_str()), (0, ""), "{ran:?}");
    let pattern = format!(
        r"^backup written: ({}/rollcall-(\d{{8}}T\d{{6}}Z)\.db) \((\d+) old removed\)\n$",
        regex::escape(folder)
    );
    let found = Regex::new(&pattern).unwrap().captures(&ran.stdout);
    let found = found.unwrap_or_else(|| panic!("{ran:?}"));
    let named = format_description!("[year][month][day]T[hour][minute][second]Z");
    let when = time::PrimitiveDateTime::parse(&found[2], named).unwrap();
    let ago = OffsetDateTime::now_utc() - when.assume_utc();
    assert!(
        ago.whole_seconds() >= 0 && ago.whole_seconds() < 60,
        "{ran:?}"
    );
    (PathBuf::from(&found[1]), found[3].to_owned())
}

#[tokio::test]
async fn a_backup_is_written_now_that_only_the_server_may_read() {
    let admin = with_a_database().await;
    let backups = admin.folder.path().join("backups");

    let ran = admin
        .tool(&["backup"])
        .set("BACKUP_DIR", backups.to_str().unwrap())
        .run();

    let (backup, removed) = written(&ran, backups.to_str().unwrap());
    assert_eq!(removed, "0");
    assert_eq!(spools(&backup).await, ["3"]);
    // Nothing half written is left, and the settings key isn't copied.
    assert_eq!(
        names(&backups),
        [backup.file_name().unwrap().to_str().unwrap()]
    );
    let mode = fs::metadata(&backup).unwrap().permissions().mode();
    assert_eq!(mode & 0o777, 0o600);
    // In WAL mode, as the live database is: the header's file format write and read versions.
    let header = fs::read(&backup).unwrap();
    assert_eq!((header[18], header[19]), (2, 2));
}

#[tokio::test]
async fn a_backup_holds_what_is_not_yet_in_the_database_file() {
    let admin = with_a_database().await;
    let backups = admin.folder.path().join("backups");
    let options = SqliteConnectOptions::new()
        .filename(admin.database())
        .journal_mode(SqliteJournalMode::Wal);
    let mut writer = SqliteConnection::connect_with(&options).await.unwrap();
    sqlx::raw_sql(
        "PRAGMA wal_autocheckpoint = 0;
         INSERT INTO spool (product_id, created_at) VALUES (1, '2026-11-02 08:00:00.000000')",
    )
    .execute(&mut writer)
    .await
    .unwrap();

    let ran = admin
        .tool(&["backup"])
        .set("BACKUP_DIR", backups.to_str().unwrap())
        .run();

    writer.close().await.unwrap();
    let (backup, _) = written(&ran, backups.to_str().unwrap());
    assert_eq!(spools(&backup).await, ["4"]);
}

#[tokio::test]
async fn only_the_newest_14_backups_are_kept() {
    let admin = with_a_database().await;
    let backups = admin.folder.path().join("backups");
    fs::create_dir(&backups).unwrap();
    // Those from before the rename are kept or removed by their time too.
    let old: Vec<String> = (1..=16)
        .map(|day| {
            let name = if day % 2 == 0 { "rollcall" } else { "filament" };
            format!("{name}-202611{day:02}T090000Z.db")
        })
        .collect();
    for name in &old {
        fs::write(backups.join(name), "x").unwrap();
    }
    for other in [
        "notes.txt",
        "filament-old.db",
        "rollcall-20261101T090000Z.db.partial",
    ] {
        fs::write(backups.join(other), "mine").unwrap();
    }

    let ran = admin
        .tool(&["backup"])
        .set("BACKUP_DIR", backups.to_str().unwrap())
        .run();

    let (backup, removed) = written(&ran, backups.to_str().unwrap());
    assert_eq!(removed, "3");
    let mut kept: Vec<String> = old[3..].to_vec();
    kept.push(backup.file_name().unwrap().to_str().unwrap().to_owned());
    kept.extend(
        [
            "filament-old.db",
            "notes.txt",
            "rollcall-20261101T090000Z.db.partial",
        ]
        .map(String::from),
    );
    kept.sort();
    assert_eq!(names(&backups), kept);
}

#[tokio::test]
async fn a_backup_needs_a_folder_and_a_database_file() {
    let admin = Admin::new();
    let backups = admin.folder.path().join("backups");
    let backups = backups.to_str().unwrap();
    let missing = url(&admin.database());

    for settings in [
        vec![("DATABASE_URL", missing.as_str())],
        vec![("DATABASE_URL", missing.as_str()), ("BACKUP_DIR", backups)],
        vec![("DATABASE_URL", "sqlite://"), ("BACKUP_DIR", backups)],
        vec![
            ("DATABASE_URL", "sqlite:///:memory:"),
            ("BACKUP_DIR", backups),
        ],
    ] {
        let tool = Tool::new("rc-admin", admin.folder.path()).arguments(&["backup"]);
        let ran = settings
            .iter()
            .fold(tool, |tool, (name, value)| tool.set(name, value))
            .run();

        let said = "rc-admin: set BACKUP_DIR, and use a database file that exists\n";
        assert_eq!(
            ran,
            Ran {
                code: 1,
                stdout: String::new(),
                stderr: said.to_owned()
            }
        );
    }
    assert_eq!(names(admin.folder.path()), Vec::<String>::new());
}

#[tokio::test]
async fn the_first_backup_after_the_upgrade_moves_the_database_to_its_new_name() {
    let admin = with_a_database().await;
    let old = admin.folder.path().join("filament.db");
    fs::rename(admin.database(), &old).unwrap();
    let backups = admin.folder.path().join("backups");

    let ran = admin
        .tool(&["backup"])
        .set("BACKUP_DIR", backups.to_str().unwrap())
        .run();

    let (backup, _) = written(&ran, backups.to_str().unwrap());
    assert!(!old.exists());
    assert_eq!(spools(&admin.database()).await, ["3"]);
    assert_eq!(spools(&backup).await, ["3"]);
}

#[tokio::test]
async fn an_old_database_beside_the_new_one_is_left_as_it_was() {
    let admin = with_a_database().await;
    let old = admin.folder.path().join("filament.db");
    fs::write(&old, "the one before the upgrade").unwrap();
    let backups = admin.folder.path().join("backups");

    let ran = admin
        .tool(&["backup"])
        .set("BACKUP_DIR", backups.to_str().unwrap())
        .run();

    let said = format!(
        "using {}; {} is left as it was, unused\n",
        admin.database().display(),
        old.display()
    );
    assert_eq!((ran.code, ran.stderr), (0, said));
    assert_eq!(fs::read(&old).unwrap(), b"the one before the upgrade");
    let backup = backups.join(names(&backups).pop().unwrap());
    assert_eq!(spools(&backup).await, ["3"]);
}

#[tokio::test]
async fn the_backup_folder_may_be_set_in_dot_env() {
    let admin = with_a_database().await;
    let env = format!(
        "DATABASE_URL={}\nBACKUP_DIR=./saved/\n",
        url(&admin.database())
    );
    fs::write(admin.folder.path().join(".env"), env).unwrap();

    let ran = admin.run(&["backup"]);

    let (backup, _) = written(&ran, "saved");
    assert_eq!(spools(&admin.folder.path().join(backup)).await, ["3"]);
}

// --- Restoring on a test server ---------------------------------------------------------------

/// A test server's folder, and the live server's backups beside it.
struct TestServer {
    admin: Admin,
    backups: TempDir,
}

impl TestServer {
    fn new() -> Self {
        Self {
            admin: Admin::new(),
            backups: tempfile::tempdir().unwrap(),
        }
    }

    fn backup(&self, name: &str) -> PathBuf {
        self.backups.path().join(name)
    }

    fn restore(&self) -> Ran {
        let backups = self.backups.path().to_str().unwrap();
        self.admin.run(&["restore", "--for-test", backups])
    }

    fn database(&self) -> PathBuf {
        self.admin.database()
    }

    /// The names and contents of the backups, which must never change.
    fn backups(&self) -> Vec<(String, Vec<u8>)> {
        names(self.backups.path())
            .into_iter()
            .map(|name| {
                let content = fs::read(self.backups.path().join(&name)).unwrap();
                (name, content)
            })
            .collect()
    }
}

#[tokio::test]
async fn nothing_is_restored_without_a_backup() {
    let test = TestServer::new();
    fs::write(test.backup("notes.txt"), "not a backup").unwrap();

    let ran = test.restore();

    let said = format!("rc-admin: no backup in {}\n", test.backups.path().display());
    assert_eq!((ran.code, ran.stdout.as_str(), ran.stderr), (1, "", said));
    assert!(!test.database().exists());
}

#[tokio::test]
async fn the_newest_backup_replaces_the_database() {
    let test = TestServer::new();
    for name in [
        "filament-20261118T080000Z.db",
        "filament-20261120T080000Z.db",
        "rollcall-20261119T080000Z.db",
    ] {
        let backup = made(&test.backup(name));
        add_user(&backup, &name[9..17]).await;
        // As the backups that rc-admin and the server write are.
        fs::set_permissions(&backup, fs::Permissions::from_mode(0o600)).unwrap();
    }
    add_user(&made(&test.database()), "replaced").await;
    let backups = test.backups();

    let ran = test.restore();

    assert_eq!((ran.code, ran.stderr.as_str()), (0, ""), "{ran:?}");
    assert!(
        ran.stdout
            .starts_with("restored filament-20261120T080000Z.db; removed ")
    );
    assert_eq!(
        texts(&test.database(), "SELECT username FROM user").await,
        ["20261120"]
    );
    assert_eq!(test.backups(), backups);
    // A new file, as the umask makes one, not a copy of the backup's permissions.
    let folder = tempfile::tempdir().unwrap();
    let new = fs::File::create(folder.path().join("new")).unwrap();
    let mode = |file: fs::Metadata| file.permissions().mode() & 0o777;
    let database = fs::metadata(test.database()).unwrap();
    assert_eq!(mode(database), mode(new.metadata().unwrap()));
}

#[tokio::test]
async fn what_was_left_beside_the_old_database_is_deleted() {
    let test = TestServer::new();
    add_user(
        &made(&test.backup("rollcall-20261120T080000Z.db")),
        "restored",
    )
    .await;
    fs::create_dir_all(test.admin.folder.path()).unwrap();
    for suffix in ["-wal", "-shm", "-journal"] {
        let side = format!("{}{suffix}", test.database().display());
        fs::write(side, "left from the database before").unwrap();
    }

    let ran = test.restore();

    assert_eq!(ran.code, 0, "{ran:?}");
    for suffix in ["-wal", "-shm", "-journal"] {
        let side = format!("{}{suffix}", test.database().display());
        assert!(!Path::new(&side).exists(), "{side}");
    }
    assert_eq!(
        texts(&test.database(), "SELECT username FROM user").await,
        ["restored"]
    );
}

const SCRUBBED_SETTINGS: [&str; 11] = [
    "smtp_host",
    "smtp_port",
    "smtp_security",
    "smtp_user",
    "smtp_password",
    "smtp_from",
    "mqtt_url",
    "mqtt_user",
    "mqtt_password",
    "ha_url",
    "ha_token",
];
const KEPT_SETTINGS: [&str; 8] = [
    "firebase_project_id",
    "firebase_app_id",
    "firebase_api_key",
    "firebase_sender_id",
    "firebase_service_account",
    "tz",
    "ha_discovery_prefix",
    "public_url",
];
const KEPT_TABLES: [&str; 5] = ["user", "product", "spool", "event", "print_request"];
const SCANNER_TOKEN: &str = "scanner-token-hash";
const PHONE_TOKEN: &str = "phone-token-hash";

/// What a live server holds: an account, a product with a spool scanned by one device, a second
/// device with no history, a print request, a printer, a machine token, push registrations and
/// settings.
async fn add_live_data(file: &Path) {
    add_user(file, "frank").await;
    let settings: Vec<String> = SCRUBBED_SETTINGS
        .iter()
        .chain(&KEPT_SETTINGS)
        .map(|key| format!("('{key}', 'live {key}', 0, '{NOW}')"))
        .collect();
    let settings = settings.join(", ");
    run_sql(
        file,
        &format!(
            "INSERT INTO product (id, filament_type, color_rgba, display_name, low_stock_threshold,
                                  provisional, created_at, catalog_manual_uuid)
             VALUES (1, 'PLA', '000000FF', 'Black PLA', 0, 0, '{NOW}',
                     '4f0c6c2e-0000-4000-8000-000000000001');
             INSERT INTO spool (id, product_id, created_at) VALUES (1, 1, '{NOW}');
             INSERT INTO device (id, name, token_hash, created_at)
             VALUES ('scanner', 'Kitchen scanner', '{SCANNER_TOKEN}', '{NOW}'),
                    ('phone', 'Phone', '{PHONE_TOKEN}', '{NOW}');
             INSERT INTO event (id, spool_id, type, source, device_id, occurred_at, recorded_at,
                                flagged)
             VALUES ('e1', 1, 'received', 'scanner', 'scanner', '{NOW}', '{NOW}', 0);
             INSERT INTO print_request (requester_id, title, notes, quantity, priority, status,
                                        created_at, updated_at)
             VALUES (1, 'Hook', '', 1, 'normal', 'submitted', '{NOW}', '{NOW}');
             INSERT INTO printer (id, name, serial, host, access_code)
             VALUES (1, 'P1S', '01P00A000000001', '192.168.1.50', 'sealed');
             INSERT INTO printer_slot (printer_id, ams_index, tray_index, spool_id, updated_at)
             VALUES (1, 0, 0, 1, '{NOW}');
             INSERT INTO machine_token (name, role, token_hash, created_at)
             VALUES ('Home Assistant', 'viewer', 'machine-token-hash', '{NOW}');
             INSERT INTO push_endpoint (device_id, route, endpoint, registered_at, failures)
             VALUES ('scanner', 'fcm', 'fcm-token', '{NOW}', 0),
                    ('phone', 'web_push', 'https://push.example', '{NOW}', 0);
             INSERT INTO setting (key, value, secret, updated_at) VALUES {settings}"
        ),
    )
    .await;
}

/// Every row of a table, each as one text.
async fn table(file: &Path, table: &str) -> Vec<String> {
    let mut database = open(file).await;
    let rows: Vec<SqliteRow> = sqlx::query(AssertSqlSafe(format!(
        "SELECT * FROM \"{table}\" ORDER BY 1"
    )))
    .fetch_all(&mut database)
    .await
    .unwrap();
    database.close().await.unwrap();
    rows.iter()
        .map(|row| {
            let values: Vec<String> = (0..row.len())
                .map(|column| {
                    let value: Option<String> = row.try_get_unchecked(column).unwrap_or(None);
                    value.unwrap_or("NULL".to_owned())
                })
                .collect();
            values.join("|")
        })
        .collect()
}

async fn setting_keys(file: &Path) -> Vec<String> {
    texts(file, "SELECT key FROM setting ORDER BY key").await
}

fn sorted(keys: &[&str]) -> Vec<String> {
    let mut keys: Vec<String> = keys.iter().map(|&key| key.to_owned()).collect();
    keys.sort();
    keys
}

const REMOVED_ALL: &str = "removed 11 settings, 1 printer, 1 machine token, 2 push \
                           registrations; 1 device deleted, 1 revoked\n";

#[tokio::test]
async fn what_could_reach_the_household_is_removed_and_the_rest_kept() {
    let test = TestServer::new();
    let live = made(&test.backup("filament-20261120T080000Z.db"));
    add_live_data(&live).await;

    let ran = test.restore();

    let said = format!("restored filament-20261120T080000Z.db; {REMOVED_ALL}");
    assert_eq!((ran.code, ran.stdout, ran.stderr), (0, said, String::new()));
    let database = test.database();
    assert_eq!(setting_keys(&database).await, sorted(&KEPT_SETTINGS));
    for name in ["printer", "printer_slot", "machine_token", "push_endpoint"] {
        assert!(table(&database, name).await.is_empty(), "{name}");
    }
    for name in KEPT_TABLES {
        assert_eq!(
            table(&database, name).await,
            table(&live, name).await,
            "{name}"
        );
    }
    let kept = format!(
        "SELECT key || '|' || value || '|' || updated_at FROM setting WHERE key IN ('{}')
         ORDER BY key",
        KEPT_SETTINGS.join("', '")
    );
    assert_eq!(texts(&database, &kept).await, texts(&live, &kept).await);
}

#[tokio::test]
async fn devices_with_no_history_are_deleted_and_the_rest_revoked() {
    let test = TestServer::new();
    add_live_data(&made(&test.backup("filament-20261120T080000Z.db"))).await;

    test.restore();

    let devices = "SELECT id || ' ' || (revoked_at IS NOT NULL) || ' ' || token_hash FROM device";
    let [device] = <[String; 1]>::try_from(texts(&test.database(), devices).await).unwrap();
    let (start, token_hash) = device.rsplit_once(' ').unwrap();
    assert_eq!(start, "scanner 1");
    assert!(![SCANNER_TOKEN, PHONE_TOKEN].contains(&token_hash));
    assert!(Regex::new("^[0-9a-f]{64}$").unwrap().is_match(token_hash));
}

#[tokio::test]
async fn a_backup_of_an_earlier_release_is_scrubbed_and_not_brought_up_to_date() {
    let test = TestServer::new();
    let live = from_sql(&test.backup("filament-20261120T080000Z.db"), &[EARLIER]).await;
    add_live_data(&live).await;

    let ran = test.restore();

    let said = format!("restored filament-20261120T080000Z.db; {REMOVED_ALL}");
    assert_eq!((ran.code, ran.stdout, ran.stderr), (0, said, String::new()));
    let database = test.database();
    let revision = "SELECT version_num FROM alembic_version";
    assert_eq!(texts(&database, revision).await, [EARLIER_REVISION]);
    let sqlx = "SELECT count(*) FROM sqlite_master WHERE name = '_sqlx_migrations'";
    assert_eq!(texts(&database, sqlx).await, ["0"]);
    assert_eq!(setting_keys(&database).await, sorted(&KEPT_SETTINGS));
    for name in KEPT_TABLES {
        assert_eq!(
            table(&database, name).await,
            table(&live, name).await,
            "{name}"
        );
    }
}

#[tokio::test]
async fn tables_that_an_old_release_lacks_are_left_out() {
    let test = TestServer::new();
    let live = from_sql(
        &test.backup("filament-20261106T080000Z.db"),
        &[FIRST_WITH_USERS],
    )
    .await;
    run_sql(
        &live,
        &format!(
            "INSERT INTO device (id, name, token_hash, created_at)
             VALUES ('scanner', 'S', 'h', '{NOW}')"
        ),
    )
    .await;

    let ran = test.restore();

    let said = "restored filament-20261106T080000Z.db; removed 0 settings, 0 printers, 0 machine \
                tokens, 0 push registrations; 1 device deleted, 0 revoked\n";
    assert_eq!(
        (ran.code, ran.stdout.as_str(), ran.stderr.as_str()),
        (0, said, "")
    );
    let revision = "SELECT version_num FROM alembic_version";
    assert_eq!(
        texts(&test.database(), revision).await,
        [FIRST_WITH_USERS_REVISION]
    );
    assert!(table(&test.database(), "device").await.is_empty());
}

#[tokio::test]
async fn a_database_that_is_not_a_file_is_refused() {
    let test = TestServer::new();
    made(&test.backup("filament-20261120T080000Z.db"));
    let backups = test.backups.path().to_str().unwrap();

    let ran = Tool::new("rc-admin", test.admin.folder.path())
        .arguments(&["restore", "--for-test", backups])
        .set("DATABASE_URL", "sqlite://")
        .run();

    let said = "rc-admin: DATABASE_URL must be a SQLite file\n";
    assert_eq!(
        (ran.code, ran.stdout.as_str(), ran.stderr.as_str()),
        (1, "", said)
    );
}

/// The server that starts on the restored database serves it.
async fn served(test: TestServer) -> Server {
    let server = Server::start_in(test.admin.folder, &[]);
    let spools = send(server.get("/api/v1/spools").bearer_auth(ADMIN_TOKEN)).await;
    assert_eq!(spools.status, 200, "{}", spools.text);
    server
}

#[tokio::test]
async fn a_backup_taken_by_release_1_4_0_is_restored_and_served() {
    let test = TestServer::new();
    from_sql(
        &test.backup("rollcall-20261231T070000Z.db"),
        &[EMPTY_1_4_0, FILLED_1_4_0],
    )
    .await;

    let ran = test.restore();

    let said = "restored rollcall-20261231T070000Z.db; removed 2 settings, 0 printers, 0 machine \
                tokens, 0 push registrations; 0 devices deleted, 0 revoked\n";
    assert_eq!(
        (ran.code, ran.stdout.as_str(), ran.stderr.as_str()),
        (0, said, "")
    );
    let server = served(test).await;
    let spools = send(server.get("/api/v1/spools").bearer_auth(ADMIN_TOKEN)).await;
    assert_eq!(spools.json()["total"], 2);
}

#[tokio::test]
async fn a_backup_taken_now_is_restored_and_served() {
    let live = with_a_database().await;
    add_user(&live.database(), "frank").await;
    let test = TestServer::new();
    let backups = test.backups.path().to_str().unwrap();
    let ran = live.tool(&["backup"]).set("BACKUP_DIR", backups).run();
    written(&ran, backups);

    let ran = test.restore();

    assert_eq!((ran.code, ran.stderr.as_str()), (0, ""), "{ran:?}");
    for name in KEPT_TABLES {
        let restored = table(&test.database(), name).await;
        assert_eq!(restored, table(&live.database(), name).await, "{name}");
    }
    let server = served(test).await;
    let spools = send(server.get("/api/v1/spools").bearer_auth(ADMIN_TOKEN)).await;
    assert_eq!(spools.json()["total"], 3);
}

// --- Reading the model files again ------------------------------------------------------------

#[tokio::test]
async fn every_stored_3mf_is_read_again_from_the_command_line() {
    let desk = Desk::new().await;
    let request = async |name: &str, file: Vec<u8>| {
        let upload = desk.uploaded(name, file).await;
        let id = desk.submitted_with(&upload).await["id"].as_i64().unwrap();
        desk.sql(format!(
            "UPDATE print_request SET model_details = NULL WHERE id = {id}"
        ))
        .await;
        id
    };
    let path = async |id: i64| {
        let name = format!("SELECT file_stored_name FROM print_request WHERE id = {id}");
        desk.files()
            .join(desk.shelf.server.value(&name).await.unwrap())
    };
    let sliced = request("a.3mf", real("sliced-single-plate.gcode.3mf")).await;
    request("b.3mf", real("orca-sliced.gcode.3mf")).await;
    request("c.3mf", real("project.3mf")).await;
    let broken = request("d.3mf", real("project.3mf")).await;
    fs::write(path(broken).await, "not a zip any more").unwrap();
    let missing = request("e.3mf", real("project.3mf")).await;
    fs::remove_file(path(missing).await).unwrap();
    request("f.stl", ASCII_STL.to_vec()).await;
    let admin = Admin::of(&desk.shelf.server);

    let ran = admin.run(&["reparse-model-files"]);

    let said = "model files read 2, partly read 1, unreadable 1, missing 1\n";
    assert_eq!(
        (ran.code, ran.stdout.as_str(), ran.stderr.as_str()),
        (0, said, "")
    );
    let details = desk.seen(&desk.rita, sliced).await["model_details"].clone();
    let numbers: Vec<i64> = details["model_filaments"]
        .as_array()
        .unwrap()
        .iter()
        .map(|filament| filament["number"].as_i64().unwrap())
        .collect();
    assert_eq!(numbers, [1, 2]);
    assert_eq!(details["sliced"], true);
}

// --- The command line -------------------------------------------------------------------------

#[test]
fn help_and_mistakes_in_the_options_are_shown_as_before() {
    let admin = Admin::new();
    let mut output = String::new();
    for arguments in [
        &[] as &[&str],
        &["-h"],
        &["--help"],
        &["create-user", "-h"],
        &["reset-password", "--help"],
        &["backup", "-h"],
        &["restore", "-h"],
        &["reparse-model-files", "-h"],
        &["what"],
        &["--what", "backup"],
        &["backup", "x"],
        &["create-user"],
        &["create-user", "a", "--role", "owner"],
        &["create-user", "a", "--role"],
        &["create-user", "a", "b"],
        &["create-user", "a", "--r"],
        &["create-user", "a", "--requester=yes"],
        &["reset-password"],
        &["restore"],
        &["restore", "x"],
        &["restore", "--for-test"],
        &["restore", "--for-test=1", "x"],
        &["restore", "x", "y", "--for-test"],
    ] {
        let ran = admin.run(arguments);
        output += &format!("$ rc-admin {}\n{}\n", arguments.join(" "), ran.summary());
    }
    assert_snapshot!(output);
    // None of them did anything.
    assert_eq!(names(admin.folder.path()), Vec::<String>::new());
}

#[test]
fn dashes_spaces_and_help_with_a_value_are_read_as_before() {
    let admin = Admin::new();
    let mut output = String::new();
    for arguments in [
        &["--"] as &[&str],
        &["backup", "--"],
        &["reparse-model-files", "--"],
        &["backup", "--", "--"],
        &["backup", "--", "x"],
        &["create-user", "--"],
        &["create-user", "--", "a", "b"],
        &["create-user", "a", "--", "b"],
        &["create-user", "a", "--requester", "--"],
        &["create-user", "a", "--role", "--", "viewer"],
        &["create-user", "--role b", "a"],
        &["create-user", "--r=a b"],
        &["create-user", "--ro=a b"],
        &["create-user", "--he=a b"],
        &["restore", "--", "x", "--for-test"],
        &["restore", "x", "--", "--for-test"],
        &["restore", "--for-test", "x", "--", "y"],
        &["backup", "--a b"],
        &["--a b", "backup"],
        &["-h=1"],
        &["--help=1"],
        &["--he=1"],
        &["-hx"],
        &["create-user", "a", "-h=1"],
        &["create-user", "a", "-h="],
        &["create-user", "a", "--help=1"],
        &["create-user", "a", "--he=1"],
        &["create-user", "a", "-h-x"],
        &["create-user", "-hx"],
        &["create-user", "-h x"],
        &["create-user", "-h", "--", "x"],
        &["create-user", "-h", "--r"],
        &["create-user", "--role", "owner", "--r"],
        &["create-user", "a", "--", "--r"],
    ] {
        let ran = admin.run(arguments);
        output += &format!("$ rc-admin {arguments:?}\n{}\n", ran.summary());
    }
    assert_snapshot!(output);
    // None of them did anything.
    assert_eq!(names(admin.folder.path()), Vec::<String>::new());
}

#[tokio::test]
async fn a_value_with_a_space_or_after_dashes_reaches_the_command() {
    let admin = Admin::new();

    let made = admin.with_password(&["create-user", "--", "--frank"]);
    let spaced = admin.with_password(&["create-user", "--a b"]);
    let dashes_after = admin.with_password(&["create-user", "eddie", "--"]);
    let reset = admin.at_terminal(&["reset-password", "--a b"]).ran();
    let restore = admin.run(&["restore", "--for-test", "--a b"]);
    let backup = admin.run(&["--", "backup"]);

    let rule = "rc-admin: usernames are 3 to 32 characters: letters, digits, '.', '_' or '-', \
                starting with a letter or digit\n";
    assert_eq!(made, (1, asked_twice(rule)));
    assert_eq!(spaced, (1, asked_twice(rule)));
    assert_eq!(dashes_after, (0, asked_twice("created eddie (admin)\n")));
    assert_eq!(reset, (1, "rc-admin: no user named '--a b'\n".to_owned()));
    let said = "rc-admin: no backup in --a b\n";
    assert_eq!(
        (restore.code, restore.stderr.as_str()),
        (1, said),
        "{restore:?}"
    );
    let said = "rc-admin: set BACKUP_DIR, and use a database file that exists\n";
    assert_eq!(
        (backup.code, backup.stderr.as_str()),
        (1, said),
        "{backup:?}"
    );
    assert_eq!(admin.users().await, ["eddie admin 0"]);
}
