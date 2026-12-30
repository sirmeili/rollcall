//! Hashes of tokens. The database and the settings in memory hold only these, not the tokens.

use sha2::{Digest, Sha256};

/// A token's SHA-256 hash, in hexadecimal as the database has it.
pub type Hash = String;

pub fn hash(token: &str) -> Hash {
    Sha256::digest(token.as_bytes())
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect()
}
