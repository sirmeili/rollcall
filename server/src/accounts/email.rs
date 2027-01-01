//! Email addresses. Only their form is checked: nothing is sent to find out whether one works.

use super::rules::invalid;
use crate::answers::Failure;
use crate::spaces::{is_space, without_spaces};

const LONGEST: usize = 254;

/// The address to store. None for an empty one, which clears it.
pub fn stored_address(address: Option<&str>) -> Result<Option<String>, Failure> {
    let address = without_spaces(address.unwrap_or_default());
    if address.is_empty() {
        return Ok(None);
    }
    if !is_address(address) {
        return Err(invalid(
            "use an email address like name@example.com, at most 254 characters",
        ));
    }
    Ok(Some(address.to_owned()))
}

/// Whether an address could be one that email is sent to.
pub fn is_address(address: &str) -> bool {
    address.chars().count() <= LONGEST && has_the_form(address)
}

/// Something, one `@`, and a domain of at least two parts with a dot between them.
fn has_the_form(address: &str) -> bool {
    let Some((name, domain)) = address.split_once('@') else {
        return false;
    };
    let parts: Vec<&str> = domain.split('.').collect();
    !address.contains(is_space)
        && !name.is_empty()
        && !domain.contains('@')
        && parts.len() >= 2
        && parts.iter().all(|part| !part.is_empty())
}
