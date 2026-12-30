//! Who calls the server: tokens and sessions, put in the database as the server stores them,
//! with only a hash of the secret. Each function returns the secret a client sends.

use sha2::{Digest, Sha256};

use super::server::Server;

/// The SHA-256 hash that is stored in place of a token.
pub fn hash(token: &str) -> String {
    Sha256::digest(token.as_bytes())
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect()
}

/// The header with a browser's session cookie.
pub fn cookie(session: &str) -> String {
    format!("rc_session={session}")
}

impl Server {
    /// A machine token with `role`: viewer, editor or admin.
    pub async fn machine_token(&self, role: &str) -> String {
        let token = format!("rcm_{role}-token");
        self.store_machine_token(&token, role).await;
        token
    }

    pub async fn store_machine_token(&self, token: &str, role: &str) {
        let hash = hash(token);
        self.sql(&format!(
            "INSERT INTO machine_token (name, role, token_hash, created_at)
             VALUES ('{token}', '{role}', '{hash}', '2026-11-01 08:00:00.000000')"
        ))
        .await;
    }

    /// A scanner that belongs to no one.
    pub async fn store_device_token(&self, token: &str) {
        let hash = hash(token);
        self.sql(&format!(
            "INSERT INTO device (id, name, token_hash, created_at)
             VALUES ('{token}', 'Shelf', '{hash}', '2026-11-01 08:00:00.000000')"
        ))
        .await;
    }

    /// A user named after their role, signed in. The session started and was last seen now, and
    /// ends in 30 days.
    pub async fn session(&self, role: &str) -> String {
        let token = format!("{role}-session");
        let hash = hash(&token);
        self.sql(&format!(
            "INSERT INTO user (username, password_hash, role, password_changed_at, created_at)
             VALUES ('{role}', 'none', '{role}', {now}, {now});
             INSERT INTO session (token_hash, user_id, created_at, last_seen_at, expires_at)
             SELECT '{hash}', id, {now}, {now}, {end} FROM user WHERE username = '{role}'",
            now = time_from_now("+0 days"),
            end = time_from_now("+30 days"),
        ))
        .await;
        token
    }
}

/// SQL for a time such as `-6 minutes` from now, written as the server writes times.
pub fn time_from_now(offset: &str) -> String {
    format!("strftime('%Y-%m-%d %H:%M:%f000', 'now', '{offset}')")
}
