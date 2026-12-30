//! Random texts that nobody can guess: tokens and the setup code.

use base64::Engine;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;

use crate::answers::Failure;

/// 43 characters that are safe in a URL and a cookie, made from 32 random bytes.
pub fn token() -> Result<String, Failure> {
    Ok(URL_SAFE_NO_PAD.encode(bytes::<32>()?))
}

pub fn bytes<const LENGTH: usize>() -> Result<[u8; LENGTH], Failure> {
    let mut bytes = [0; LENGTH];
    getrandom::fill(&mut bytes).map_err(|error| Failure::broken("random bytes", error))?;
    Ok(bytes)
}

/// One of `letters`, each as likely as the next.
pub fn letter(letters: &[u8]) -> Result<char, Failure> {
    loop {
        let [byte] = bytes()?;
        // A byte past the last whole round of letters would favour the first ones.
        let rounds = 256 / letters.len();
        if usize::from(byte) < rounds * letters.len() {
            return Ok(char::from(letters[usize::from(byte) % letters.len()]));
        }
    }
}
