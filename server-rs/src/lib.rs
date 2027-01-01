//! RollCall's front door: the process that listens on the server's port and answers every request.
//! It runs the Python server as its child, which still makes the nightly backups (ADR-0033,
//! ADR-0034).
//!
//! A request goes from `connections.rs` to `app.rs`, which has every route. README.md says which
//! file does what.

mod accounts;
mod answers;
mod api_docs;
pub mod app;
mod app_settings;
mod around;
mod ask_python;
mod backoff;
pub mod backups;
mod body;
mod callers;
pub mod catalog;
mod client;
pub mod clock;
mod colors;
pub mod connections;
mod cooldown;
pub mod database;
mod dates;
pub mod decoder;
mod devices;
mod events;
mod fields;
mod hash;
mod headers;
mod health;
mod holds;
pub mod home_assistant;
mod inventory;
mod json;
mod made_by;
pub mod mail;
mod mcp;
pub mod mqtt;
mod networks;
mod notifications;
mod numbers;
mod old_name;
pub mod options;
mod pages;
mod passwords;
mod paths;
mod pictures;
pub mod poll;
mod print_jobs;
mod print_requests;
pub mod printer;
mod products;
pub mod push;
pub mod python;
pub mod python_server;
mod query;
mod queue;
mod random;
mod ranges;
mod review;
mod saved;
mod scans;
pub mod schema;
pub mod sealed;
mod sent;
pub mod settings;
mod shopping_list;
mod spaces;
mod spools;
mod stats;
mod stock;
mod tags;
mod times;
pub mod tools;
mod unrouted;
mod values;
pub mod variables;
mod version;
pub mod web_app;

pub use connections::Peer;
pub use print_requests::{Reread, reread_model_files};
