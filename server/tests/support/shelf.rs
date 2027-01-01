//! A server with a scanner, and with people who change what is on the shelf.
//!
//! ```ignore
//! let shelf = Shelf::new().await;
//!
//! let scanned = shelf.scan(&SyntheticTag::default(), "received").await;
//!
//! assert_eq!(shelf.spool(&scanned["spool"]["id"]).await["state"], "sealed");
//! ```

use std::sync::atomic::{AtomicU32, Ordering};

use reqwest::Method;
use rollcall::decoder::{SyntheticTag, to_hex};
use serde_json::{Value, json};

use super::answer::{Answer, send};
use super::callers::hash;
use super::fake_catalog::FakeCatalog;
use super::server::Server;

pub const SCANS: &str = "/api/v1/scans";
pub const SPOOLS: &str = "/api/v1/spools";
pub const PRODUCTS: &str = "/api/v1/products";
pub const REVIEW: &str = "/api/v1/review";
pub const CATALOG_SYNC: &str = "/api/v1/catalog/sync";

pub struct Shelf {
    pub server: Server,
    /// The token of the scanner `scanner-1`, which belongs to no one.
    pub scanner: String,
    /// The sessions of the users `editor` and `admin`.
    pub editor: String,
    pub admin: String,
}

impl Shelf {
    pub async fn new() -> Self {
        Self::on(Server::start()).await
    }

    /// With the catalog in seeds/catalog.sql.
    pub async fn with_catalog() -> Self {
        let shelf = Self::new().await;
        let catalog = include_str!("../seeds/catalog.sql");
        shelf.server.sql(catalog).await;
        shelf
    }

    /// Without a catalog yet: `refresh` downloads what the fake serves.
    pub async fn with_fake_catalog() -> (FakeCatalog, Self) {
        let catalog = FakeCatalog::start();
        let server = Server::start_with(&catalog.settings());
        (catalog, Self::on(server).await)
    }

    pub async fn on(server: Server) -> Self {
        let editor = server.session("editor").await;
        let admin = server.session("admin").await;
        let shelf = Self {
            server,
            scanner: "rcd_scanner-1".to_owned(),
            editor,
            admin,
        };
        shelf.add_device("scanner-1", None).await;
        shelf
    }

    /// A scanner, or with a username that user's phone. Its token is `rcd_` and its ID.
    pub async fn add_device(&self, id: &str, owner: Option<&str>) -> String {
        let token = format!("rcd_{id}");
        let (hash, owner) = (hash(&token), owner.unwrap_or_default());
        self.server
            .sql(&format!(
                "INSERT INTO device (id, name, token_hash, created_at, user_id)
                 VALUES ('{id}', 'Shelf', '{hash}', '2026-11-01 08:00:00.000000',
                         (SELECT id FROM user WHERE username = '{owner}'))"
            ))
            .await;
        token
    }

    // --- Scanning ------------------------------------------------------------------------------

    /// What the scanner is told about its scan.
    pub async fn scan(&self, tag: &SyntheticTag, action: &str) -> Value {
        self.scan_with(tag, action, json!({})).await
    }

    /// The same, with some of the fields given.
    pub async fn scan_with(&self, tag: &SyntheticTag, action: &str, fields: Value) -> Value {
        let body = scan_body(tag, action, fields);
        let answer = self.post_scan(&self.scanner, &body).await;
        assert_eq!(answer.status, 200, "{}", answer.text);
        answer.json()
    }

    pub async fn post_scan(&self, token: &str, body: &Value) -> Answer {
        let request = self.server.request(Method::POST, SCANS);
        send(request.bearer_auth(token).json(body)).await
    }

    // --- Changing things in the web app --------------------------------------------------------

    pub async fn by(&self, session: &str, method: Method, path: &str, body: Value) -> Answer {
        send(self.server.write(method, path, session).json(&body)).await
    }

    pub async fn post(&self, path: &str, body: Value) -> Answer {
        self.by(&self.editor, Method::POST, path, body).await
    }

    pub async fn patch(&self, path: &str, body: Value) -> Answer {
        self.by(&self.editor, Method::PATCH, path, body).await
    }

    pub async fn put(&self, path: &str, body: Value) -> Answer {
        self.by(&self.editor, Method::PUT, path, body).await
    }

    /// Undo an event, by its ID in an answer.
    pub async fn undo(&self, event: &Value) -> Answer {
        self.post(&undo_path(event), json!({})).await
    }

    /// Refresh now, on the Settings page. Returns the new status.
    pub async fn refresh(&self) -> Value {
        let answer = self.by(&self.admin, Method::POST, CATALOG_SYNC, json!({}));
        let answer = answer.await;
        assert_eq!(answer.status, 200, "{}", answer.text);
        answer.json()
    }

    /// A product made by hand. Returns its ID.
    pub async fn product_made(&self, name: &str, filament_type: &str, color: &str) -> i64 {
        let body = json!({
            "display_name": name, "filament_type": filament_type, "color_rgba": color,
        });
        id_of(&done(self.post(PRODUCTS, body).await))
    }

    /// A spool of a product, added by hand. Returns its ID.
    pub async fn spool_added(&self, product: i64) -> i64 {
        id_of(&done(
            self.post(SPOOLS, json!({"product_id": product})).await,
        ))
    }

    // --- Reading -------------------------------------------------------------------------------

    pub async fn read(&self, path: &str) -> Value {
        let cookie = super::callers::cookie(&self.editor);
        let answer = send(self.server.get(path).header("Cookie", cookie)).await;
        assert_eq!(answer.status, 200, "{path}: {}", answer.text);
        answer.json()
    }

    pub async fn spool(&self, id: impl std::fmt::Display) -> Value {
        self.read(&format!("{SPOOLS}/{id}")).await
    }

