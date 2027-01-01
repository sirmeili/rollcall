//! The printers, over their MQTT servers: a link to each that is saved (`links.rs`, `link.rs`),
//! what it reads from their reports (`decode.rs` for their JSON, `report.rs` for the AMS, `job.rs`
//! for the print job), and what that does to the spools and slots (`ams.rs`) and to the print jobs
//! (`jobs.rs`). `routes.rs` has the printers' routes, with the Test (`probe.rs`). `saved.rs` has
//! their access codes, and `seed.rs` adds those in PRINTERS.

mod ams;
pub mod connection;
mod decode;
pub mod job;
mod jobs;
mod link;
mod links;
mod probe;
pub mod report;
mod routes;
mod saved;
mod seed;

pub use links::PrinterLinks;
pub use routes::{
    add_printer, current_jobs, edit_printer, list_printers, printer_status, remove_printer,
    status_of_printers, test_printer, unpin,
};
pub use seed::seed;
