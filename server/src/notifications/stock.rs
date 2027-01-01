//! A product went low on stock, or a spool in an AMS is nearly out or almost gone: the database
//! poll saw it (`poll.rs`).

use percent_encoding::{AsciiSet, NON_ALPHANUMERIC, utf8_percent_encode};

use super::Notification;
use crate::accounts::notifications::Kind;
use crate::inventory::Summary;
use crate::poll::AmsSpool;

/// What Python's `quote(text, safe='')` leaves as it is.
const UNRESERVED: &AsciiSet = &NON_ALPHANUMERIC
    .remove(b'_')
    .remove(b'.')
    .remove(b'-')
    .remove(b'~');

fn about(
    kind: Kind,
    subject: String,
    sentence: String,
    path: String,
    link: &'static str,
) -> Notification {
    Notification {
        kind,
        subject,
        sentence,
        path,
        link_text: link,
        details: Vec::new(),
        photos: Vec::new(),
        phone_photo: None,
        actor: None,
        requester: None,
    }
}

/// About Inventory, searched for the product. It says how many spools are on order, which never
/// stops it, so a late or lost order isn't hidden.
pub fn low_stock(product: &Summary) -> Notification {
    let name = &product.product.display_name;
    let sealed = product.counts.sealed;
    let plural = if sealed == 1 { "" } else { "s" };
    let mut sentence = format!("{name} is low: {sealed} Sealed spool{plural} left.");
    match product.on_order {
        1 => sentence.push_str(" 1 spool is on order but isn't in stock yet."),
        more if more > 1 => {
            sentence.push_str(&format!(
                " {more} spools are on order but aren't in stock yet."
            ));
        }
        _ => {}
    }
    let path = format!("/?q={}", utf8_percent_encode(name, UNRESERVED));
    let subject = format!("Low stock: {name}");
    about(Kind::LowStock, subject, sentence, path, "Open Inventory")
}

pub fn nearly_out(spool: &AmsSpool) -> Notification {
    let (product, slot, left) = (&spool.product, &spool.slot, spool.remaining_pct);
    about(
        Kind::NearlyOut,
        format!("Nearly out: {product} in {slot}"),
        format!("{product} in {slot} has about {left}% left."),
        format!("/spools/{}", spool.id),
        "Open the spool",
    )
}

pub fn almost_gone(spool: &AmsSpool) -> Notification {
    let (product, slot, left) = (&spool.product, &spool.slot, spool.remaining_pct);
    about(
        Kind::AlmostGone,
        format!("Almost gone: {product} in {slot}"),
        format!("{product} in {slot} has about {left}% left and will soon run out."),
        format!("/spools/{}", spool.id),
        "Open the spool",
    )
}