    /// The product as the inventory shows it, with its spools and what is on order.
    pub async fn product(&self, id: impl std::fmt::Display) -> Value {
        self.read(&format!("{PRODUCTS}/{id}")).await
    }

    pub async fn review(&self, kind: &str) -> Vec<Value> {
        let review = self.read(REVIEW).await;
        review[kind].as_array().unwrap().clone()
    }

    /// The rows of these tables, as they are stored: each value as SQL, a row on a line. What
    /// differs on every run is replaced: an event's ID by a number, and a time after November
    /// 2026, when the tests' own stories play, by `<now>`.
    pub async fn stored(&self, tables: &[&str]) -> String {
        let mut text = String::new();
        for table in tables {
            let columns = self
                .server
                .value(&format!(
                    "SELECT group_concat('quote(' || name || ')', ' || '', '' || ')
                     FROM pragma_table_info('{table}')"
                ))
                .await
                .unwrap();
            let rows = self
                .server
                .value(&format!(
                    "SELECT group_concat(line, char(10)) FROM
                     (SELECT {columns} AS line FROM {table} ORDER BY rowid)"
                ))
                .await;
            text += &format!("{table}\n{}\n", rows.unwrap_or_default());
        }
        without_what_differs(&text)
    }
}

/// The body of a scan, with a new event ID. `fields` are added to it, or replace its own.
pub fn scan_body(tag: &SyntheticTag, action: &str, fields: Value) -> Value {
    static SCANNED: AtomicU32 = AtomicU32::new(1);
    let number = SCANNED.fetch_add(1, Ordering::Relaxed);
    let mut body = json!({
        "event_id": format!("20000000-0000-4000-8000-{number:012x}"),
        "device_id": "scanner-1",
        "action": action,
        "tag_uid": to_hex(&tag.tag_uid),
        "blocks": tag.data_blocks().unwrap(),
        "read_ok": true,
        "fw_version": "0.1.0",
    });
    let Value::Object(fields) = fields else {
        panic!("{fields} isn't an object");
    };
    body.as_object_mut().unwrap().extend(fields);
    body
}

/// A roll of PLA Basic in this color whose tag is the same on every run.
pub fn same_tag(number: u8, color: &str) -> SyntheticTag {
    SyntheticTag {
        tag_uid: [0xA0, 0xB1, 0xC2, number],
        tray_uid: [number; 16],
        color_rgba: color.to_owned(),
        filler: [0; 384],
        ..SyntheticTag::default()
    }
}

pub fn undo_path(event: &Value) -> String {
    format!("/api/v1/events/{}/revert", event.as_str().unwrap())
}

/// The body of an answer to something that was done.
pub fn done(answer: Answer) -> Value {
    assert!(
        (200..300).contains(&answer.status),
        "{} {}",
        answer.status,
        answer.text
    );
    if answer.text.is_empty() {
        Value::Null
    } else {
        answer.json()
    }
}

pub fn id_of(body: &Value) -> i64 {
    body["id"].as_i64().unwrap()
}

/// The status and body of a refusal.
pub fn refused(answer: &Answer) -> (u16, String) {
    let detail = answer.json()["detail"].clone();
    let detail = detail.as_str().map_or(detail.to_string(), str::to_owned);
    (answer.status, detail)
}

fn without_what_differs(text: &str) -> String {
    let is_id = |word: &str| {
        let digits = word.replace('-', "");
        digits.len() == 32
            && digits
                .bytes()
                .all(|c| matches!(c, b'0'..=b'9' | b'a'..=b'f'))
            // A tray's ID has only digits too, all the same.
            && digits.as_bytes()[12] == b'4'
    };
    let mut ids: Vec<String> = Vec::new();
    let mut result = String::new();
    let mut word = String::new();
    let mut finish = |word: &mut String, result: &mut String| {
        if is_id(word) {
            let id = word.replace('-', "");
            let known = ids.iter().position(|known| *known == id);
            let number = known.unwrap_or_else(|| {
                ids.push(id);
                ids.len() - 1
            });
            let dashes = if word.contains('-') { "-" } else { "" };
            result.push_str(&format!("<id{dashes} {number}>"));
        } else {
            result.push_str(word);
        }
        word.clear();
    };
    for c in text.chars() {
        if c.is_ascii_alphanumeric() || c == '-' {
            word.push(c);
        } else {
            finish(&mut word, &mut result);
            result.push(c);
        }
    }
    finish(&mut word, &mut result);
    let mut text = String::new();
    let mut parts = result.split('\'').peekable();
    while let Some(part) = parts.next() {
        let is_time = part.len() == 26 && part.as_bytes()[10] == b' ';
        if is_time && part > "2026-12-01" {
            text.push_str("<now>");
        } else {
            text.push_str(part);
        }
        if parts.peek().is_some() {
            text.push('\'');
        }
    }
    text
}

/// What was asked and what the answer was, for a snapshot. A time after November 2026 is
/// replaced, as in [`Shelf::stored`].
pub fn told(asked: impl std::fmt::Display, answer: &Answer) -> String {
    let asked = asked.to_string();
    let asked = if asked.len() > 300 { "(long)" } else { &asked };
    let body = without_what_differs_in_json(&answer.text);
    format!("{asked}\n{} {body}\n\n", answer.status)
}

fn without_what_differs_in_json(text: &str) -> String {
    let parts = text.split('"').map(|part| {
        let is_time = part.len() >= 20 && part.as_bytes()[10] == b'T' && part.ends_with('Z');
        if is_time && part > "2026-12-01" {
            "<now>"
        } else {
            part
        }
    });
    let text: Vec<&str> = parts.collect();
    without_what_differs(&text.join("\""))
}
