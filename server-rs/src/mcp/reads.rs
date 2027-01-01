//! The tools that look something up by words. Something is found if it has every word, in capitals
//! or not.

use crate::answers::Failure;
use crate::app::App;
use crate::catalog::{Catalog, read_catalog};
use crate::fields::{Fields, text};
use crate::inventory::{Summary, products_by_name};
use crate::spaces::is_space;

const LONGEST_QUERY: usize = 100;

struct Words(Vec<String>);

impl Words {
    fn read(mut fields: Fields) -> Result<Self, Failure> {
        let query = fields.required("query", text(1, LONGEST_QUERY));
        let query = fields.finish_with_others(|| query)?.to_lowercase();
        let words = query.split(is_space).filter(|word| !word.is_empty());
        Ok(Self(words.map(str::to_owned).collect()))
    }

    fn are_in(&self, text: &str) -> bool {
        let text = text.to_lowercase();
        self.0.iter().all(|word| text.contains(word))
    }
}

/// Products, by their name, material and color.
pub async fn stock_lookup(app: &App, fields: Fields) -> Result<Vec<Summary>, Failure> {
    let words = Words::read(fields)?;
    let mut found = products_by_name(app, None).await?;
    found.retain(|summary| {
        let product = &summary.product;
        // RRGGBB of its RRGGBBAA.
        let color: String = product.color_rgba.chars().take(6).collect();
        let (name, material) = (&product.display_name, &product.filament_type);
        words.are_in(&format!("{name} {material} {color}"))
    });
    Ok(found)
}

/// Colors of the catalog, whether anybody has them or not.
pub async fn catalog_search(app: &App, fields: Fields) -> Result<Catalog, Failure> {
    let words = Words::read(fields)?;
    let mut catalog = read_catalog(app).await?;
    catalog.keep_colors(|color| words.are_in(color));
    Ok(catalog)
}
