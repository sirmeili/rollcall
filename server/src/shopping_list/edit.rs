//! What Editors change on the shopping list: what is added by hand, what is on order, an item's
//! size, and which items are dismissed.

use axum::Json;
use axum::extract::State;
use axum::http::{StatusCode, Uri};
use sqlx::SqliteConnection;

use super::from_catalog::{NO_SUCH_COLOR, product_for_color};
use super::history::{Action, Amount, Done, record};
use super::list::{Items, ShoppingList, answer};
use crate::answers::Failure;
use crate::app::App;
use crate::callers::{Caller, Editor};
use crate::catalog::saved_store_address;
use crate::fields::{Fields, text};
use crate::query::{Problem, id_in_path, number_before_last, refused};
use crate::sent::Sent;
use crate::stock::Change;
use crate::values::{number, number_between};

const MOST_SPOOLS: i64 = 999;
/// The most a spool can hold, as for a spool in stock.
const MOST_GRAMS: i64 = 10_000;
const LONGEST_UUID: usize = 36;

type Answer = Result<Json<ShoppingList>, Failure>;

fn conflict(why: &'static str) -> Failure {
    Failure::Refused(StatusCode::CONFLICT, why)
}

/// What somebody wants bought.
pub enum Wanted {
    Product(i64),
    /// A color of the catalog, by its UUID.
    Color(String),
}

/// Read what is wanted, and how many spools of it.
pub fn read_wanted(mut fields: Fields) -> Result<(Wanted, i64), Failure> {
    let product = fields.optional("product_id", number);
    let color = fields.optional("catalog_color", text(0, LONGEST_UUID));
    let spools = fields.required("spools", number_between(1, MOST_SPOOLS));
    let place = fields.place();
    let spools = fields.finish(|| spools)?;
    let wanted = match (product, color) {
        (Some(product), None) => Wanted::Product(product),
        (None, Some(color)) => Wanted::Color(color),
        _ => {
            let why = "Value error, give a product_id or a catalog_color, not both";
            return Err(refused(Problem::new("value_error", place, why.to_owned())));
        }
    };
    Ok((wanted, spools))
}

/// Refuse a product that isn't there.
pub async fn check_product(database: &mut SqliteConnection, product: i64) -> Result<(), Failure> {
    let found = sqlx::query!("SELECT id FROM product WHERE id = ?", product)
        .fetch_optional(database)
        .await?;
    found
        .map(|_| ())
        .ok_or(Failure::NotFound("no such product"))
}

/// Add spools as a reason of their own.
pub async fn add_reason(
    database: &mut SqliteConnection,
    product: i64,
    spools: i64,
    done: Done,
) -> Result<(), Failure> {
    let at = done.at.stored();
    sqlx::query!(
        "INSERT INTO shopping_hand_reason (product_id, spools, user_id, machine_token_id, at)
         VALUES (?, ?, ?, ?, ?)",
        product,
        spools,
        done.user,
        done.token,
        at
    )
    .execute(database)
    .await?;
    Ok(())
}

/// Commit a change, and answer with the list as it is now.
pub async fn finish(change: Change, caller: &Caller, store: String) -> Answer {
    answer(change.finish().await?, caller, store)
        .await
        .map(Json)
}

pub async fn add_by_hand(
    State(app): State<App>,
    Sent {
        caller: Editor(caller),
        fields,
    }: Sent<Editor>,
) -> Answer {
    add_wanted(&app, &caller, fields).await.map(Json)
}

/// Add what the fields say is wanted, for the route and the MCP tool.
pub async fn add_wanted(
    app: &App,
    caller: &Caller,
    fields: Fields,
) -> Result<ShoppingList, Failure> {
    let (wanted, spools) = read_wanted(fields)?;
    let store = saved_store_address(app).await?;
    let mut change = Change::start(app).await?;
    let done = Done::by(caller, change.now);
    let product = match wanted {
        Wanted::Product(product) => {
            check_product(&mut change, product).await?;
            product
        }
        Wanted::Color(color) => product_for_color(&mut change, &color, caller)
            .await?
            .ok_or(Failure::InForm(vec![NO_SUCH_COLOR]))?,
    };
    add_reason(&mut change, product, spools, done).await?;
    let amount = Amount::Spools(spools);
    record(&mut change, product, Action::AddedByHand, amount, done).await?;
    answer(change.finish().await?, caller, store).await
}

pub async fn remove_by_hand(Editor(caller): Editor, State(app): State<App>, uri: Uri) -> Answer {
    let id = id_in_path("reason_id", &uri)?;
    let store = saved_store_address(&app).await?;
    let mut change = Change::start(&app).await?;
    let removed = sqlx::query!(
        r#"DELETE FROM shopping_hand_reason WHERE id = ?
           RETURNING product_id AS "product!", spools AS "spools!""#,
        id
    )
    .fetch_optional(&mut *change)
    .await?
    .ok_or(Failure::NotFound("no such reason"))?;
    let (amount, done) = (
        Amount::Spools(removed.spools),
        Done::by(&caller, change.now),
    );
    let action = Action::RemovedByHand;
    record(&mut change, removed.product, action, amount, done).await?;
    finish(change, &caller, store).await
}

