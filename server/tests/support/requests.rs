//! A server with people who ask for prints, and filament to print them with.
//!
//! ```ignore
//! let desk = Desk::new().await;
//! let id = desk.submitted(json!({})).await;                    // by rita, who is a Requester
//! desk.approved(id, &[500]).await;                             // by `admin`
//! assert_eq!(desk.seen(&desk.rita, id).await["status"], "queued");
//! ```

use reqwest::Method;
use serde_json::{Value, json};

use super::answer::{Answer, send};
use super::callers::{cookie, hash, time_from_now};
use super::server::Server;
use super::shelf::{Shelf, done, id_of, told};

pub const REQUESTS: &str = "/api/v1/requests";

/// The statuses, in the order of the pipeline.
pub const SUBMITTED: &str = "submitted";
pub const APPROVED: &str = "approved";
pub const WAITING: &str = "waiting_on_filament";
pub const QUEUED: &str = "queued";
pub const PRINTING: &str = "printing";
pub const DONE: &str = "done";
pub const PICKED_UP: &str = "picked_up";
pub const REJECTED: &str = "rejected";
pub const CANCELLED: &str = "cancelled";
pub const FAILED: &str = "failed";
pub const STATUSES: [&str; 10] = [
    SUBMITTED, APPROVED, WAITING, QUEUED, PRINTING, DONE, PICKED_UP, REJECTED, CANCELLED, FAILED,
];

pub struct Desk {
    pub shelf: Shelf,
    /// The sessions of `editor` and `admin`, of the Requesters `rita` and `sam`, and of `vic`,
    /// who is only a Viewer.
    pub editor: String,
    pub admin: String,
    pub rita: String,
    pub sam: String,
    pub vic: String,
}

impl Desk {
    pub async fn new() -> Self {
        Self::on(Server::start()).await
    }

    /// With seeds/catalog.sql and seeds/requests.sql.
    pub async fn on(server: Server) -> Self {
        let shelf = Shelf::on(server).await;
        shelf.server.sql(include_str!("../seeds/catalog.sql")).await;
        shelf
            .server
            .sql(include_str!("../seeds/requests.sql"))
            .await;
        Self {
            editor: shelf.editor.clone(),
            admin: shelf.admin.clone(),
            rita: session_of(&shelf.server, "rita").await,
            sam: session_of(&shelf.server, "sam").await,
            vic: session_of(&shelf.server, "vic").await,
            shelf,
        }
    }

    pub async fn sql(&self, statements: impl AsRef<str>) {
        self.shelf.server.sql(statements.as_ref()).await;
    }

    // --- Asking --------------------------------------------------------------------------------

    /// Ask for something about the requests: `path` comes after `/api/v1/requests`.
    pub async fn ask(&self, session: &str, method: Method, path: &str, body: &Value) -> Answer {
        let path = format!("{REQUESTS}{path}");
        send(self.shelf.server.write(method, &path, session).json(body)).await
    }

    pub async fn get(&self, session: &str, path: &str) -> Answer {
        let request = self.shelf.server.get(&format!("{REQUESTS}{path}"));
        send(request.header("Cookie", cookie(session))).await
    }

    /// The same with a token.
    pub async fn ask_with_token(
        &self,
        token: &str,
        method: Method,
        path: &str,
        body: &Value,
    ) -> Answer {
        let request = self
            .shelf
            .server
            .request(method, &format!("{REQUESTS}{path}"));
        send(request.bearer_auth(token).json(body)).await
    }

    /// A request as someone sees it.
    pub async fn seen(&self, session: &str, id: i64) -> Value {
        done(self.get(session, &format!("/{id}")).await)
    }

    // --- Submitting ----------------------------------------------------------------------------

    /// What `rita` is told when she sends `asked`, for a snapshot.
    pub async fn submitting(&self, asked: Value) -> String {
        let answer = self.ask(&self.rita, Method::POST, "", &asked).await;
        told(asked, &answer)
    }

