//! What people did to a product's item on the shopping list, with who, when, and how many were on
//! order afterwards. An entry is never changed.

use std::collections::HashMap;

use serde::Serialize;
use sqlx::SqliteConnection;

use crate::answers::Failure;
use crate::callers::Caller;
use crate::made_by::made_by;
use crate::times::Time;

/// How many of an item's entries are shown.
const SHOWN: i64 = 5;

#[derive(Clone, Copy, Debug, Serialize, sqlx::Type)]
#[serde(rename_all = "snake_case")]
#[sqlx(rename_all = "snake_case")]
pub enum Action {
    AddedByHand,
    RemovedByHand,
    Ordered,
    OnOrderChanged,
    SizeChanged,
    Dismissed,
    BroughtBack,
    Suggested,
    SuggestionAdded,
    SuggestionDismissed,
}

/// Who does something, as it is stored, and when.
#[derive(Clone, Copy)]
pub struct Done {
    pub user: Option<i64>,
    pub token: Option<i64>,
    pub at: Time,
}

impl Done {
    pub fn by(caller: &Caller, at: Time) -> Self {
        Self {
            user: caller.user_id(),
            token: caller.token_id(),
            at,
        }
    }
}

/// What an action was about, if it was about a number.
#[derive(Clone, Copy)]
pub enum Amount {
    Spools(i64),
    Grams(i64),
    None,
}

/// Record what was done. Do it first, so that the right number is on order.
pub async fn record(
    database: &mut SqliteConnection,
    product: i64,
    action: Action,
    amount: Amount,
    done: Done,
) -> Result<(), Failure> {
    let (spools, grams) = match amount {
        Amount::Spools(spools) => (Some(spools), None),
        Amount::Grams(grams) => (None, Some(grams)),
        Amount::None => (None, None),
    };
    let at = done.at.stored();
    sqlx::query!(
        "INSERT INTO shopping_history (product_id, action, spools, size_g, on_order, user_id,
                                       machine_token_id, at)
         VALUES (?1, ?2, ?3, ?4, coalesce(
             (SELECT on_order FROM shopping_list_item WHERE product_id = ?1), 0), ?5, ?6, ?7)",
        product,
        action,
        spools,
        grams,
        done.user,
        done.token,
        at
    )
    .execute(database)
    .await?;
    Ok(())
}

#[derive(Serialize)]
pub struct Entry {
    action: Action,
    spools: Option<i64>,
    size_g: Option<i64>,
    on_order: i64,
    by: String,
    at: Time,
}

/// Each product's latest entries, the newest first.
pub async fn latest(database: &mut SqliteConnection) -> Result<HashMap<i64, Vec<Entry>>, Failure> {
    let rows = sqlx::query!(
        r#"SELECT product_id AS "product!", action AS "action!: Action", spools, size_g,
                  on_order AS "on_order!", username AS "user?", token AS "token?",
                  at AS "at!: Time"
           FROM (
               SELECT history.*, username, machine_token.name AS token, row_number() OVER (
                          PARTITION BY product_id ORDER BY at DESC, history.id DESC) AS number
               FROM shopping_history AS history
               LEFT JOIN user ON user.id = user_id
               LEFT JOIN machine_token ON machine_token.id = machine_token_id
           )
           WHERE number <= ? ORDER BY product_id, number"#,
        SHOWN
    )
    .fetch_all(database)
    .await?;
    let mut latest: HashMap<i64, Vec<Entry>> = HashMap::new();
    for row in rows {
        latest.entry(row.product).or_default().push(Entry {
            action: row.action,
            spools: row.spools,
            size_g: row.size_g,
            on_order: row.on_order,
            by: made_by(row.user.as_deref(), row.token.as_deref()),
            at: row.at,
        });
    }
    Ok(latest)
}
