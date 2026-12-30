//! Which spools the list shows.

use serde_json::json;
use sqlx::SqliteConnection;

use crate::answers::Failure;
use crate::query::Query;

const STATES: [&str; 4] = ["sealed", "open", "empty", "unknown"];

/// Every part that is given must match.
pub struct Filter {
    /// Any of these. Empty: every state.
    states: Vec<String>,
    product_id: Option<i64>,
    filament_type: Option<String>,
    /// The whole location.
    location: Option<String>,
    /// Any part of the product's name or filament type, the location or the notes.
    search: Option<String>,
}

impl Filter {
    pub fn read(query: &mut Query) -> Self {
        Self {
            states: query.choices("state", &STATES),
            product_id: query.number("product_id"),
            filament_type: query.text("type", 32).map(|text| tidy(&text)),
            location: query.text("location", 100).map(|text| tidy(&text)),
            search: query
                .text("q", 100)
                .map(|text| tidy(&text))
                .filter(|text| !text.is_empty()),
        }
    }

    /// The IDs of the spools that match, newest first.
    pub async fn matching(&self, database: &mut SqliteConnection) -> Result<Vec<i64>, Failure> {
        // SQLite has no lists, so the states are passed as JSON.
        let states = (!self.states.is_empty()).then(|| json!(self.states).to_string());
        let search = self.search.as_deref().map(anywhere);
        // A filter that isn't given is NULL. SQLite's lower() changes only the letters A to Z.
        let ids = sqlx::query_scalar!(
            r#"
            SELECT spool.id AS "id!"
            FROM spool JOIN product ON product.id = spool.product_id
            WHERE (?1 IS NULL
                   OR coalesce(spool.state, 'unknown') IN (SELECT value FROM json_each(?1)))
              AND (?2 IS NULL OR spool.product_id = ?2)
              AND (?3 IS NULL OR lower(product.filament_type) = ?3)
              AND (?4 IS NULL OR lower(spool.location) = ?4)
              AND (?5 IS NULL
                   OR lower(product.display_name) LIKE ?5 ESCAPE '\'
                   OR lower(product.filament_type) LIKE ?5 ESCAPE '\'
                   OR lower(spool.location) LIKE ?5 ESCAPE '\'
                   OR lower(spool.notes) LIKE ?5 ESCAPE '\')
            ORDER BY spool.id DESC
            "#,
            states,
            self.product_id,
            self.filament_type,
            self.location,
            search,
        )
        .fetch_all(database)
        .await?;
        Ok(ids)
    }
}

/// Without the spaces around it, and in lower case.
fn tidy(text: &str) -> String {
    text.trim().to_lowercase()
}

/// A LIKE pattern for `text` anywhere in a column. `%` and `_` in the text are only characters.
fn anywhere(text: &str) -> String {
    let text = text
        .replace('\\', r"\\")
        .replace('%', r"\%")
        .replace('_', r"\_");
    format!("%{text}%")
}
