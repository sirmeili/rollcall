//! Sealing the secrets that are saved in the app (ADR-0007), so the database alone gives none
//! away. The Python server seals and opens them in the same way (`app_settings/crypto.py`).

use std::fmt;
use std::io::ErrorKind;

use aes_gcm::aead::{Aead, KeyInit, Payload};
use aes_gcm::{Aes256Gcm, Nonce};
use base64::Engine;
use base64::engine::general_purpose::STANDARD;

use crate::answers::Failure;
use crate::random;
use crate::settings::Settings;

/// Says how the value was sealed, so it can be done differently one day.
const VERSION: &str = "v1:";
/// Beside the database, unless SETTINGS_KEY is set. The Python server makes it when it starts.
const KEY_FILE: &str = "settings.key";

/// What SETTINGS_KEY holds. It isn't checked until it is used: the Python server does that when it
/// starts, and ends if it is no key.
#[derive(Clone)]
pub struct KeySetting(pub String);

pub struct Key([u8; 32]);

impl Key {
    /// From 32 bytes in base64.
    fn parse(text: &str) -> Option<Self> {
        let key = STANDARD.decode(text.trim()).ok()?;
        Some(Self(key.try_into().ok()?))
    }

    /// SETTINGS_KEY, or what is in the key file.
    pub fn of(settings: &Settings) -> Result<Self, Failure> {
        if let Some(KeySetting(text)) = &settings.settings_key {
            return Self::parse(text)
                .ok_or_else(|| Failure::broken("SETTINGS_KEY", "it isn't 32 bytes in base64"));
        }
        let file = settings.database.with_file_name(KEY_FILE);
        match std::fs::read_to_string(file) {
            Ok(text) => Self::parse(&text)
                .ok_or_else(|| Failure::broken(KEY_FILE, "it doesn't hold a usable key")),
            // At the very first start, for a moment.
            Err(error) if error.kind() == ErrorKind::NotFound => Err(Failure::Starting),
            Err(error) => Err(Failure::broken(KEY_FILE, error)),
        }
    }

    /// The text to store for the setting `name`. The name is sealed with it, so it can't be
    /// moved to another setting.
    pub fn seal(&self, name: &str, value: &str) -> Result<String, Failure> {
        let nonce: [u8; 12] = random::bytes()?;
        let payload = Payload {
            msg: value.as_bytes(),
            aad: name.as_bytes(),
        };
        let sealed = Aes256Gcm::new(&self.0.into())
            .encrypt(&Nonce::from(nonce), payload)
            .map_err(|error| Failure::broken("sealing a setting", error))?;
        let sealed = [nonce.as_slice(), &sealed].concat();
        Ok(format!("{VERSION}{}", STANDARD.encode(sealed)))
    }
}

/// Never the key itself, so it can't end up in a log.
impl fmt::Debug for KeySetting {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str("KeySetting")
    }
}