/// Spools were ordered. Each that arrives takes one off again (arrivals.rs).
pub async fn add_ordered(
    State(app): State<App>,
    uri: Uri,
    Sent {
        caller: Editor(caller),
        mut fields,
    }: Sent<Editor>,
) -> Answer {
    let product = fields.of_path(number_before_last("product_id", &uri));
    let spools = fields.required("spools", number_between(1, MOST_SPOOLS));
    let (product, spools) = fields.finish(|| Some((product?, spools?)))?;
    let store = saved_store_address(&app).await?;
    let mut change = Change::start(&app).await?;
    check_product(&mut change, product).await?;
    sqlx::query!(
        "INSERT INTO shopping_list_item (product_id, on_order) VALUES (?1, ?2)
         ON CONFLICT (product_id) DO UPDATE SET on_order = on_order + ?2",
        product,
        spools
    )
    .execute(&mut *change)
    .await?;
    let (amount, done) = (Amount::Spools(spools), Done::by(&caller, change.now));
    record(&mut change, product, Action::Ordered, amount, done).await?;
    finish(change, &caller, store).await
}

/// Set how many are on order: something was typed wrong, or an order was cancelled.
pub async fn set_on_order(
    State(app): State<App>,
    uri: Uri,
    Sent {
        caller: Editor(caller),
        mut fields,
    }: Sent<Editor>,
) -> Answer {
    let product = fields.of_path(number_before_last("product_id", &uri));
    let on_order = fields.required("on_order", number_between(0, MOST_SPOOLS));
    let (product, on_order) = fields.finish(|| Some((product?, on_order?)))?;
    let store = saved_store_address(&app).await?;
    let mut change = Change::start(&app).await?;
    check_product(&mut change, product).await?;
    sqlx::query!(
        "INSERT INTO shopping_list_item (product_id, on_order) VALUES (?1, ?2)
         ON CONFLICT (product_id) DO UPDATE SET on_order = ?2",
        product,
        on_order
    )
    .execute(&mut *change)
    .await?;
    let done = Done::by(&caller, change.now);
    let action = Action::OnOrderChanged;
    record(&mut change, product, action, Amount::None, done).await?;
    finish(change, &caller, store).await
}

pub async fn set_size(
    State(app): State<App>,
    uri: Uri,
    Sent {
        caller: Editor(caller),
        mut fields,
    }: Sent<Editor>,
) -> Answer {
    let product = fields.of_path(number_before_last("product_id", &uri));
    let grams = fields.required("size_g", number_between(1, MOST_GRAMS));
    let (product, grams) = fields.finish(|| Some((product?, grams?)))?;
    let store = saved_store_address(&app).await?;
    let mut change = Change::start(&app).await?;
    check_product(&mut change, product).await?;
    sqlx::query!(
        "INSERT INTO shopping_list_item (product_id, on_order, chosen_size_g) VALUES (?1, 0, ?2)
         ON CONFLICT (product_id) DO UPDATE SET chosen_size_g = ?2",
        product,
        grams
    )
    .execute(&mut *change)
    .await?;
    let done = Done::by(&caller, change.now);
    let amount = Amount::Grams(grams);
    record(&mut change, product, Action::SizeChanged, amount, done).await?;
    finish(change, &caller, store).await
}

/// Hide an item until more of it is needed than now. What was added by hand is removed.
pub async fn dismiss(Editor(caller): Editor, State(app): State<App>, uri: Uri) -> Answer {
    let product = number_before_last("product_id", &uri).map_err(refused)?;
    let store = saved_store_address(&app).await?;
    let mut change = Change::start(&app).await?;
    check_product(&mut change, product).await?;
    let items = Items::read(&mut change, &caller).await?;
    let item = items
        .find(product)
        .ok_or(Failure::NotFound("not on the shopping list"))?;
    if item.is_hidden() {
        return Err(conflict("already dismissed"));
    }
    if item.need == 0 {
        return Err(conflict("nothing of it is needed"));
    }
    sqlx::query!(
        "INSERT INTO shopping_list_item (product_id, on_order, dismissed_need) VALUES (?1, 0, ?2)
         ON CONFLICT (product_id) DO UPDATE SET dismissed_need = ?2",
        product,
        item.need
    )
    .execute(&mut *change)
    .await?;
    sqlx::query!(
        "DELETE FROM shopping_hand_reason WHERE product_id = ?",
        product
    )
    .execute(&mut *change)
    .await?;
    let (amount, done) = (Amount::Spools(item.need), Done::by(&caller, change.now));
    record(&mut change, product, Action::Dismissed, amount, done).await?;
    finish(change, &caller, store).await
}

/// Show a dismissed item again, however much of it is needed.
pub async fn bring_back(Editor(caller): Editor, State(app): State<App>, uri: Uri) -> Answer {
    let product = number_before_last("product_id", &uri).map_err(refused)?;
    let store = saved_store_address(&app).await?;
    let mut change = Change::start(&app).await?;
    check_product(&mut change, product).await?;
    let brought_back = sqlx::query!(
        "UPDATE shopping_list_item SET dismissed_need = NULL
         WHERE product_id = ? AND dismissed_need IS NOT NULL",
        product
    )
    .execute(&mut *change)
    .await?;
    if brought_back.rows_affected() == 0 {
        return Err(conflict("not dismissed"));
    }
    let done = Done::by(&caller, change.now);
    record(
        &mut change,
        product,
        Action::BroughtBack,
        Amount::None,
        done,
    )
    .await?;
    finish(change, &caller, store).await
}
