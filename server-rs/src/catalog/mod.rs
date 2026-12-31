//! The catalog: Bambu Lab's filament lines and their colors (ADR-0016). It is a copy of two files:
//! the Open Filament Database's (OFDB's) export, and BambuStudio's list of the codes that the tags
//! have for the colors.
//!
//! `read.rs` is what the Catalog page shows. A sync (`sync.rs`) downloads both files
//! (`download.rs`), reads them (`export.rs` and `color_codes.rs`) and replaces the copy
//! (`store.rs`). `schedule.rs` starts one every day or week, and an Admin can with Refresh now.
//!
//! What says which product is which color is in `products/links.rs`.

mod color_codes;
mod download;
mod export;
mod read;
mod schedule;
mod store;
mod sync;

pub use read::{BambuCodes, get_catalog, saved_store_address};
pub use schedule::CatalogSchedule;
pub use sync::{CatalogSync, get_sync_status, refresh_now};
