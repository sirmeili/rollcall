//! What print requests are short of, for the shopping list (ADR-0020).

use std::collections::HashMap;

use serde::Serialize;
use sqlx::SqliteConnection;

use super::FILAMENT_CHOICE;
use super::active::{active, choices, wanted};
use crate::answers::Failure;
use crate::callers::Caller;
use crate::holds;

/// A request that is short of a product. Which one it is, is told only to those who may see it.
#[derive(Serialize)]
pub struct Short {
    request_id: Option<i64>,
    title: Option<String>,
    /// How many grams.
    pub short_g: i64,
}

/// How many grams each filament of the requests that hold filament is short of, by its ID. One
/// that has no grams yet isn't there.
pub async fn short_by_choice(
    database: &mut SqliteConnection,
) -> Result<HashMap<i64, i64>, Failure> {
    let requests = active(database, None).await?;
    let choices = choices(database, None).await?;
    let wanted = wanted(&requests, &choices);
    holds::short(database, FILAMENT_CHOICE, &wanted).await
}

/// The requests that are short of each product, in the order in which they are listed. One that
/// is short of a product for several of its filaments is there once. A color that no product is
/// linked to is left out.
pub async fn short_of_products(
    database: &mut SqliteConnection,
    caller: &Caller,
) -> Result<HashMap<i64, Vec<Short>>, Failure> {
    let requests = active(database, None).await?;
    if requests.is_empty() {
        return Ok(HashMap::new());
    }
    let choices = choices(database, None).await?;
    let short = short_by_choice(database).await?;
    let mut by_product: HashMap<i64, Vec<Short>> = HashMap::new();
    for request in requests {
        let mut grams: HashMap<i64, i64> = HashMap::new();
        for choice in choices.iter().filter(|it| it.request == request.id) {
            let missing = short.get(&choice.id).copied().unwrap_or(0);
            if missing > 0
                && let Some(product) = choice.product(database).await?
            {
                *grams.entry(product).or_default() += missing;
            }
        }
        // A Requester sees their own.
        let is_own = caller.user_id() == Some(request.requester);
        let may_see = is_own || caller.is_editor();
        for (product, short_g) in grams {
            by_product.entry(product).or_default().push(Short {
                request_id: may_see.then_some(request.id),
                title: may_see.then(|| request.title.clone()),
                short_g,
            });
        }
    }
    Ok(by_product)
}
