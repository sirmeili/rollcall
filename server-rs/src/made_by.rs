//! Who made or changed something, as the API names them.

/// The user, or else the machine token. A record with neither was made by the admin token, or by
/// a machine token before those were recorded.
pub fn made_by(user: Option<&str>, token: Option<&str>) -> String {
    user.or(token).unwrap_or("a token").to_owned()
}
