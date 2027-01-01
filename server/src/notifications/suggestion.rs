//! Somebody suggested something for the shopping list. Editors are told.

use super::Notification;
use crate::accounts::notifications::Kind;
use crate::callers::Caller;

/// `name` is the product's, or the catalog color's with its filament line.
pub fn suggested(caller: &Caller, name: &str, spools: i64) -> Notification {
    let plural = if spools == 1 { "" } else { "s" };
    let what = format!("{spools} spool{plural} of {name} for the shopping list.");
    let (subject, sentence) = match caller {
        Caller::User(user) => (
            format!("New suggestion from {}: {name}", user.username),
            format!("{} suggested {what}", user.username),
        ),
        // A token acts for no user.
        _ => (
            format!("New suggestion: {name}"),
            format!("Someone suggested {what}"),
        ),
    };
    Notification {
        kind: Kind::Suggestion,
        subject,
        sentence,
        path: "/shopping-list".to_owned(),
        link_text: "Open the shopping list",
        details: Vec::new(),
        photos: Vec::new(),
        phone_photo: None,
        actor: caller.user_id(),
        requester: None,
    }
}
