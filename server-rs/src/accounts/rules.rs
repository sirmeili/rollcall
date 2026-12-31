//! What a username and a password must be like. `rc-admin` has the same rules
//! (`services/accounts.py`), for as long as it is Python's.

use axum::http::StatusCode;

use crate::answers::Failure;
use crate::spaces::without_spaces;

pub const USERNAME_RULE: &str = "usernames are 3 to 32 characters: letters, digits, '.', '_' or \
     '-', starting with a letter or digit";
pub const PASSWORD_RULE: &str = "passwords must be 12 to 256 characters";
pub const TAKEN: &str = "that username is taken";

/// The username as it is stored: in lower case, so it is the same in any case.
pub fn stored_username(username: &str) -> String {
    without_spaces(username).to_lowercase()
}

/// Whether a username as it is stored follows the rule.
pub fn is_good_username(username: &str) -> bool {
    let is_plain = |c: char| c.is_ascii_lowercase() || c.is_ascii_digit();
    (3..=32).contains(&username.len())
        && username.starts_with(is_plain)
        && username.chars().all(|c| is_plain(c) || "._-".contains(c))
}

pub fn is_good_password(password: &str) -> bool {
    (12..=256).contains(&password.chars().count())
}

pub fn check_password(password: &str) -> Result<(), Failure> {
    if is_good_password(password) {
        Ok(())
    } else {
        Err(invalid(PASSWORD_RULE))
    }
}

/// The refusal of a value that breaks a rule.
pub fn invalid(rule: &'static str) -> Failure {
    Failure::Refused(StatusCode::UNPROCESSABLE_ENTITY, rule)
}
