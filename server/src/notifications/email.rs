//! A notification as an email. All have the same form: what happened, more about it, a link to the
//! page it is about, and where to turn it off.

use super::Notification;
use crate::answers::Failure;
use crate::mail::{Email, InlineImage};
use crate::random;

const FOOTER: &str = "You can change these on your Account page.";

/// Without `public_url` there is no link.
pub fn compose(
    notification: &Notification,
    to: String,
    public_url: Option<&str>,
) -> Result<Email, Failure> {
    let sentence = &notification.sentence;
    let mut text = vec![sentence.clone()];
    let mut html = format!("<p>{}</p>", escaped(sentence));
    if !notification.details.is_empty() {
        let details = &notification.details;
        let lines: Vec<String> = details
            .iter()
            .map(|(label, value)| format!("{label}: {value}"))
            .collect();
        text.push(lines.join("\n"));
        let lines: Vec<String> = details
            .iter()
            .map(|(label, value)| format!("<strong>{label}:</strong> {}", escaped(value)))
            .collect();
        html += &format!("<p>{}</p>", lines.join("<br>"));
    }
    let mut images = Vec::new();
    for photo in &notification.photos {
        let id = format!("photo.{}@rollcall", random::token()?);
        let number = images.len() + 1;
        html += &format!(
            r#"<p><img src="cid:{id}" alt="Photo {number} of your print" style="max-width: 100%; height: auto;"></p>"#
        );
        let jpeg = photo.clone();
        images.push(InlineImage { id, jpeg });
    }
    if let Some(public_url) = public_url {
        let link = format!("{public_url}{}", notification.path);
        let link_text = notification.link_text;
        text.push(format!("{link_text}: {link}"));
        let (link, link_text) = (escaped(&link), escaped(link_text));
        html += &format!(r#"<p><a href="{link}">{link_text}</a></p>"#);
    }
    text.push(FOOTER.to_owned());
    html += &format!("<p>{}</p>", escaped(FOOTER));
    Ok(Email {
        to,
        subject: notification.subject.clone(),
        text: text.join("\n\n") + "\n",
        html: format!("<!doctype html><html><body>{html}</body></html>\n"),
        images,
    })
}

/// Names come from people and tags, so none may become HTML.
fn escaped(text: &str) -> String {
    let mut html = String::new();
    for character in text.chars() {
        match character {
            '&' => html += "&amp;",
            '<' => html += "&lt;",
            '>' => html += "&gt;",
            '"' => html += "&quot;",
            '\'' => html += "&#x27;",
            other => html.push(other),
        }
    }
    html
}
