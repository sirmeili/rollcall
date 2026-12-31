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

/// What the catalog calls a product of one of its colors, such as `Hot Pink PLA Basic`.
pub fn catalog_name(color: &str, line: &str) -> String {
    format!("{color} {line}").chars().take(LONGEST).collect()
}

/// How a default name ends: with the color, without its transparency.
fn ending(color_rgba: &str) -> String {
    let color: String = color_rgba.chars().take(6).collect();
    format!(" #{color}")
}

/// Whether a name ends as a default one does. One that a person typed may, too.
fn is_default(name: &str, color_rgba: &str) -> bool {
    let ending = ending(color_rgba).to_lowercase();
    name.to_lowercase().ends_with(&ending)
}

/// A product just got its catalog color. If it still has the default name, from the color
/// `color_rgba`, it is now called what the catalog calls it.
pub async fn name_after(
    database: &mut SqliteConnection,
    product: i64,
    color_rgba: &str,
    linked: &Color,
) -> Result<(), Failure> {
    let name = sqlx::query_scalar!("SELECT display_name FROM product WHERE id = ?", product)
        .fetch_one(&mut *database)
        .await?;
    if !is_default(&name, color_rgba) {
        return Ok(());
    }
    let name = catalog_name(&linked.name, &linked.line);
    sqlx::query!(
        "UPDATE product SET display_name = ? WHERE id = ?",
        name,
        product
    )
    .execute(database)
    .await?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use rstest::rstest;

    use super::is_default;

    // The same examples as in the web app's tests (web/src/lib/product-names.test.ts) and the
    // Python server's (server/tests/api/catalog/test_automatic_links.py).
    #[rstest]
    #[case("PLA Basic #FF5C8D", "FF5C8DFF", true)]
    #[case("PLA #FFFFFF", "FFFFFFFF", true)]
    #[case("PLA Basic #ff5c8d", "FF5C8DFF", true)]
    #[case("PLA Basic #Ff5C8d", "ff5c8dff", true)]
    #[case("My own name #FF5C8D", "FF5C8DFF", true)]
    #[case("Hot Pink PLA Basic", "FF5C8DFF", false)]
    #[case("PLA Basic #FF5C8E", "FF5C8DFF", false)]
    #[case("PLA Basic #FF5C8", "FF5C8DFF", false)]
    #[case("PLA Basic#FF5C8D", "FF5C8DFF", false)]
    #[case("PLA Basic #FF5C8D ", "FF5C8DFF", false)]
    #[case("PLA Basic #FF5C8DFF", "FF5C8DFF", false)]
    #[case("PLA Basic #FF5C8D (spare)", "FF5C8DFF", false)]
    #[case("#FF5C8D", "FF5C8DFF", false)]
    fn a_default_name_ends_with_its_color(
        #[case] name: &str,
        #[case] color: &str,
        #[case] is: bool,
    ) {
        assert_eq!(is_default(name, color), is);
    }
}
