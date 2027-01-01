//! The list's filters: by labels, and by owner. A Requester sees their own collections, whatever
//! they ask for.

use serde::Serialize;
use sqlx::SqliteConnection;

use super::shown::{Collection, Owner};
use super::totals::{Totals, totals_of};
use crate::answers::Failure;
use crate::query::Query;
use crate::spaces::without_spaces;

const OWNERS: &str = "^(me|everyone|[1-9][0-9]*)$";
/// Longer than any label, so a longer one simply finds none.
pub const LONGEST: usize = 200;

/// Whose collections.
#[derive(Clone, Copy, PartialEq)]
pub enum Whose {
    Mine,
    Everyone,
    /// The user with this ID. None: a number too large for any.
    Of(Option<i64>),
}

pub struct Filter {
    /// It has all of them, whatever their case.
    labels: Vec<String>,
    pub whose: Whose,
}

impl Filter {
    pub fn read(query: &mut Query) -> Self {
        let labels = query.texts("label", LONGEST, 20);
        let whose = match query.text("owner", usize::MAX).as_deref() {
            None | Some("everyone") => Whose::Everyone,
            Some("me") => Whose::Mine,
            Some(number) if is_number(number) => Whose::Of(number.parse().ok()),
            Some(_) => {
                let message = format!("String should match pattern '{OWNERS}'");
                query.problem("owner", "string_pattern_mismatch", message);
                Whose::Everyone
            }
        };
        Self { labels, whose }
    }
}

fn is_number(text: &str) -> bool {
    let mut digits = text.chars();
    digits
        .next()
        .is_some_and(|first| ('1'..='9').contains(&first))
        && digits.all(|digit| digit.is_ascii_digit())
}

/// The collections that `user` sees (all of them for `every`) and that match the filter, in the
/// order in which they were made.
pub async fn matching(
    database: &mut SqliteConnection,
    user: i64,
    every: bool,
    filter: &Filter,
) -> Result<Vec<Collection>, Failure> {
    let owner = match filter.whose {
        Whose::Mine => Some(Some(user)),
        Whose::Everyone => None,
        Whose::Of(owner) => Some(owner),
    };
    let seen = if every { None } else { Some(user) };
    let mut found = Collection::all(database, seen).await?;
    if let Some(owner) = owner {
        found.retain(|collection| owner.is_some() && collection.owner_id == owner);
    }
    if filter.labels.is_empty() {
        return Ok(found);
    }
    let ids: Vec<i64> = found.iter().map(|it| it.id).collect();
    let labels = super::labels::of(database, &ids).await?;
    // As SQLite's lower() sees them, which only knows plain letters.
    let wanted: Vec<String> = filter
        .labels
        .iter()
        .map(|label| without_spaces(label).to_lowercase())
        .collect();
    found.retain(|collection| {
        let have = labels
            .get(&collection.id)
            .map(Vec::as_slice)
            .unwrap_or_default();
        wanted
            .iter()
            .all(|label| have.iter().any(|it| it.to_ascii_lowercase() == *label))
    });
    Ok(found)
}

/// The totals of the collections that match, and for everyone also those of each owner.
#[derive(Serialize)]
pub struct FilteredTotals {
    totals: Totals,
    /// By name whatever its case, and those of nobody last.
    owners: Vec<OwnerTotals>,
}

#[derive(Serialize)]
struct OwnerTotals {
    owner: Option<Owner>,
    totals: Totals,
}

pub async fn filtered_totals(
    database: &mut SqliteConnection,
    collections: &[Collection],
    every: bool,
    filter: &Filter,
) -> Result<FilteredTotals, Failure> {
    let ids: Vec<i64> = collections.iter().map(|it| it.id).collect();
    let totals = totals_of(database, &ids).await?;
    let mut owners = Vec::new();
    if every && filter.whose == Whose::Everyone {
        let mut groups: Vec<(Option<Owner>, Vec<i64>)> = Vec::new();
        for collection in collections {
            let owner = collection.owner();
            let key = owner.as_ref().map(|it| it.id);
            match groups
                .iter_mut()
                .find(|(known, _)| known.as_ref().map(|it| it.id) == key)
            {
                Some((_, ids)) => ids.push(collection.id),
                None => groups.push((owner, vec![collection.id])),
            }
        }
        groups.sort_by_cached_key(|(owner, _)| {
            (
                owner.is_none(),
                owner.as_ref().map(|it| it.username.to_lowercase()),
            )
        });
        for (owner, ids) in groups {
            let totals = totals_of(database, &ids).await?;
            owners.push(OwnerTotals { owner, totals });
        }
    }
    Ok(FilteredTotals { totals, owners })
}
