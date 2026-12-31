//! Telling people that something happened, by email and on their phones.
//!
//! ```ignore
//! change.commit().await?;
//! notifications::send(&app, &suggested(&caller, &name, spools)).await;
//! ```
//!
//! A notification says it once for every channel. `recipients.rs` decides who is told, `email.rs`
//! writes the email, and `phone.rs` finds the phones. To add a kind, add a function that makes its
//! `Notification`, like the one in `suggestion.rs`. Those about print requests are in
//! `print_requests/notices.rs`.
//!
//! The kinds that aren't here yet are still sent by the Python server (`notifications/`).

mod email;
mod phone;
mod recipients;
mod stock;
mod suggestion;

use crate::accounts::notifications::{Channel, Kind};
use crate::answers::Failure;
use crate::app::App;
use crate::app_settings::{EMAIL, read_group};
use crate::push::Push;

pub use stock::{almost_gone, low_stock, nearly_out};
pub use suggestion::suggested;

pub struct Notification {
    pub kind: Kind,
    /// The email's subject, and the title on a phone: one line.
    pub subject: String,
    /// What happened: the email's first line, and the text on a phone.
    pub sentence: String,
    /// The page of the web app that it is about.
    pub path: String,
    /// What the link to it says, in an email.
    pub link_text: &'static str,
    /// More about it, each with its label. Only emails have these.
    pub details: Vec<(&'static str, String)>,
    /// Photos to show in the email: JPEGs.
    pub photos: Vec<Vec<u8>>,
    /// The path of the photo that a phone shows.
    pub phone_photo: Option<String>,
    /// The user who did it, who isn't told.
    pub actor: Option<i64>,
    /// Only this user may be told, because it is about their own print request. None: everyone
    /// who chose to be.
    pub requester: Option<i64>,
}

/// Tell everyone who is to be told, in the background. Do this after the change is committed: it
/// never fails because of this.
pub async fn send(app: &App, notification: &Notification) {
    if let Err(failure) = try_to_send(app, notification).await {
        eprintln!("rollcall: a notification couldn't be made: {failure:?}");
    }
}

async fn try_to_send(app: &App, notification: &Notification) -> Result<(), Failure> {
    let mut database = app.database.connections().acquire().await?;
    let on_phones = recipients::told(&mut database, notification, Channel::Phone).await?;
    let phones = phone::phones_of(&mut database, &on_phones).await?;
    let by_email = recipients::told(&mut database, notification, Channel::Email).await?;
    drop(database);

    if app.mail.is_on().await? {
        // Only this setting says where the app is. The address that a client used could be one
        // that somebody made up.
        let settings = read_group(EMAIL, &app.database, &app.settings).await?;
        let mut settings = settings.into_iter();
        let public_url = settings.find(|setting| setting.definition.key == "public_url");
        let public_url = public_url.and_then(|setting| setting.value);
        let addresses = by_email.into_iter().filter_map(|person| person.email);
        let emails: Vec<_> = addresses
            .map(|to| email::compose(notification, to, public_url.as_deref()))
            .collect::<Result<_, _>>()?;
        app.mail.send_later(emails);
    }
    let payload = phone::payload(notification);
    app.push.send_later(phones.into_iter().map(|phone| Push {
        phone,
        payload: payload.clone(),
    }));
    Ok(())
}
