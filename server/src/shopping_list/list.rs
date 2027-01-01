//! `GET /api/v1/shopping-list`: what to buy, and why. The answer to every change of the list is
//! the whole list too.
//!
//! How much is needed isn't stored. It is worked out each time from the reasons (ADR-0021): the
//! product is low, print requests are short of it, and people added it by hand.

use std::collections::HashMap;

use axum::Json;
use axum::extract::State;
use serde::Serialize;
use serde_json::json;
use sqlx::{Sqlite, SqliteConnection, Transaction};

use super::history::{self, Entry};
use super::size::{Size, Sizes};
use super::suggestions::{Suggestion, open_suggestions};
use crate::answers::Failure;
use crate::app::App;
use crate::callers::{Caller, Viewer};
use crate::catalog::saved_store_address;
use crate::inventory::{Summary, summaries};
use crate::made_by::made_by;
use crate::print_requests::{Short, short_of_products};
use crate::products::{Product, read_all, sort_by_name};
use crate::times::Time;

#[derive(Serialize)]
pub struct ShoppingList {
    suggestions: Vec<Suggestion>,
    lines: Vec<Line>,
    /// Products that are no color of the catalog, or one that has left it.
    not_in_catalog: Vec<Item>,
    /// Where Find in store looks.
    store_address: String,
    /// The items that are hidden, because they were dismissed.
    dismissed: Vec<Item>,
}

/// The items of a filament line.
#[derive(Serialize)]
struct Line {
    name: String,
    to_buy: i64,
    items: Vec<Item>,
}

#[derive(Serialize)]
pub struct Item {
    product: Product,
    /// What it needs less what is on order.
    to_buy: i64,
    /// How many spools its reasons add up to.
    pub need: i64,
    on_order: i64,
    /// Low stock, then the requests, then what was added by hand.
    reasons: Vec<Reason>,
    size: Size,
    shopping_history: Vec<Entry>,
    /// What it needed when it was dismissed.
    dismissed_need: Option<i64>,
    /// How much more it needs since then, for one that shows again.
    new_since_dismissal: Option<i64>,
}

#[derive(Serialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
enum Reason {
    /// With so many more spools it isn't low any more.
    LowStock {
        spools: i64,
        sealed: i64,
        threshold: i64,
    },
    Request(Short),
    Hand {
        id: i64,
        spools: i64,
        by: String,
        at: Time,
    },
}

/// The items as they are now, by product name.
pub struct Items {
    items: Vec<Item>,
    /// Products that were dismissed, and need nothing any more.
    over: Vec<i64>,
}

pub async fn get_shopping_list(
    Viewer { caller, .. }: Viewer,
    State(app): State<App>,
) -> Result<Json<ShoppingList>, Failure> {
    read_list(&app, &caller).await.map(Json)
}

/// For the route and the MCP tool.
pub async fn read_list(app: &App, caller: &Caller) -> Result<ShoppingList, Failure> {
    let store = saved_store_address(app).await?;
    let mut database = app.database.connections().begin().await?;
    let found = Items::read(&mut database, caller).await?;
    if found.over.is_empty() {
        return found.list(&mut database, store).await;
    }
    drop(database);
    // A dismissal is over, which must be stored. What was read may have changed since, so it is
    // read again.
    let database = app.database.write().await?;
    answer(database, caller, store).await
}

/// The list after a change, which this commits.
pub async fn answer(
    mut database: Transaction<'static, Sqlite>,
    caller: &Caller,
    store_address: String,
) -> Result<ShoppingList, Failure> {
    let found = Items::read(&mut database, caller).await?;
    let over = json!(found.over).to_string();
    sqlx::query!(
        "UPDATE shopping_list_item SET dismissed_need = NULL
         WHERE product_id IN (SELECT value FROM json_each(?))",
        over
    )
    .execute(&mut *database)
    .await?;
    let list = found.list(&mut database, store_address).await?;
    database.commit().await?;
    Ok(list)
}

impl Items {
    /// Which requests are named depends on the caller.
    pub async fn read(database: &mut SqliteConnection, caller: &Caller) -> Result<Self, Failure> {
        let mut products = read_all(database).await?;
        sort_by_name(&mut products, |product| product);
        let products = summaries(database, products).await?;
        let mut short = short_of_products(database, caller).await?;
        let mut by_hand = added_by_hand(database).await?;
        let mut history = history::latest(database).await?;
        let mut dismissals = dismissals(database).await?;
        let sizes = Sizes::read(database).await?;

        let mut items = Vec::new();
        for summary in products {
            let id = summary.product.id;
            let mut reasons: Vec<Reason> = low_stock(&summary).into_iter().collect();
            let short = short.remove(&id).unwrap_or_default();
            reasons.extend(short.into_iter().map(Reason::Request));
            reasons.extend(by_hand.remove(&id).unwrap_or_default());
            if reasons.is_empty() && summary.on_order == 0 {
                continue;
            }
            let size = sizes.of(&summary.product);
            let need = need(&reasons, size.grams);
            // What is only still on order isn't dismissed any more.
            let dismissed_need = (need > 0).then(|| dismissals.remove(&id)).flatten();
            items.push(Item {
                to_buy: (need - summary.on_order).max(0),
                need,
                on_order: summary.on_order,
                reasons,
                size,
                shopping_history: history.remove(&id).unwrap_or_default(),
                dismissed_need,
                new_since_dismissal: dismissed_need
                    .map(|dismissed| need - dismissed)
                    .filter(|new| *new > 0),
                product: summary.product,
            });
        }
        Ok(Self {
            items,
            over: dismissals.into_keys().collect(),
        })
    }

