//! The stored copy of the catalog's two files, and a record of every try to sync them.

use serde::Serialize;
use serde_json::json;
use sqlx::SqliteConnection;

use super::color_codes::ColorCode;
use super::download::Version;
use super::export::Export;
use crate::python;
use crate::times::Time;

/// The longest that are kept. Without them, the next sync downloads the whole file again.
const LONGEST_ETAG: usize = 200;
const LONGEST_LAST_MODIFIED: usize = 64;

#[derive(Clone, Copy, PartialEq, sqlx::Type)]
#[sqlx(rename_all = "lowercase")]
pub enum Source {
    Ofdb,
    Bambustudio,
}

impl Source {
    pub const ALL: [Self; 2] = [Self::Ofdb, Self::Bambustudio];

    pub fn name(self) -> &'static str {
        match self {
            Self::Ofdb => "ofdb",
            Self::Bambustudio => "bambustudio",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, sqlx::Type)]
#[serde(rename_all = "snake_case")]
#[sqlx(rename_all = "snake_case")]
pub enum Outcome {
    /// There was a new file.
    Updated,
    /// The stored one is still the newest.
    NotModified,
    Failed,
}

/// A try to sync one of the files.
pub struct Attempt {
    pub started: Time,
    pub finished: Time,
    pub outcome: Outcome,
    /// Why it failed.
    pub reason: Option<String>,
    /// The version that OFDB gives its export.
    pub dataset_version: Option<String>,
    pub version: Version,
}

/// The latest of a file.
pub async fn last_attempt(
    database: &mut SqliteConnection,
    source: Source,
) -> Result<Option<Attempt>, sqlx::Error> {
    newest(database, source, true).await
}

/// The latest that didn't fail.
pub async fn last_success(
    database: &mut SqliteConnection,
    source: Source,
) -> Result<Option<Attempt>, sqlx::Error> {
    newest(database, source, false).await
}

async fn newest(
    database: &mut SqliteConnection,
    source: Source,
    or_failed: bool,
) -> Result<Option<Attempt>, sqlx::Error> {
    let row = sqlx::query!(
        r#"SELECT started_at AS "started_at: Time", finished_at AS "finished_at: Time",
                  result AS "result: Outcome", reason, dataset_version, etag, last_modified
           FROM catalog_sync WHERE source = ? AND (? OR result <> 'failed')
           ORDER BY id DESC LIMIT 1"#,
        source,
        or_failed
    )
    .fetch_optional(database)
    .await?;
    Ok(row.map(|row| Attempt {
        started: row.started_at,
        finished: row.finished_at,
        outcome: row.result,
        reason: row.reason,
        dataset_version: row.dataset_version,
        version: Version {
            etag: row.etag,
            last_modified: row.last_modified,
        },
    }))
}

pub async fn record(
    database: &mut SqliteConnection,
    source: Source,
    attempt: &Attempt,
) -> Result<(), sqlx::Error> {
    let (started, finished) = (attempt.started.stored(), attempt.finished.stored());
    sqlx::query!(
        "INSERT INTO catalog_sync (source, started_at, finished_at, result, reason,
                                   dataset_version, etag, last_modified)
         VALUES (?, ?, ?, ?, ?, ?, ?, ?)",
        source,
        started,
        finished,
        attempt.outcome,
        attempt.reason,
        attempt.dataset_version,
        attempt.version.etag,
        attempt.version.last_modified
    )
    .execute(database)
    .await?;
    Ok(())
}

impl Version {
    /// Without what is too long to keep.
    pub fn kept(self) -> Self {
        let kept = |value: Option<String>, most: usize| {
            value.filter(|value| value.chars().count() <= most)
        };
        Self {
            etag: kept(self.etag, LONGEST_ETAG),
            last_modified: kept(self.last_modified, LONGEST_LAST_MODIFIED),
        }
    }

    /// With what it leaves out taken from an earlier one.
    pub fn or(self, earlier: Self) -> Self {
        let given = |value: Option<String>| value.filter(|value| !value.is_empty());
        Self {
            etag: given(self.etag).or(earlier.etag),
            last_modified: given(self.last_modified).or(earlier.last_modified),
        }
    }
}

/// Replace the copy of the export.
pub async fn replace_colors(
    database: &mut SqliteConnection,
    export: &Export,
) -> Result<(), sqlx::Error> {
    sqlx::query!("DELETE FROM catalog_size")
        .execute(&mut *database)
        .await?;
    sqlx::query!("DELETE FROM catalog_variant")
        .execute(&mut *database)
        .await?;
    sqlx::query!("DELETE FROM catalog_filament")
        .execute(&mut *database)
        .await?;
    sqlx::query!("DELETE FROM catalog_brand")
        .execute(&mut *database)
        .await?;

    let brand = &export.brand;
    let moved_from = json_of(&brand.record.moved_from);
    sqlx::query!(
        "INSERT INTO catalog_brand (uuid, name, moved_from) VALUES (?, ?, ?)",
        brand.record.uuid,
        brand.name,
        moved_from
    )
    .execute(&mut *database)
    .await?;
    for (position, line) in (0_i64..).zip(&export.filaments) {
        let moved_from = json_of(&line.record.moved_from);
        sqlx::query!(
            "INSERT INTO catalog_filament (uuid, brand_uuid, position, name, material, density,
                 min_print_temperature, max_print_temperature, min_bed_temperature,
                 max_bed_temperature, moved_from)
             VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?)",
            line.record.uuid,
            brand.record.uuid,
            position,
            line.name,
            line.material,
            line.density,
            line.min_print_temperature,
            line.max_print_temperature,
            line.min_bed_temperature,
            line.max_bed_temperature,
            moved_from
        )
        .execute(&mut *database)
        .await?;
    }
    for (position, color) in (0_i64..).zip(&export.variants) {
        let moved_from = json_of(&color.record.moved_from);
        let extra_hexes = json_of(&color.extra_hexes);
        sqlx::query!(
            "INSERT INTO catalog_variant (uuid, filament_uuid, position, name, color_hex,
                 extra_hexes, gradient, discontinued, moved_from)
             VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?)",
            color.record.uuid,
            color.filament,
            position,
            color.name,
            color.hex,
            extra_hexes,
            color.gradient,
            color.discontinued,
            moved_from
        )
        .execute(&mut *database)
        .await?;
    }
    for size in &export.sizes {
        let moved_from = json_of(&size.record.moved_from);
        let purchase_links = python::json(&size.purchase_links);
        sqlx::query!(
            "INSERT INTO catalog_size (uuid, variant_uuid, filament_weight, refill,
                 article_number, discontinued, purchase_links, moved_from)
             VALUES (?, ?, ?, ?, ?, ?, ?, ?)",
            size.record.uuid,
            size.variant,
            size.weight,
            size.refill,
            size.article_number,
            size.discontinued,
            purchase_links,
            moved_from
        )
        .execute(&mut *database)
        .await?;
    }
    Ok(())
}

fn json_of(texts: &[String]) -> String {
    python::json(&json!(texts))
}

/// Replace the copy of BambuStudio's list.
pub async fn replace_codes(
    database: &mut SqliteConnection,
    codes: &[ColorCode],
) -> Result<(), sqlx::Error> {
    sqlx::query!("DELETE FROM bambu_color_code")
        .execute(&mut *database)
        .await?;
    for code in codes {
        sqlx::query!(
            "INSERT INTO bambu_color_code (bambu_code, filament_id, color_code) VALUES (?, ?, ?)",
            code.bambu_code,
            code.filament_id,
            code.color_code
        )
        .execute(&mut *database)
        .await?;
    }
    Ok(())
}
