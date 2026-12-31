//! Labels on collections. A label is there only while a collection has it.
//!
//! - It is 1 to 40 characters without the spaces around it, with no commas.
//! - A collection has each at most once, whatever its case, and at most 20.
//! - It is written as first typed. One the collection has keeps how it is written, and a new one
//!   is written as on another collection that the caller sees. So nobody learns how somebody else
//!   wrote it.
//!
//! The case of a letter counts as Python sees it, and SQLite's `lower()` only knows plain
//! letters, as the Python server's queries do. So a label such as "Émile" is never found by
//! another case.

use std::collections::HashMap;

use serde_json::json;
use sqlx::SqliteConnection;

use crate::answers::Failure;
use crate::spaces::without_spaces;
use crate::stock::Change;

const MOST: usize = 20;
/// The most that are offered while typing.
const OFFERED: usize = 20;

/// The labels of each of these collections, in the order of the letters, whatever their case.
pub async fn of(
    database: &mut SqliteConnection,
    collections: &[i64],
) -> Result<HashMap<i64, Vec<String>>, Failure> {
    let ids = json!(collections).to_string();
    let rows = sqlx::query!(
        "SELECT collection_id, label FROM collection_label
         WHERE collection_id IN (SELECT value FROM json_each(?)) ORDER BY id",
        ids
    )
    .fetch_all(database)
    .await?;
    let mut labels: HashMap<i64, Vec<String>> = HashMap::new();
    for row in rows {
        labels.entry(row.collection_id).or_default().push(row.label);
    }
    for labels in labels.values_mut() {
        labels.sort_by_cached_key(|label| label.to_lowercase());
    }
    Ok(labels)
}

/// The labels as they are to be, each once, as first typed. The first mistake is told.
pub fn distinct(sent: Vec<String>) -> Result<Vec<String>, Failure> {
    let mut kept: Vec<(String, String)> = Vec::new();
    for typed in sent {
        let label = without_spaces(&typed);
        let why = if label.is_empty() {
            Some("A label can't be blank.")
        } else if label.chars().count() > 40 {
            Some("Keep each label to 40 characters.")
        } else if label.contains(',') {
            Some("A label can't have a comma in it.")
        } else {
            None
        };
        if let Some(why) = why {
            return Err(Failure::InForm(vec![("labels", why)]));
        }
        let key = label.to_lowercase();
        if !kept.iter().any(|(known, _)| *known == key) {
            kept.push((key, label.to_owned()));
        }
    }
    if kept.len() > MOST {
        return Err(Failure::InForm(vec![("labels", "Keep to 20 labels.")]));
    }
    Ok(kept.into_iter().map(|(_, label)| label).collect())
}

/// Give a collection these labels, and take the others off. `owner` limits how a new one is
/// written to the collections of that owner. None: any collection.
pub async fn put(
    change: &mut Change,
    collection: i64,
    labels: &[String],
    owner: Option<i64>,
) -> Result<(), Failure> {
    let have = sqlx::query!(
        r#"SELECT id AS "id!", label FROM collection_label WHERE collection_id = ? ORDER BY id"#,
        collection
    )
    .fetch_all(&mut **change)
    .await?;
    let wanted: Vec<String> = labels.iter().map(|label| label.to_lowercase()).collect();
    let mut new = Vec::new();
    for (label, key) in labels.iter().zip(&wanted) {
        if !have.iter().any(|it| it.label.to_lowercase() == *key) {
            new.push(spelling(change, label, key, owner).await?);
        }
    }
    for label in new {
        sqlx::query!(
            "INSERT INTO collection_label (collection_id, label) VALUES (?, ?)",
            collection,
            label
        )
        .execute(&mut **change)
        .await?;
    }
    for old in have {
        if !wanted.contains(&old.label.to_lowercase()) {
            sqlx::query!("DELETE FROM collection_label WHERE id = ?", old.id)
                .execute(&mut **change)
                .await?;
        }
    }
    Ok(())
}

/// The label as it was first written on a collection that may be seen, or as it was typed now.
async fn spelling(
    change: &mut Change,
    label: &str,
    key: &str,
    owner: Option<i64>,
) -> Result<String, Failure> {
    let found = sqlx::query_scalar!(
        "SELECT label FROM collection_label JOIN collection ON collection.id = collection_id
         WHERE lower(label) = ?1 AND (?2 IS NULL OR owner_id = ?2)
         ORDER BY collection_label.id LIMIT 1",
        key,
        owner
    )
    .fetch_optional(&mut **change)
    .await?;
    Ok(found.unwrap_or_else(|| label.to_owned()))
}

/// The labels on collections that may be seen, that start with `prefix` whatever its case, each
/// once as first written, in the order of the letters.
pub async fn offered(
    database: &mut SqliteConnection,
    owner: Option<i64>,
    prefix: &str,
) -> Result<Vec<String>, Failure> {
    let prefix = without_spaces(prefix).to_lowercase();
    let mut pattern = String::new();
    for character in prefix.chars() {
        if matches!(character, '/' | '%' | '_') {
            pattern.push('/');
        }
        pattern.push(character);
    }
    pattern.push('%');
    let found = sqlx::query_scalar!(
        "SELECT label FROM collection_label JOIN collection ON collection.id = collection_id
         WHERE lower(label) LIKE ?1 ESCAPE '/' AND (?2 IS NULL OR owner_id = ?2)
         ORDER BY collection_label.id",
        pattern,
        owner
    )
    .fetch_all(database)
    .await?;
    let mut first: Vec<(String, String)> = Vec::new();
    for label in found {
        let key = label.to_lowercase();
        if !first.iter().any(|(known, _)| *known == key) {
            first.push((key, label));
        }
    }
    first.sort_by(|(one, _), (other, _)| one.cmp(other));
    Ok(first
        .into_iter()
        .take(OFFERED)
        .map(|(_, label)| label)
        .collect())
}
