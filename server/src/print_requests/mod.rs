//! Print requests: what people ask to have printed, and what becomes of it.
//!
//! They build on the stock, never the reverse (ADR-0014, ADR-0020). So the rest of the server uses
//! only what is `pub` here, and no other module touches the requests' tables:
//! `tests/module_boundary.rs` checks that.
//!
//! - What the stock and its pages need: `for_inventory.rs`, `needs.rs` (what requests are short of,
//!   for the shopping list) and `reaction.rs` (what they do when the stock changes). What the print
//!   jobs' own routes need: `for_print_jobs.rs`.
//! - Who may do what: `gates.rs` for each route, and `access.rs` for each request.
//! - Reading: `list.rs`, and `detail.rs` for one request, with its filaments (`shown_choices.rs`),
//!   print jobs (`print_jobs.rs`), model file (`model_details.rs`), photos and history.
//! - Asking: `submit.rs` and `edit.rs`, with the rules in `rules.rs` and `choices.rs`.
//! - Model files: `uploading.rs` receives one, and `upload.rs` gives it to a request. What it is, is
//!   for `model_kind.rs` to say, and `model_reader/` reads the details of a 3MF. `download.rs` sends
//!   it back, and `reread.rs` reads those that are stored once more. `files.rs` has their folder.
//! - Moving one along: `pipeline.rs` says who makes which move, and `moves.rs` does what goes with
//!   it. `holds_by_hand.rs` changes what a request holds, and `printing.rs` where it is printed.
//! - Print jobs: `fixing.rs` links, unlinks and corrects them, and `from_printers.rs` does what the
//!   printers' jobs do. `estimate.rs` works out what a job used, `shares.rs` what it takes of the
//!   holds, and `settle.rs` where the request goes then.
//! - Photos of the print: `photo_routes.rs`, and `photos.rs` for what is stored.
//! - `collections/`: groups of requests and print jobs (ADR-0031).
//! - `notices.rs`: what people are told.

mod access;
mod active;
mod choices;
mod collections;
mod detail;
mod download;
mod edit;
mod estimate;
mod files;
mod fixing;
mod for_inventory;
mod for_print_jobs;
mod from_printers;
mod gates;
mod history;
mod holds_by_hand;
mod list;
mod model_details;
mod model_kind;
mod model_reader;
mod moves;
mod names;
mod needs;
mod notices;
mod partial;
mod photo_routes;
mod photos;
mod pipeline;
mod print_jobs;
mod printing;
mod reaction;
mod request;
mod reread;
mod rules;
mod settle;
mod shares;
mod shown_choices;
mod status;
mod submit;
mod upload;
mod uploading;

// For the routes (app.rs).
pub use collections::{
    change_owner, collection_labels, collection_totals, create_collection, delete_collection,
    edit_collection, get_collection, label_collection, list_collections, put_job_in,
    put_request_in, take_job_out,
};
pub use detail::get_request;
pub use download::download;
pub use edit::{change_priority, edit};
pub use fixing::{correct_result, correct_usage, link_job, unlink_job};
pub use holds_by_hand::{add_hold, change_hold, remove_hold, set_grams};
pub use list::{count_requests, list_requests};
pub use moves::move_request;
pub use photo_routes::{add_photos, get_photo, remove_photo, upload_photo};
pub use printing::{mark_next_to_print, set_job_count};
pub use submit::submit;
pub use uploading::upload;

// For the MCP tools (mcp/requests.rs).
pub use detail::{Detail, read_request};
pub use holds_by_hand::{HoldChange, change_holds};
pub use list::{Filter, Row, read_requests};
pub use moves::{MOST_CHOICES, MoveAsked, make_move};
pub use shown_choices::Shown as ShownChoice;
pub use status::Status;

// For `rc-admin`.
pub use reread::{Reread, reread_model_files};

// For the stock, the shopping list, the stats and the accounts.
pub use for_inventory::{HoldingRequest, has_requests, holding, owners_of_jobs};

// For the print jobs' and the printers' own routes.
pub use for_print_jobs::{
    JobCollection, JobRequest, collections_of_jobs, next_to_print_on, requests_of_jobs,
};

// For the printers' reports.
pub use from_printers::print_jobs_changed;
pub use needs::{Short, short_of_products};
pub use reaction::stock_changed;

/// What a hold for a request is held by: one of the filaments chosen for it.
const FILAMENT_CHOICE: &str = "filament_choice";