    pub fn find(&self, product: i64) -> Option<&Item> {
        self.items.iter().find(|item| item.product.id == product)
    }

    async fn list(
        self,
        database: &mut SqliteConnection,
        store_address: String,
    ) -> Result<ShoppingList, Failure> {
        let mut lines: Vec<Line> = Vec::new();
        let (mut not_in_catalog, mut dismissed) = (Vec::new(), Vec::new());
        for item in self.items {
            if item.is_hidden() {
                dismissed.push(item);
                continue;
            }
            let link = item.product.catalog_link.as_ref();
            let Some(name) = link.and_then(|link| link.line.clone()) else {
                not_in_catalog.push(item);
                continue;
            };
            match lines.iter_mut().find(|line| line.name == name) {
                Some(line) => {
                    line.to_buy += item.to_buy;
                    line.items.push(item);
                }
                None => lines.push(Line {
                    name,
                    to_buy: item.to_buy,
                    items: vec![item],
                }),
            }
        }
        lines.sort_by_cached_key(|line| line.name.to_lowercase());
        Ok(ShoppingList {
            suggestions: open_suggestions(database).await?,
            lines,
            not_in_catalog,
            store_address,
            dismissed,
        })
    }
}

/// How far an item is, for a print request that is short of it.
#[derive(Serialize)]
pub struct Stage {
    stage: &'static str,
    product_id: i64,
    on_order: i64,
    need: i64,
}

impl Item {
    pub fn stage(&self) -> Stage {
        Stage {
            stage: match (self.to_buy, self.on_order) {
                (0, _) => "ordered",
                (_, 0) => "on_list",
                _ => "partly_ordered",
            },
            product_id: self.product.id,
            on_order: self.on_order,
            need: self.need,
        }
    }

    /// It was dismissed, and no more is needed than then.
    pub fn is_hidden(&self) -> bool {
        self.dismissed_need.is_some() && self.new_since_dismissal.is_none()
    }
}

fn low_stock(summary: &Summary) -> Option<Reason> {
    let (sealed, threshold) = (summary.counts.sealed, summary.product.low_stock_threshold);
    summary.low_stock.then_some(Reason::LowStock {
        spools: threshold - sealed + 1,
        sealed,
        threshold,
    })
}

/// The spools that the reasons add up to. The requests' grams are added up first, so that two
/// that are short of a little share a spool.
fn need(reasons: &[Reason], size: i64) -> i64 {
    let (mut spools, mut grams) = (0, 0);
    for reason in reasons {
        match reason {
            Reason::Request(short) => grams += short.short_g,
            Reason::LowStock { spools: more, .. } | Reason::Hand { spools: more, .. } => {
                spools += more;
            }
        }
    }
    // The catalog could have a size that rounds to 0.
    let size = size.max(1);
    spools + (grams + size - 1) / size
}

/// What was added to each product by hand, the oldest first.
async fn added_by_hand(
    database: &mut SqliteConnection,
) -> Result<HashMap<i64, Vec<Reason>>, Failure> {
    let rows = sqlx::query!(
        r#"SELECT reason.id AS "id!", product_id, spools, username AS "user?",
                  machine_token.name AS "token?", at AS "at: Time"
           FROM shopping_hand_reason AS reason
           LEFT JOIN user ON user.id = user_id
           LEFT JOIN machine_token ON machine_token.id = machine_token_id
           ORDER BY at, reason.id"#
    )
    .fetch_all(database)
    .await?;
    let mut added: HashMap<i64, Vec<Reason>> = HashMap::new();
    for row in rows {
        added.entry(row.product_id).or_default().push(Reason::Hand {
            id: row.id,
            spools: row.spools,
            by: made_by(row.user.as_deref(), row.token.as_deref()),
            at: row.at,
        });
    }
    Ok(added)
}

/// What each dismissed product needed then.
async fn dismissals(database: &mut SqliteConnection) -> Result<HashMap<i64, i64>, Failure> {
    let rows = sqlx::query!(
        r#"SELECT product_id, dismissed_need AS "need!" FROM shopping_list_item
           WHERE dismissed_need IS NOT NULL"#
    )
    .fetch_all(database)
    .await?;
    Ok(rows
        .into_iter()
        .map(|row| (row.product_id, row.need))
        .collect())
}
