//! A server to test from outside: the real program, on a database of its own,
//! seeded with SQL and called over HTTP.
//!
//! ```ignore
//! let server = Server::start();
//! server.sql(include_str!("seeds/stock.sql")).await;
//! let viewer = server.machine_token("viewer").await;
//!
//! let answer = send(server.get("/api/v1/spools").bearer_auth(viewer)).await;
//!
//! assert_eq!(answer.status, 200);
//! ```
//!
//! Everything stops and is deleted when `server` goes out of scope, also when the test fails.
//! Each test has its own server, so tests can run at the same time.

use std::fs;

use nix::sys::signal::Signal;
use reqwest::{Client, Method, RequestBuilder};
use sqlx::sqlite::{SqliteConnectOptions, SqliteConnection, SqliteRow};
use sqlx::{AssertSqlSafe, Connection};
use tempfile::TempDir;

use super::program::{DATABASE, Program};

/// A port that is free.
pub const ANY_PORT: [&str; 2] = ["--listen", "127.0.0.1:0"];

pub struct Server {
    pub program: Program,
    client: Client,
}

/// Where a server runs. It makes its own database there when it starts.
fn new_folder(settings_file: &str) -> TempDir {
    let folder = tempfile::tempdir().unwrap();
    if !settings_file.is_empty() {
        fs::write(folder.path().join(".env"), settings_file).unwrap();
    }
    folder
}

impl Server {
    /// A server with default settings and a new database.
    pub fn start() -> Self {
        Self::start_with(&[])
    }

    /// A server with some of the settings in docs/configuration.md.
    pub fn start_with(settings: &[(&str, &str)]) -> Self {
        Self::start_with_file("", settings)
    }

    /// A server that also finds settings in a `.env` file in the folder it runs in.
    pub fn start_with_file(file: &str, settings: &[(&str, &str)]) -> Self {
        Self::start_in(new_folder(file), settings)
    }

    /// A server in a folder that may already hold a database.
    pub fn start_in(folder: TempDir, settings: &[(&str, &str)]) -> Self {
        let program = Program::start_in(folder, &ANY_PORT, settings);
        program.wait_until_ready();
        Self {
            program,
            client: Client::new(),
        }
    }

    /// Stop, and start another server on the same database, with these settings.
    pub fn start_again(mut self, settings: &[(&str, &str)]) -> Self {
        self.program.signal(Signal::SIGTERM);
        self.program.wait_for_exit();
        let folder = new_folder("");
        for file in [DATABASE, "settings.key"] {
            let old = self.program.folder.path().join(file);
            if old.exists() {
                fs::copy(old, folder.path().join(file)).unwrap();
            }
        }
        Self::start_in(folder, settings)
    }

    pub fn get(&self, path: &str) -> RequestBuilder {
        self.request(Method::GET, path)
    }

    pub fn request(&self, method: Method, path: &str) -> RequestBuilder {
        let url = format!("http://{}{path}", self.program.address());
        self.client.request(method, url)
    }

    /// Run SQL statements on the server's database, while the server is using it.
    pub async fn sql(&self, statements: &str) {
        let mut database = self.database().await;
        sqlx::raw_sql(AssertSqlSafe(statements))
            .execute(&mut database)
            .await
            .unwrap();
        database.close().await.unwrap();
    }

    /// The first column of the one row that `query` gives, as text. None for a NULL.
    pub async fn value(&self, query: &str) -> Option<String> {
        let mut database = self.database().await;
        let row: SqliteRow = sqlx::query(AssertSqlSafe(query))
            .fetch_one(&mut database)
            .await
            .unwrap();
        database.close().await.unwrap();
        // Unchecked: a count is a number, and SQLite gives it as text when asked.
        sqlx::Row::try_get_unchecked(&row, 0).unwrap()
    }

    /// The one number that `query` gives.
    pub async fn count(&self, query: &str) -> i64 {
        self.value(query).await.unwrap().parse().unwrap()
    }

    pub async fn database(&self) -> SqliteConnection {
        let options = SqliteConnectOptions::new()
            .filename(self.program.folder.path().join(DATABASE))
            .foreign_keys(true);
        SqliteConnection::connect_with(&options).await.unwrap()
    }
}
