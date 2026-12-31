//! Sending email (ADR-0021): what a message is (`message.rs`), the list of those to send
//! (`sender.rs`), and the mail server (`smtp.rs`), which the saved settings name
//! (`settings.rs`).
//!
//! ```ignore
//! app.mail.send_later(emails);            // in the background, tried again if it fails
//! app.mail.send_now(&email).await?;       // once, and says what went wrong
//! ```
//!
//! An error is a sentence for the Settings page. It never has the password, or the mail server's
//! own words.

mod address;
mod message;
mod routes;
mod sender;
mod settings;
mod smtp;

pub use address::Mailbox;
pub use message::{Email, InlineImage};
pub(crate) use routes::{get_status, send_test_email};
pub use sender::{MailError, MailSender};
pub use settings::Security;
