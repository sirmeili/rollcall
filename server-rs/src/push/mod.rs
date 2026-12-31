//! Phone notifications (ADR-0022): how a phone registers for them (`routes.rs`,
//! `registration.rs`), what one says (`payload.rs`), and the list of those to send
//! (`sender.rs`). One goes through Web Push (`web_push.rs`, signed with the keys in `keys.rs`)
//! or through FCM (`fcm.rs`, with the project in `firebase.rs`), whichever the phone registered.
//!
//! ```ignore
//! let payload = notification.payload();
//! app.push.send_later([Push { phone, payload }]);   // in the background, tried again if it fails
//! app.push.send_now(&push).await;                   // once, and says what became of it
//! ```
//!
//! No log or answer has the private key, an access token, or where a phone is reached.

mod base64url;
mod fcm;
mod firebase;
mod keys;
mod payload;
mod registration;
mod routes;
mod sender;
mod stale;
mod transport;
mod web_push;

pub use keys::VapidKeys;
pub use payload::PhoneNotification;
pub(crate) use routes::{get_config, register, remove, send_test};
pub use sender::{Outcome, Push, PushSender};

/// How long a push service keeps a message for a phone that is off.
const WEEK_IN_SECONDS: u32 = 7 * 24 * 3600;
