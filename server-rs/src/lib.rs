//! RollCall's front door: the process that listens on the server's port, answers the routes that
//! have moved to Rust, and runs the Python server as its child for the rest (ADR-0033, ADR-0034).
//!
//! A request goes from `connections.rs` to `app.rs`, which has every route. README.md says which
//! file does what.

mod answers;
mod api_docs;
pub mod app;
mod around;
mod backoff;
mod body;
mod callers;
mod client;
pub mod connections;
pub mod database;
mod dates;
pub mod decoder;
mod events;
mod forward;
mod hash;
mod headers;
mod health;
mod holds;
mod inventory;
mod made_by;
pub mod mqtt;
mod networks;
mod numbers;
mod old_name;
pub mod options;
mod pages;
mod paths;
mod print_requests;
pub mod printer;
mod products;
pub mod python;
pub mod python_server;
mod query;
mod review;
pub mod schema;
mod sealed;
pub mod settings;
mod spools;
mod stats;
mod tags;
mod times;
pub mod tools;
mod unrouted;
pub mod variables;
mod version;
pub mod web_app;
