//! The shopping list: what to buy, and why (ADR-0021).
//!
//! `list.rs` reads it, `edit.rs` has what Editors change, and `suggestions.rs` what everyone may
//! suggest. A change to the stock changes it too: a spool that arrives isn't on order any more
//! (`arrivals.rs`), and a scan can find that a product from the catalog is one that is already
//! there (`duplicates.rs`).
//!
//! The Python server still reads the list, for its print requests and its MCP tools, which can
//! also add to it (`services/shopping_list/`). A change to what both do is made in both.

pub mod arrivals;
pub mod duplicates;
mod edit;
mod from_catalog;
mod history;
mod list;
mod size;
mod suggestions;

pub use edit::{
    add_by_hand, add_ordered, bring_back, dismiss, remove_by_hand, set_on_order, set_size,
};
pub use from_catalog::product_for_color;
pub use list::{Items, Stage, get_shopping_list};
pub use suggestions::{add_suggestion, dismiss_suggestion, suggest};
