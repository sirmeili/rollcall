//! What was used of each product, each filament line and each material.

use std::collections::HashMap;

use serde::Serialize;
use serde_json::json;
use sqlx::SqliteConnection;

use super::Product;
use super::grams_used::Spool;
use super::tally::{Tallies, Tally, Use};
use crate::answers::Failure;

#[derive(Serialize)]
pub struct ProductsUse {
    product: Product,
    #[serde(flatten)]
    used: Use,
}

/// A filament line's use, or a material's.
#[derive(Serialize)]
pub struct GroupsUse {
    name: String,
    #[serde(flatten)]
    used: Use,
}

#[derive(Default)]
pub struct ByProduct {
    tallies: Tallies<i64>,
    products: HashMap<i64, (Product, String)>,
}

pub struct Finished {
    pub products: Vec<ProductsUse>,
    pub lines: Vec<GroupsUse>,
    pub materials: Vec<GroupsUse>,
}

impl ByProduct {
    pub fn used(&mut self, spool: &Spool, amount: &Tally) {
        let id = spool.product.id;
        self.tallies.add(id, amount);
        self.products
            .entry(id)
            .or_insert_with(|| (spool.product.clone(), spool.filament_type.clone()));
    }

    pub async fn finish(self, database: &mut SqliteConnection) -> Result<Finished, Failure> {
        let Self { tallies, products } = self;
        let mut line_names = filament_lines(database, products.keys().copied().collect()).await?;
        let mut lines = Tallies::default();
        let mut materials = Tallies::default();
        let mut shown = Vec::new();
        for (id, used) in tallies.most_used_first(|id| products[id].0.display_name.clone()) {
            let (product, material) = &products[&id];
            // A product whose line isn't known goes under its material.
            let line = line_names.remove(&id).unwrap_or(material.clone());
            lines.add(line, &used);
            materials.add(material.clone(), &used);
            shown.push(ProductsUse {
                product: product.clone(),
                used: used.shown(),
            });
        }
        Ok(Finished {
            products: shown,
            lines: groups(lines),
            materials: groups(materials),
        })
    }
}

fn groups(tallies: Tallies<String>) -> Vec<GroupsUse> {
    let sorted = tallies.most_used_first(String::clone).into_iter();
    sorted
        .map(|(name, used)| GroupsUse {
            name,
            used: used.shown(),
        })
        .collect()
}

/// The filament line of each of these products, such as "PLA Basic": that of its catalog color,
/// or else the only one that its tag's material ID is sold in. A product whose line isn't known
/// isn't there.
async fn filament_lines(
    database: &mut SqliteConnection,
    products: Vec<i64>,
) -> Result<HashMap<i64, String>, Failure> {
    let products = json!(products).to_string();
    let rows = sqlx::query!(
        r#"
        -- The lines a material ID is sold in, through the Bambu codes of both. A color has a
        -- code only if all of its sizes have the same one.
        WITH sold AS (
            SELECT DISTINCT bambu_color_code.filament_id AS material_id,
                            catalog_variant.filament_uuid AS line_uuid
            FROM (SELECT variant_uuid, min(article_number) AS code FROM catalog_size
                  GROUP BY variant_uuid HAVING count(DISTINCT article_number) = 1) AS color
            JOIN catalog_variant ON catalog_variant.uuid = color.variant_uuid
            JOIN bambu_color_code ON bambu_color_code.bambu_code = color.code
        )
        SELECT product.id AS "id!", catalog_filament.name AS "line!"
        FROM product
        LEFT JOIN catalog_variant AS linked
            ON linked.uuid = coalesce(product.catalog_manual_uuid, product.catalog_auto_uuid)
        JOIN catalog_filament ON catalog_filament.uuid = coalesce(
            linked.filament_uuid,
            (SELECT min(line_uuid) FROM sold WHERE sold.material_id = product.material_id
             HAVING count(*) = 1))
        WHERE product.id IN (SELECT value FROM json_each(?))
        "#,
        products
    )
    .fetch_all(database)
    .await?;
    Ok(rows.into_iter().map(|row| (row.id, row.line)).collect())
}
