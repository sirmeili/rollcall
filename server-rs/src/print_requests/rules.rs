//! What a requester sends for a request, and the rules for it. Whatever is wrong is told at once,
//! field by field.

use std::net::Ipv6Addr;

use jiff::civil::Date;
use uuid::Uuid;

use super::choices::Wanted;
use super::status::Priority;
use crate::answers::Failure;
use crate::fields::{Fields, choice, text};
use crate::spaces::without_spaces;
use crate::values::{date, number, uuid};

const MOST_CHOICES: usize = 20;

/// A new request, or all of one again to change it.
pub struct Sent {
    pub title: String,
    pub notes: String,
    pub quantity: i64,
    pub needed_by: Option<Date>,
    pub priority: Priority,
    pub link: Option<String>,
    pub choices: Vec<Wanted>,
    /// A model file that was uploaded for it.
    pub upload: Option<Uuid>,
    /// The collection it is to be in. The outer None: nothing was said about it.
    pub collection: Option<Option<i64>>,
}

/// The fields of a request, without the spaces around the texts. The caller asks for any others
/// before `finish`.
pub fn read(fields: &mut Fields) -> Result<Option<Sent>, Failure> {
    let title = fields.required("title", text(0, 120));
    let notes = fields.or_default("notes", String::new(), text(0, 2000));
    let quantity = fields.or_default("quantity", 1, number);
    let needed_by = fields.optional("needed_by", date);
    let priority = fields.or_default("priority", Priority::Normal, choice);
    let link = fields.optional("link", text(0, 2000));
    let choices = fields.required_list("choices", MOST_CHOICES, read_choice)?;
    let upload = fields.optional("upload_id", uuid);
    let has_collection = fields.has("collection_id");
    let collection = fields.optional("collection_id", number);
    let sent = || {
        let link = link.as_deref().map(without_spaces);
        Some(Sent {
            title: without_spaces(&title?).to_owned(),
            notes: without_spaces(&notes?).to_owned(),
            quantity: quantity?,
            needed_by,
            priority: priority?,
            link: link.filter(|link| !link.is_empty()).map(str::to_owned),
            choices,
            upload,
            collection: has_collection.then_some(collection),
        })
    };
    Ok(sent())
}

fn read_choice(mut fields: Fields) -> Result<Wanted, Failure> {
    let product = fields.optional("product_id", number);
    let color = fields.optional("catalog_color", text(0, 36));
    let note = fields.or_default("note", String::new(), text(0, 80));
    let model_filament = fields.optional("model_filament", number);
    let wanted = || {
        Some(Wanted {
            product,
            color,
            note: without_spaces(&note?).to_owned(),
            model_filament,
        })
    };
    fields.finish_if(wanted, |wanted| {
        if wanted.product.is_some() == wanted.color.is_some() {
            Err("give a product_id or a catalog_color, not both")
        } else {
            Ok(())
        }
    })
}

/// What is wrong with the fields, apart from the filaments. `has_file` is whether the request
/// will have a model file that is there.
pub fn problems(sent: &Sent, today: Date, has_file: bool) -> Vec<(&'static str, &'static str)> {
    let mut problems = Vec::new();
    if sent.title.is_empty() {
        problems.push(("title", "Enter a title."));
    }
    if !(1..=100).contains(&sent.quantity) {
        problems.push(("quantity", "Enter a quantity from 1 to 100."));
    }
    if sent.needed_by.is_some_and(|day| day < today) {
        let why = "Needed by can't be in the past. Pick today or later, or leave it empty.";
        problems.push(("needed_by", why));
    }
    if sent.link.as_deref().is_some_and(|link| !is_web_link(link)) {
        let why = "Enter a link that starts with http:// or https://.";
        problems.push(("link", why));
    }
    if !has_file && sent.link.is_none() && sent.notes.is_empty() {
        let why = "Add a file or a link, or say in the notes where the model is.";
        problems.push(("notes", why));
    }
    problems
}

/// Whether it is an address on the web with a host, as Python's `urlsplit` reads it. The link is
/// only shown to people: the server never opens it.
fn is_web_link(link: &str) -> bool {
    let link = link.trim_start_matches(|c: char| c <= ' ');
    let link = link.replace(['\t', '\r', '\n'], "");
    let Some((scheme, rest)) = link.split_once(':') else {
        return false;
    };
    let is_web = ["http", "https"]
        .iter()
        .any(|it| scheme.eq_ignore_ascii_case(it));
    let Some(rest) = rest.strip_prefix("//").filter(|_| is_web) else {
        return false;
    };
    let place = rest.split(['/', '?', '#']).next().unwrap_or_default();
    let host = place.rsplit('@').next().unwrap_or_default();
    let host = match (host.split_once('['), place.contains(['[', ']'])) {
        // An IPv6 address.
        (Some((_, address)), _) => {
            let address = address.split_once(']').map(|(address, _)| address);
            address.filter(|address| address.parse::<Ipv6Addr>().is_ok())
        }
        // Half of a pair of brackets.
        (None, true) => None,
        (None, false) => host.split(':').next(),
    };
    host.is_some_and(|host| !host.is_empty())
}

#[cfg(test)]
mod tests {
    use rstest::rstest;

    use super::is_web_link;

    // What Python 3.12 says of the same links.
    #[rstest]
    #[case("https://example.com/lamp.3mf", true)]
    #[case("HTTP://example.com", true)]
    #[case("http://me:secret@example.com:8080?a=b", true)]
    #[case("http://[::1]:80/", true)]
    #[case("ht\ntp://example.com", true)]
    #[case("http:example.com", false)]
    #[case("http:///lamp", false)]
    #[case("http://:80", false)]
    #[case("http://me@", false)]
    #[case("ftp://example.com", false)]
    #[case("javascript:alert(1)", false)]
    #[case("example.com", false)]
    // Python can't read these at all.
    #[case("http://[]/", false)]
    #[case("http://[lamp]/", false)]
    #[case("http://[::1", false)]
    #[case("http://::1]", false)]
    fn a_link_is_to_a_place_on_the_web(#[case] link: &str, #[case] expected: bool) {
        assert_eq!(is_web_link(link), expected);
    }
}
