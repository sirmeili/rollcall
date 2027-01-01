//! Who calls the server: tokens and sessions, put in the database as the server stores them,
//! with only a hash of the secret. Each function returns the secret a client sends.

use reqwest::{Method, RequestBuilder};
use serde_json::json;
use sha2::{Digest, Sha256};

use super::answer::{Answer, send};
use super::server::Server;

/// The password of every user that `Server::user` makes.
pub const PASSWORD: &str = "correct horse battery";
/// That password as release 1.4.0 stored it, made with its Python code.
pub const PASSWORD_HASH: &str = "$argon2id$v=19$m=65536,t=3,p=4$DDtO3sqmXLDjr48Tax6NRA$ytz9qzFn2kzPGe54FC2uaELEISXLPcQZm5w8UtkPqUo";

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

/// Signing in, and writing as a browser does.
impl Server {
    /// A user who can sign in with `PASSWORD`. Returns their ID.
    pub async fn user(&self, name: &str, role: &str) -> i64 {
        self.sql(&new_user(name, role)).await;
        self.count(&format!("SELECT id FROM user WHERE username = '{name}'"))
            .await
    }

    /// A user signed in through the sign-in form. Returns their session.
    pub async fn signed_in(&self, name: &str, role: &str) -> String {
        self.user(name, role).await;
        session_in(&self.sign_in(name, PASSWORD).await)
    }

    pub async fn sign_in(&self, name: &str, password: &str) -> Answer {
        let body = json!({"username": name, "password": password});
        let request = self.request(Method::POST, "/api/v1/auth/login");
        send(request.header(WRITES.0, WRITES.1).json(&body)).await
    }

    /// A request that changes something, from the web app with this session.
    pub fn write(&self, method: Method, path: &str, session: &str) -> RequestBuilder {
        let request = self.request(method, path).header("Cookie", cookie(session));
        request.header(WRITES.0, WRITES.1)
    }

    /// Who the server says the session's user is.
    pub async fn me(&self, session: &str) -> Answer {
        send(
            self.get("/api/v1/auth/me")
                .header("Cookie", cookie(session)),
        )
        .await
    }
}

/// SQL that adds a user who can sign in with `PASSWORD`.
pub fn new_user(name: &str, role: &str) -> String {
    format!(
        "INSERT INTO user (username, password_hash, role, password_changed_at, created_at)
         VALUES ('{name}', '{PASSWORD_HASH}', '{role}', {now}, {now})",
        now = time_from_now("+0 days"),
    )
}

/// The header that the web app sends with every write.
pub const WRITES: (&str, &str) = ("X-Requested-With", "rollcall");

/// The new session in an answer's `Set-Cookie` header.
pub fn session_in(answer: &Answer) -> String {
    let header = answer.header("set-cookie").expect(&answer.text);
    let (cookie, _) = header.split_once(';').unwrap();
    cookie.strip_prefix("rc_session=").unwrap().to_owned()
}

/// SQL for a time such as `-6 minutes` from now, written as the server writes times.
pub fn time_from_now(offset: &str) -> String {
    format!("strftime('%Y-%m-%d %H:%M:%f000', 'now', '{offset}')")
}
