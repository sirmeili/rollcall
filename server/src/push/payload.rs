//! What a phone notification says. The phone app reads it, from Web Push and from FCM alike.

use serde::Serialize;

/// The payload's limit in bytes. A Web Push may have 4096, and encryption adds 103.
const LONGEST: usize = 3072;
const ELLIPSIS: &str = "…";

#[derive(Clone, Serialize)]
pub struct PhoneNotification {
    pub kind: String,
    pub title: String,
    pub text: String,
    /// The page of the web app that it opens.
    pub path: String,
    /// The path of a photo to show with it.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub photo: Option<String>,
}

impl PhoneNotification {
    /// The payload, as JSON. If it would be too long, the text is cut short, and then the title.
    pub fn payload(mut self) -> String {
        self.shorten(|it| &mut it.text);
        self.shorten(|it| &mut it.title);
        self.json()
    }

    /// Cut one of the texts until the payload fits, or nothing is left of it.
    fn shorten(&mut self, part: fn(&mut Self) -> &mut String) {
        loop {
            let over = self.json().len().saturating_sub(LONGEST);
            let text = part(self);
            if over == 0 || ["", ELLIPSIS].contains(&text.as_str()) {
                return;
            }
            cut(text, over);
        }
    }

    fn json(&self) -> String {
        serde_json::to_string(self).expect("texts can always be written as JSON")
    }
}

/// Take at least `over` bytes off the end, and put an ellipsis there.
fn cut(text: &mut String, over: usize) {
    let keep = text.len().saturating_sub(over + ELLIPSIS.len());
    text.truncate(text.floor_char_boundary(keep));
    text.push_str(ELLIPSIS);
}
