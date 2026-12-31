//! What a product is called until a person names it.
//!
//! The Python server has the same in `services/naming.py`. A change to one is made in both.

use sqlx::SqliteConnection;

use super::links::Color;
use crate::answers::Failure;

const LONGEST: usize = 100;

/// The name of a product that was first seen on a tag: `PLA Basic #FF0000`.
pub fn default_name(filament: &str, color_rgba: &str) -> String {
    format!("{filament}{}", ending(color_rgba))
}

/// How a default name ends: with the color, without its transparency.
fn ending(color_rgba: &str) -> String {
    let color: String = color_rgba.chars().take(6).collect();
    format!(" #{color}")
}

/// A product just got its catalog color. If it still has the default name, from the color
/// `color_rgba`, it is now called what the catalog calls it, such as `Hot Pink PLA Basic`.
pub async fn name_after(
    database: &mut SqliteConnection,
    product: i64,
    color_rgba: &str,
    linked: &Color,
) -> Result<(), Failure> {
    let name = sqlx::query_scalar!("SELECT display_name FROM product WHERE id = ?", product)
        .fetch_one(&mut *database)
        .await?;
    let ending = ending(color_rgba).to_lowercase();
    if !name.to_lowercase().ends_with(&ending) {
        return Ok(());
    }
    let name: String = format!("{} {}", linked.name, linked.line)
        .chars()
        .take(LONGEST)
        .collect();
    sqlx::query!(
        "UPDATE product SET display_name = ? WHERE id = ?",
        name,
        product
    )
    .execute(database)
    .await?;
    Ok(())
}
