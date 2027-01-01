//! One color of the catalog, as a print request shows a filament that was chosen by it.

use sqlx::SqliteConnection;

use super::read::BambuCodes;
use super::similar::{Similar, Stock};
use crate::answers::Failure;

pub struct Color {
    pub uuid: String,
    pub name: String,
    pub line: String,
    pub material: String,
    /// RRGGBB, the main color first.
    pub hexes: Vec<String>,
}

impl Color {
    /// The color with this UUID, or the one that OFDB merged it into. None: it has left the
    /// catalog, or it was merged into several.
    pub async fn find(
        database: &mut SqliteConnection,
        uuid: &str,
    ) -> Result<Option<Self>, Failure> {
        if let Some(color) = Self::read(database, uuid).await? {
            return Ok(Some(color));
        }
        let merged = sqlx::query_scalar!(
            "SELECT uuid FROM catalog_variant, json_each(moved_from) WHERE json_each.value = ?",
            uuid
        )
        .fetch_all(&mut *database)
        .await?;
        match &merged[..] {
            [uuid] => Self::read(database, uuid).await,
            _ => Ok(None),
        }
    }

    /// The color with exactly this UUID.
    pub async fn read(
        database: &mut SqliteConnection,
        uuid: &str,
    ) -> Result<Option<Self>, Failure> {
        let found = sqlx::query!(
            r#"SELECT color.uuid, color.name, line.name AS line, material, color_hex,
                      extra_hexes AS "extra_hexes: String"
               FROM catalog_variant AS color JOIN catalog_filament AS line ON line.uuid = filament_uuid
               WHERE color.uuid = ?"#,
            uuid
        )
        .fetch_optional(database)
        .await?;
        let Some(found) = found else {
            return Ok(None);
        };
        let others: Vec<String> = serde_json::from_str(&found.extra_hexes)
            .map_err(|error| Failure::broken("a catalog color's hexes", error))?;
        Ok(Some(Self {
            uuid: found.uuid,
            name: found.name,
            line: found.line,
            material: found.material,
            hexes: [vec![found.color_hex], others].concat(),
        }))
    }

    pub fn is_multi_color(&self) -> bool {
        self.hexes.len() > 1
    }

    /// What is in stock that looks like it. One with several colors can't be compared.
    pub fn similar(&self, stock: &Stock, cutoff: f64) -> Vec<Similar> {
        match &self.hexes[..] {
            [hex] => stock.similar_to_color(&self.uuid, hex, &self.material, cutoff),
            _ => Vec::new(),
        }
    }

    pub async fn bambu_code(
        &self,
        database: &mut SqliteConnection,
    ) -> Result<Option<String>, Failure> {
        Ok(BambuCodes::read(database).await?.of(&self.uuid))
    }
}
