//! A notification as an email. All have the same form: what happened, a link to the page it is
//! about, and where to turn it off.

use super::Notification;
use crate::mail::Email;

const FOOTER: &str = "You can change these on your Account page.";

/// Without `public_url` there is no link.
pub fn compose(notification: &Notification, to: String, public_url: Option<&str>) -> Email {
    let sentence = &notification.sentence;
    let mut text = vec![sentence.clone()];
    let mut html = format!("<p>{}</p>", escaped(sentence));
    if let Some(public_url) = public_url {
        let link = format!("{public_url}{}", notification.path);
        let link_text = notification.link_text;
        text.push(format!("{link_text}: {link}"));
        let (link, link_text) = (escaped(&link), escaped(link_text));
        html += &format!(r#"<p><a href="{link}">{link_text}</a></p>"#);
    }
    text.push(FOOTER.to_owned());
    html += &format!("<p>{}</p>", escaped(FOOTER));
    Email {
        to,
        subject: notification.subject.clone(),
        text: text.join("\n\n") + "\n",
        html: format!("<!doctype html><html><body>{html}</body></html>\n"),
        images: Vec::new(),
    }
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
