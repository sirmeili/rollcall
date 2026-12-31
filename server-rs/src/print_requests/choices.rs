//! The filaments that are chosen for a request: products, or colors of the catalog.
//!
//! What may be chosen is in stock, or in the catalog. That is checked when it is chosen: what a
//! request already has can stay.

use std::collections::HashSet;

use sqlx::SqliteConnection;

use crate::answers::Failure;
use crate::catalog::Color;
use crate::python;

/// One as it is stored, or is to be.
#[derive(Clone)]
pub struct Choice {
    /// 0: it isn't stored yet.
    pub id: i64,
    pub product: Option<i64>,
    /// Or the UUID of a color of the catalog, with what it was called when it was chosen.
    pub color: Option<String>,
    pub line: Option<String>,
    pub name: Option<String>,
    /// JSON.
    pub hexes: Option<String>,
    pub note: String,
    /// For all the copies together. None: the request isn't approved yet.
    pub grams: Option<i64>,
    /// Which of the model file's filaments it is for.
    pub model_filament: Option<i64>,
}

impl Choice {
    /// What an edit of a request can change about it.
    pub fn is_like(&self, other: &Self) -> bool {
        self.is_same_filament(other)
            && self.note == other.note
            && self.model_filament == other.model_filament
    }

    fn is_same_filament(&self, other: &Self) -> bool {
        self.product == other.product && self.color == other.color
    }
}

/// A request's filaments, in the order in which they were chosen.
pub async fn read(database: &mut SqliteConnection, request: i64) -> Result<Vec<Choice>, Failure> {
    let choices = sqlx::query_as!(
        Choice,
        r#"SELECT id AS "id!", product_id AS product, catalog_uuid AS color, catalog_line AS line,
                  catalog_name AS name, catalog_hexes AS "hexes: String", note, grams,
                  model_filament
           FROM filament_choice WHERE request_id = ? ORDER BY position, id"#,
        request
    )
    .fetch_all(database)
    .await?;
    Ok(choices)
}

/// A filament that somebody chose: a product or a color, and not both.
pub struct Wanted {
    pub product: Option<i64>,
    pub color: Option<String>,
    pub note: String,
    pub model_filament: Option<i64>,
}

/// The choices to store, or what is wrong with them. `kept` are those that the request already
/// has, and `model_filaments` the numbers of the filaments in its model file.
pub async fn make(
    database: &mut SqliteConnection,
    wanted: Vec<Wanted>,
    kept: &[Choice],
    model_filaments: &HashSet<i64>,
) -> Result<Result<Vec<Choice>, &'static str>, Failure> {
    if wanted.is_empty() {
        return Ok(Err("Add at least one filament."));
    }
    let mut made = Vec::new();
    for wanted in wanted {
        let new = Choice {
            id: 0,
            product: wanted.product,
            color: wanted.color,
            line: None,
            name: None,
            hexes: None,
            note: wanted.note,
            grams: None,
            model_filament: wanted.model_filament,
        };
        let choice = match kept.iter().rfind(|old| old.is_same_filament(&new)) {
            Some(old) => Choice {
                line: old.line.clone(),
                name: old.name.clone(),
                // What the Python server writes when it copies one without.
                hexes: Some(old.hexes.clone().unwrap_or("null".to_owned())),
                ..new
            },
            None => match check(database, new).await? {
                Ok(choice) => choice,
                Err(problem) => return Ok(Err(problem)),
            },
        };
        made.push(choice);
    }
    let problem = assignment_problem(&made, model_filaments);
    Ok(problem.map_or(Ok(made), Err))
}

/// A filament that the request didn't have, if it can be chosen now.
async fn check(
    database: &mut SqliteConnection,
    new: Choice,
) -> Result<Result<Choice, &'static str>, Failure> {
    if let Some(product) = new.product {
        let in_stock = sqlx::query_scalar!(
            r#"SELECT EXISTS (SELECT 1 FROM spool
               WHERE product_id = ? AND state IN ('sealed', 'open')) AS "in_stock!: bool""#,
            product
        )
        .fetch_one(database)
        .await?;
        let problem = "Pick products with a Sealed or Open spool, or a catalog color.";
        return Ok(if in_stock { Ok(new) } else { Err(problem) });
    }
    let uuid = new.color.as_deref().unwrap_or_default();
    let Some(color) = Color::read(database, uuid).await? else {
        return Ok(Err("One of the catalog colors isn't in the catalog."));
    };
    Ok(Ok(Choice {
        line: Some(color.line),
        name: Some(color.name),
        hexes: Some(python::json(&color.hexes.into())),
        ..new
    }))
}

/// Each filament of the model file must have exactly one choice.
fn assignment_problem(choices: &[Choice], numbers: &HashSet<i64>) -> Option<&'static str> {
    let assigned: Vec<i64> = choices.iter().filter_map(|it| it.model_filament).collect();
    let different: HashSet<i64> = assigned.iter().copied().collect();
    if !different.is_subset(numbers) {
        Some("A choice is for a filament the model file doesn't have.")
    } else if different.len() < assigned.len() {
        Some("Choose only one filament for each of the model's filaments.")
    } else if different != *numbers {
        Some("Choose a filament for each of the model's filaments.")
    } else {
        None
    }
}

/// Store these as all of a request's filaments. Those it had must be of no use to anything any
/// more, so it isn't approved yet.
pub async fn replace(
    database: &mut SqliteConnection,
    request: i64,
    choices: &[Choice],
) -> Result<(), Failure> {
    let last = sqlx::query_scalar!(
        "SELECT max(id) FROM filament_choice WHERE request_id = ?",
        request
    )
    .fetch_one(&mut *database)
    .await?;
    for (position, choice) in (0_i64..).zip(choices) {
        sqlx::query!(
            "INSERT INTO filament_choice (request_id, position, product_id, catalog_uuid,
                                          catalog_line, catalog_name, catalog_hexes, note,
                                          model_filament)
             VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?)",
            request,
            position,
            choice.product,
            choice.color,
            choice.line,
            choice.name,
            choice.hexes,
            choice.note,
            choice.model_filament
        )
        .execute(&mut *database)
        .await?;
    }
    // The old ones go last. Otherwise a new one could get the ID of an old one, and somebody who
    // still sees the old one could give it grams.
    sqlx::query!(
        "DELETE FROM filament_choice WHERE request_id = ? AND id <= ?",
        request,
        last
    )
    .execute(database)
    .await?;
    Ok(())
}
