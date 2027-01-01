//! What is saved in the app, for the tools that read the server's database without the server.

use std::process::Command;

use aes_gcm::aead::{Aead, KeyInit, Payload};
use aes_gcm::{Aes256Gcm, Nonce};
use base64::Engine;
use base64::prelude::BASE64_STANDARD;
use sqlx::sqlite::{SqliteConnectOptions, SqliteConnection};
use sqlx::{AssertSqlSafe, Connection};
use tempfile::TempDir;

use super::program::DATABASE;
use super::tool::Tool;

const KEY: [u8; 32] = [7; 32];

/// The value of SETTINGS_KEY, or what the `settings.key` file holds.
pub fn settings_key() -> String {
    BASE64_STANDARD.encode(KEY)
}

/// A secret sealed with that key, as the server saves it.
pub fn seal(purpose: &str, secret: &str) -> String {
    let nonce = [9; 12];
    let payload = Payload {
        msg: secret.as_bytes(),
        aad: purpose.as_bytes(),
    };
    let cipher = Aes256Gcm::new(&KEY.into());
    let sealed = cipher.encrypt(&Nonce::from(nonce), payload).unwrap();
    format!("v1:{}", BASE64_STANDARD.encode([&nonce, &*sealed].concat()))
}

/// A database that the server made, in a folder of its own. The server isn't running.
pub struct SavedDatabase {
    pub folder: TempDir,
    url: String,
}

impl SavedDatabase {
    pub fn new() -> Self {
        let folder = tempfile::tempdir().unwrap();
        let url = format!("sqlite:///{}", folder.path().join(DATABASE).display());
        let made = Command::new(env!("CARGO_BIN_EXE_rollcall"))
            .arg("--migrate-only")
            .current_dir(folder.path())
            .env("DATABASE_URL", &url)
            .status();
        assert!(made.unwrap().success());
        Self { folder, url }
    }

    pub async fn sql(&self, statements: &str) {
        let options = SqliteConnectOptions::new().filename(self.folder.path().join(DATABASE));
        let mut database = SqliteConnection::connect_with(&options).await.unwrap();
        sqlx::raw_sql(AssertSqlSafe(statements))
            .execute(&mut database)
            .await
            .unwrap();
        database.close().await.unwrap();
    }

    /// Save a secret setting, sealed.
    pub async fn save_secret(&self, key: &str, value: &str) {
        let sealed = if value.is_empty() {
            String::new()
        } else {
            seal(key, value)
        };
        self.sql(&format!(
            "INSERT OR REPLACE INTO setting (key, value, secret, updated_at)
             VALUES ('{key}', '{sealed}', 1, '2026-11-01 08:00:00.000000')"
        ))
        .await;
    }

    pub async fn save_printer(&self, id: i64, name: &str, port: u16, access_code: &str) {
        let sealed = seal(&format!("printer:{id}:access_code"), access_code);
        self.sql(&format!(
            "INSERT INTO printer (id, name, serial, host, port, access_code)
             VALUES ({id}, '{name}', 'SAVED{id}', '127.0.0.1', {port}, '{sealed}')"
        ))
        .await;
    }

    /// A tool that reads this database.
    pub fn tool(&self, name: &str) -> Tool {
        Tool::new(name, self.folder.path()).set("DATABASE_URL", &self.url)
    }
}
