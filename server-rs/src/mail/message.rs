//! An email as it is sent: in plain text and in HTML, whose images are inside the message.

use lettre::Address;
use lettre::message::header::{
    ContentDisposition, ContentId, ContentType, Date, From, Headers, MIME_VERSION_1_0, MessageId,
    Subject, To,
};
use lettre::message::{Mailbox as Named, Mailboxes, MultiPart, SinglePart};
use time::OffsetDateTime;

use super::address::Mailbox;
use crate::random;

pub struct Email {
    /// An address without a name.
    pub to: String,
    pub subject: String,
    pub text: String,
    pub html: String,
    pub images: Vec<InlineImage>,
}

/// A JPEG that the HTML shows with `<img src="cid:{id}">`.
pub struct InlineImage {
    pub id: String,
    pub jpeg: Vec<u8>,
}

impl Email {
    /// The whole message. None if a line break in the subject or the name would start a header
    /// of its own, or there are no random bytes.
    pub(super) fn message(&self, from: &Mailbox, now: OffsetDateTime) -> Option<Vec<u8>> {
        if [&self.subject, &from.name]
            .iter()
            .any(|text| text.contains(['\r', '\n']))
        {
            return None;
        }
        let name = Some(from.name.clone()).filter(|name| !name.is_empty());
        let one = |name, address| Mailboxes::from(Named::new(name, as_it_is(address)));
        let (_, domain) = from.address.rsplit_once('@')?;
        let domain = if domain.is_ascii() {
            domain
        } else {
            "rollcall"
        };

        let mut headers = Headers::new();
        headers.set(From::from(one(name, &from.address)));
        headers.set(To::from(one(None, &self.to)));
        headers.set(Subject::from(self.subject.clone()));
        headers.set(Date::new(now.into()));
        headers.set(MessageId::from(format!(
            "<{}@{domain}>",
            random::token().ok()?
        )));
        headers.set(MIME_VERSION_1_0);
        Some([headers.to_string().into_bytes(), self.body().formatted()].concat())
    }

    fn body(&self) -> MultiPart {
        let both = MultiPart::alternative().singlepart(SinglePart::plain(self.text.clone()));
        let html = SinglePart::html(self.html.clone());
        if self.images.is_empty() {
            return both.singlepart(html);
        }
        let jpeg = ContentType::parse("image/jpeg").expect("this is a content type");
        let images = self.images.iter().map(|image| {
            SinglePart::builder()
                .header(jpeg.clone())
                .header(ContentDisposition::inline())
                .header(ContentId::from(format!("<{}>", image.id)))
                .body(image.jpeg.clone())
        });
        let with_images = MultiPart::related().singlepart(html);
        both.multipart(images.fold(with_images, MultiPart::singlepart))
    }
}

/// The address, also in a form that lettre doesn't take. Its form was checked when it was saved:
/// it has no spaces or line breaks.
pub fn as_it_is(address: &str) -> Address {
    let (name, domain) = address.rsplit_once('@').unwrap_or((address, ""));
    Address::new_dangerous(name, domain)
}