    /// Submit a request as rita. `fields` are added to a small one for black, or replace its own.
    /// Returns its ID.
    pub async fn submitted(&self, fields: Value) -> i64 {
        self.submitted_by(&self.rita, fields).await
    }

    pub async fn submitted_by(&self, session: &str, fields: Value) -> i64 {
        let answer = self.ask(session, Method::POST, "", &request(fields)).await;
        id_of(&done(answer))
    }

    // --- Moving --------------------------------------------------------------------------------

    pub async fn moving(
        &self,
        session: &str,
        id: i64,
        from: &str,
        to: &str,
        more: Value,
    ) -> Answer {
        let body = with(json!({"from_status": from, "to_status": to}), more);
        self.ask(session, Method::POST, &format!("/{id}/moves"), &body)
            .await
    }

    /// Move a request as `admin`. Returns it as it is then.
    pub async fn moved(&self, id: i64, from: &str, to: &str, more: Value) -> Value {
        done(self.moving(&self.admin, id, from, to, more).await)
    }

    /// Approve a request as `admin`, with these grams for its filaments.
    pub async fn approved(&self, id: i64, grams: &[i64]) -> Value {
        let grams = self.grams(id, grams).await;
        self.moved(id, SUBMITTED, APPROVED, json!({"grams": grams}))
            .await
    }

    /// Grams for each of a request's filaments, as a move takes them.
    pub async fn grams(&self, id: i64, grams: &[i64]) -> Value {
        let choices = self.choices(id).await;
        assert_eq!(choices.len(), grams.len());
        let pairs = choices.iter().zip(grams);
        pairs
            .map(|(choice, grams)| (choice.to_string(), json!(grams)))
            .collect::<serde_json::Map<_, _>>()
            .into()
    }

    /// The IDs of its filaments.
    pub async fn choices(&self, id: i64) -> Vec<i64> {
        let seen = self.seen(&self.admin, id).await;
        let choices = seen["choices"].as_array().unwrap();
        choices.iter().map(id_of).collect()
    }

    /// Put a request in a status without the moves to it.
    pub async fn put_in(&self, id: i64, status: &str) {
        self.sql(format!(
            "UPDATE print_request SET status = '{status}' WHERE id = {id}"
        ))
        .await;
    }

    // --- What is stored ------------------------------------------------------------------------

    /// The holds as `choice: spool grams`, with why each ended.
    pub async fn holds(&self) -> String {
        let holds = "SELECT coalesce(group_concat(holder_id || ': ' || spool_id || ' ' || grams
                                || ' g' || coalesce(' ' || release_reason, ''), ', '), 'no holds')
                     FROM (SELECT * FROM spool_hold ORDER BY id)";
        self.shelf.server.value(holds).await.unwrap()
    }

    /// Everything that is stored about requests.
    pub async fn stored(&self) -> String {
        let tables = [
            "print_request",
            "filament_choice",
            "request_history",
            "spool_hold",
            "hold_share",
            "next_to_print",
            "request_upload",
            "request_photo",
        ];
        self.shelf.stored(&tables).await
    }
}

/// The body for a new request for black: `fields` are added, or replace its own.
pub fn request(fields: Value) -> Value {
    let small = json!({
        "title": "Lamp", "notes": "Look in my folder", "choices": [{"product_id": 1}],
    });
    with(small, fields)
}

/// An object with the fields of another too.
pub fn with(mut object: Value, more: Value) -> Value {
    let Value::Object(more) = more else {
        panic!("{more} isn't an object");
    };
    object.as_object_mut().unwrap().extend(more);
    object
}

/// Sign in a user who is in the database. Returns their session.
pub async fn session_of(server: &Server, name: &str) -> String {
    let token = format!("{name}-session");
    server
        .sql(&format!(
            "INSERT INTO session (token_hash, user_id, created_at, last_seen_at, expires_at)
             SELECT '{hash}', id, {now}, {now}, {end} FROM user WHERE username = '{name}'",
            hash = hash(&token),
            now = time_from_now("+0 days"),
            end = time_from_now("+30 days"),
        ))
        .await;
    token
}
