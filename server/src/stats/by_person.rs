//! Whose use it was. A job is the user's who asked for its request, or who owns the collection it
//! was put in. Any other job is the user's who was set on it by hand. The rest is Unassigned.

use std::collections::HashMap;

use serde::Serialize;
use serde_json::json;
use sqlx::SqliteConnection;

use super::grams_used::UsedBy;
use super::tally::{Tallies, Tally, Use};
use crate::answers::Failure;
use crate::print_requests::owners_of_jobs;

#[derive(Serialize)]
pub struct PersonsUse {
    /// None: Unassigned.
    person: Option<Person>,
    #[serde(flatten)]
    used: Use,
}

#[derive(Serialize)]
struct Person {
    id: i64,
    username: String,
}

/// What each job used. None: what no job accounts for.
#[derive(Default)]
pub struct ByPerson {
    jobs: Tallies<Option<i64>>,
    set_by_hand: HashMap<i64, i64>,
}

impl ByPerson {
    pub fn used(&mut self, by: Option<UsedBy>, amount: &Tally) {
        self.jobs.add(by.map(|by| by.job), amount);
        if let Some(UsedBy {
            job,
            person: Some(person),
        }) = by
        {
            self.set_by_hand.insert(job, person);
        }
    }

    /// The most used first, and Unassigned last. Without those who used nothing.
    pub async fn finish(self, database: &mut SqliteConnection) -> Result<Vec<PersonsUse>, Failure> {
        let jobs: Vec<i64> = self.jobs.iter().filter_map(|(job, _)| *job).collect();
        let owners = owners_of_jobs(database, &jobs).await?;
        let mut people = Tallies::default();
        for (job, used) in self.jobs.iter() {
            let person = job.and_then(|job| match owners.get(&job) {
                Some(owner) => *owner,
                None => self.set_by_hand.get(&job).copied(),
            });
            people.add(person, used);
        }

        let ids: Vec<i64> = people.iter().filter_map(|(person, _)| *person).collect();
        let names = usernames(database, &ids).await?;
        let name = |person: &Option<i64>| match person {
            Some(id) => names[id].clone(),
            None => String::new(),
        };
        let (mut assigned, unassigned): (Vec<_>, Vec<_>) = people
            .most_used_first(name)
            .into_iter()
            .partition(|(person, _)| person.is_some());
        assigned.extend(unassigned);
        let shown = assigned
            .into_iter()
            .filter(|(_, used)| used.grams > 0.0)
            .map(|(person, used)| PersonsUse {
                person: person.map(|id| Person {
                    id,
                    username: names[&id].clone(),
                }),
                used: used.shown(),
            });
        Ok(shown.collect())
    }
}

/// The names of these users. The database lets nobody be deleted who is still named elsewhere, so
/// they are all there.
async fn usernames(
    database: &mut SqliteConnection,
    ids: &[i64],
) -> Result<HashMap<i64, String>, Failure> {
    let ids = json!(ids).to_string();
    let rows = sqlx::query!(
        r#"SELECT id AS "id!", username FROM user
           WHERE id IN (SELECT value FROM json_each(?))"#,
        ids
    )
    .fetch_all(database)
    .await?;
    Ok(rows.into_iter().map(|row| (row.id, row.username)).collect())
}
