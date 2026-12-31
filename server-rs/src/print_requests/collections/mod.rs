//! Collections: groups of print requests and print jobs that belong together (ADR-0031).
//!
//! They are for people who signed in: Requesters, Editors and Admins. No token has any. A Requester
//! has their own; Editors and Admins see and change every one, and alone hand one to another owner
//! or put print jobs in one directly. A collection that a caller may not see is not found.
//!
//! - `routes.rs`: making, reading, changing and deleting them, and putting print jobs in.
//! - `labels.rs`, `filter.rs`: their labels, and the list's filters.
//! - `shown.rs`: a row of the list, and a collection with all that is in it; `totals.rs` adds up
//!   what that used.
//!
//! A request is in at most one, put in by its own route (`place`). The history has the names that
//! the collections had then.

mod filter;
mod labels;
mod routes;
mod shown;
mod totals;

use super::access::{may_collect, may_see_collection};
use super::gates::forbidden;
use super::history::{self, Entry, Kind, Who};
use super::request::PrintRequest;
use crate::answers::Failure;
use crate::callers::Caller;
use crate::stock::Change;

pub use routes::{
    change_owner, collection_labels, collection_totals, create_collection, delete_collection,
    edit_collection, get_collection, label_collection, list_collections, put_job_in,
    put_request_in, take_job_out,
};

const NO_SUCH_COLLECTION: Failure = Failure::NotFound("no such collection");

/// `to` is the collection it is to be in. None: in none.
pub async fn place(
    change: &mut Change,
    caller: &Caller,
    request: &PrintRequest,
    to: Option<i64>,
) -> Result<(), Failure> {
    if to == request.collection_id {
        return Ok(());
    }
    if !may_collect(caller, request) {
        let why = "Only its requester, an Editor or an Admin puts a request in a collection.";
        return Err(forbidden(why));
    }
    let new = match to {
        None => None,
        Some(to) => {
            let found = sqlx::query!("SELECT name, owner_id FROM collection WHERE id = ?", to)
                .fetch_optional(&mut **change)
                .await?;
            // One that they may not use is told of as one that isn't there.
            let found = found.filter(|it| may_see_collection(caller, it.owner_id));
            let why = "Choose one of your collections.";
            let found = found.ok_or_else(|| Failure::InForm(vec![("collection_id", why)]))?;
            Some(found.name)
        }
    };
    let old = sqlx::query_scalar!(
        "SELECT name FROM collection WHERE id = ?",
        request.collection_id
    )
    .fetch_optional(&mut **change)
    .await?;
    let kind = match (&old, &new) {
        (None, _) => Kind::CollectionAdded,
        (_, None) => Kind::CollectionRemoved,
        _ => Kind::CollectionMoved,
    };
    let now = change.now;
    let since = new.is_some().then(|| now.stored());
    let entry = Entry {
        from_collection: old,
        to_collection: new,
        ..Entry::default()
    };
    history::add(change, request.id, kind, Who::of(caller), now, entry).await?;
    sqlx::query!(
        "UPDATE print_request SET collection_id = ?, collection_put_in_at = ? WHERE id = ?",
        to,
        since,
        request.id
    )
    .execute(&mut **change)
    .await?;
    Ok(())
}

/// Take a print job out of the collection that it was put in, if it is in one.
pub async fn take_job_out_of_any(change: &mut Change, job: i64) -> Result<(), Failure> {
    sqlx::query!(
        "DELETE FROM collection_print_job WHERE print_job_id = ?",
        job
    )
    .execute(&mut **change)
    .await?;
    Ok(())
}
