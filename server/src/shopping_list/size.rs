//! The size of the spools that an item is bought in. The grams that print requests are short of
//! are counted in spools of this size.

use std::collections::HashMap;

use serde::Serialize;
use sqlx::SqliteConnection;

use crate::answers::Failure;
use crate::products::Product;

/// The usual size.
const KILOGRAM: i64 = 1000;

#[derive(Serialize)]
pub struct Size {
    pub grams: i64,
    /// Where it comes from.
    source: Source,
}

#[derive(Serialize)]
#[serde(rename_all = "snake_case")]
enum Source {
    /// Somebody chose it for the item.
    Chosen,
    /// The product's spool that was received last.
    LastSpool,
    /// The sizes in which its color is sold: 1000 g, or else the smallest.
    Catalog,
    Default,
}

/// Every size that is known, to find those of many products.
pub struct Sizes {
    chosen: HashMap<i64, i64>,
    last_spools: HashMap<i64, i64>,
    /// By the color's UUID.
    catalog: HashMap<String, i64>,
}

impl Sizes {
    pub async fn read(database: &mut SqliteConnection) -> Result<Self, Failure> {
        let chosen = sqlx::query!(
            r#"SELECT product_id, chosen_size_g AS "grams!" FROM shopping_list_item
               WHERE chosen_size_g IS NOT NULL"#
        )
        .fetch_all(&mut *database)
        .await?;
        // Of rows with the same product, the last one counts below.
        let spools = sqlx::query!(
            r#"SELECT product_id, net_weight_g AS "grams!" FROM spool
               WHERE received_at IS NOT NULL AND net_weight_g IS NOT NULL
               ORDER BY received_at, id"#
        )
        .fetch_all(&mut *database)
        .await?;
        let sold = sqlx::query!(
            r#"SELECT variant_uuid AS "uuid!", min(filament_weight) AS "least!: f64",
                      max(filament_weight = 1000) AS "has_kilogram!: bool"
               FROM catalog_size GROUP BY variant_uuid"#
        )
        .fetch_all(database)
        .await?;
        let sold = sold.into_iter().map(|color| {
            let least = color.least.round_ties_even() as i64;
            let grams = if color.has_kilogram { KILOGRAM } else { least };
            (color.uuid, grams)
        });
        Ok(Self {
            chosen: chosen.iter().map(|it| (it.product_id, it.grams)).collect(),
            last_spools: spools.iter().map(|it| (it.product_id, it.grams)).collect(),
            catalog: sold.collect(),
        })
    }

    pub fn of(&self, product: &Product) -> Size {
        let color = product.catalog_link.as_ref();
        let color = color.and_then(|link| link.uuid.as_ref());
        let (grams, source) = if let Some(grams) = self.chosen.get(&product.id) {
            (*grams, Source::Chosen)
        } else if let Some(grams) = self.last_spools.get(&product.id) {
            (*grams, Source::LastSpool)
        } else if let Some(grams) = color.and_then(|color| self.catalog.get(color)) {
            (*grams, Source::Catalog)
        } else {
            (KILOGRAM, Source::Default)
        };
        Size { grams, source }
    }
}
