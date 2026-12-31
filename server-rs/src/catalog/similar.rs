//! The products, and which of those in stock look like a color.

use serde::Serialize;
use sqlx::SqliteConnection;

use crate::answers::Failure;
use crate::colors::{Lab, difference};
use crate::inventory::{Summary, summaries};
use crate::products::{read_all, sort_by_name};

/// A product in stock that looks like the color, and isn't it.
#[derive(Serialize)]
pub struct Similar {
    product_id: i64,
    name: String,
    hex: String,
    material: String,
    delta_e: f64,
    sealed: i64,
    open: i64,
    different_material: bool,
}

/// Every product, by name, ready to be compared with colors.
pub struct Stock {
    pub(super) products: Vec<InStock>,
}

impl Stock {
    pub async fn read(database: &mut SqliteConnection) -> Result<Self, Failure> {
        let mut products = read_all(database).await?;
        sort_by_name(&mut products, |product| product);
        let products = summaries(database, products).await?;
        Ok(Self {
            products: products.into_iter().map(InStock::of).collect(),
        })
    }

    pub fn find(&self, product: i64) -> Option<&Summary> {
        let summaries = self.products.iter().map(|product| &product.summary);
        summaries.into_iter().find(|it| it.product.id == product)
    }

    /// What is in stock that looks like a color (RRGGBB) of a material.
    pub fn similar_to(&self, hex: &str, material: &str, cutoff: f64) -> Vec<Similar> {
        closest(self.products.iter(), hex, material, cutoff)
    }

    /// The same for a color of the catalog, without the products that are this very color.
    pub(super) fn similar_to_color(
        &self,
        uuid: &str,
        hex: &str,
        material: &str,
        cutoff: f64,
    ) -> Vec<Similar> {
        let others = self.products.iter().filter(|product| !product.is(uuid));
        closest(others, hex, material, cutoff)
    }
}

/// A product with what the comparison needs, ready.
pub(super) struct InStock {
    pub summary: Summary,
    pub hex: String,
    lab: Option<Lab>,
    /// Without spaces and in small letters, so that only `PLA` and `pla` are the same.
    material: String,
}

impl InStock {
    fn of(summary: Summary) -> Self {
        let color = summary.product.color_rgba.chars().take(6);
        let hex = color.collect::<String>().to_uppercase();
        Self {
            lab: Lab::of(&hex),
            hex,
            material: plain(&summary.product.filament_type),
            summary,
        }
    }

    pub fn is_in_stock(&self) -> bool {
        self.summary.counts.sealed + self.summary.counts.open > 0
    }

    /// Whether it is this color of the catalog.
    pub fn is(&self, color: &str) -> bool {
        let link = self.summary.product.catalog_link.as_ref();
        link.is_some_and(|link| link.uuid.as_deref() == Some(color))
    }
}

fn plain(material: &str) -> String {
    material
        .split_whitespace()
        .collect::<String>()
        .to_lowercase()
}

/// The closest first. Of two that are as close, the one of the same material is.
fn closest<'a>(
    products: impl Iterator<Item = &'a InStock>,
    hex: &str,
    material: &str,
    cutoff: f64,
) -> Vec<Similar> {
    let (Some(lab), material) = (Lab::of(hex), plain(material)) else {
        return Vec::new();
    };
    let mut similar: Vec<Similar> = products
        .filter(|product| product.is_in_stock())
        .filter_map(|product| {
            let delta_e = difference(lab, product.lab?);
            let summary = &product.summary;
            (delta_e <= cutoff).then(|| Similar {
                product_id: summary.product.id,
                name: summary.product.display_name.clone(),
                hex: product.hex.clone(),
                material: summary.product.filament_type.clone(),
                delta_e: to_one_decimal(delta_e),
                sealed: summary.counts.sealed,
                open: summary.counts.open,
                different_material: product.material != material,
            })
        })
        .collect();
    similar.sort_by(|one, two| {
        let rest = |it: &Similar| (it.different_material, it.name.clone());
        let by_color = one.delta_e.total_cmp(&two.delta_e);
        by_color.then_with(|| rest(one).cmp(&rest(two)))
    });
    similar
}

/// As Python's `round` does it: by the number's exact value, which writing it does too.
fn to_one_decimal(number: f64) -> f64 {
    format!("{number:.1}").parse().unwrap_or(number)
}
