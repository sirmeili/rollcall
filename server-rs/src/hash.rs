//! Hashes of tokens and files. The database and the settings in memory hold only a token's hash,
//! not the token.

use sha2::{Digest, Sha256};

/// A token's SHA-256 hash, in hexadecimal as the database has it.
pub type Hash = String;

pub fn hash(token: &str) -> Hash {
    hash_bytes(token.as_bytes())
}

/// The same of any bytes, such as a file's.
pub fn hash_bytes(bytes: &[u8]) -> Hash {
    Sha256::digest(bytes)
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect()
}
