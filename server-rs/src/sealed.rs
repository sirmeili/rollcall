//! Opening the secrets that are saved in the app (ADR-0007).
//!
//! Each is sealed with AES-256-GCM, with what it is for as the associated data, so that a sealed
//! value copied to another place can't be opened there. Nothing here logs a secret or the key.

use std::fs;
use std::path::Path;

use aes_gcm::aead::{Aead, KeyInit, Payload};
use aes_gcm::{Aes256Gcm, Nonce};
use base64::Engine;
use base64::prelude::BASE64_STANDARD;

const KEY_SIZE: usize = 32;
const NONCE_SIZE: usize = 12;
const VERSION: &str = "v1:";
/// Where the key is, beside the database, when SETTINGS_KEY doesn't hold it.
const KEY_FILE: &str = "settings.key";

/// The settings key. It has no `Debug`, so it can't be logged by mistake.
pub struct SettingsKey([u8; KEY_SIZE]);

impl SettingsKey {
    /// The key in SETTINGS_KEY, else the one beside the database. None if there is neither. It
    /// is only read: the server makes it.
    pub fn read(setting: Option<&str>, database: &Path) -> Result<Option<Self>, String> {
        if let Some(text) = setting.filter(|text| !text.trim().is_empty()) {
            return Self::parse(text).map(Some);
        }
        let file = database.with_file_name(KEY_FILE);
        if !file.exists() {
            return Ok(None);
        }
        let text = fs::read_to_string(&file)
            .map_err(|error| format!("could not read {}: {error}", file.display()))?;
        Self::parse(&text).map(Some)
    }

    fn parse(text: &str) -> Result<Self, String> {
        let bytes = BASE64_STANDARD.decode(text.trim()).ok();
        bytes
            .and_then(|bytes| bytes.try_into().ok())
            .map(Self)
            .ok_or("SETTINGS_KEY must be 32 random bytes in base64".to_owned())
    }

    /// The secret in `sealed`, or None if this key doesn't open it as `purpose`.
    pub fn open(&self, purpose: &str, sealed: &str) -> Option<String> {
        let bytes = BASE64_STANDARD.decode(sealed.strip_prefix(VERSION)?).ok()?;
        let (nonce, secret) = bytes.split_at_checked(NONCE_SIZE)?;
        let nonce: [u8; NONCE_SIZE] = nonce.try_into().ok()?;
        let payload = Payload {
            msg: secret,
            aad: purpose.as_bytes(),
        };
        let cipher = Aes256Gcm::new(&self.0.into());
        let secret = cipher.decrypt(&Nonce::from(nonce), payload).ok()?;
        String::from_utf8(secret).ok()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The bytes 0 to 31.
    const KEY: &str = "AAECAwQFBgcICQoLDA0ODxAREhMUFRYXGBkaGxwdHh8=";
    /// What the Python server saved for the salt `00ff` with that key.
    const SEALED: &str = "v1:oXa9+Jm4vAs/WXj81nVsueCriN+WEcdAwIEEygHjC4w=";

    #[test]
    fn a_secret_that_python_sealed_opens_only_as_what_it_is() {
        let key = SettingsKey::parse(KEY).unwrap();
        let salt = "bambu_kdf_salt";
        assert_eq!(key.open(salt, SEALED).as_deref(), Some("00ff"));

        assert_eq!(key.open("smtp_password", SEALED), None);
        let other = SettingsKey::parse(&BASE64_STANDARD.encode([1; KEY_SIZE])).unwrap();
        assert_eq!(other.open(salt, SEALED), None);
        for broken in ["", "00ff", "v1:", "v1:AAAA", "v1:not base64", &SEALED[3..]] {
            assert_eq!(key.open(salt, broken), None, "{broken}");
        }
    }

    #[test]
    fn a_key_is_read_from_the_setting_else_from_the_file() {
        let folder = tempfile::tempdir().unwrap();
        let database = folder.path().join("rollcall.db");
        let opens = |key: Option<SettingsKey>| {
            let key = key.unwrap();
            key.open("bambu_kdf_salt", SEALED).is_some()
        };
        assert!(SettingsKey::read(None, &database).unwrap().is_none());
        assert!(opens(SettingsKey::read(Some(KEY), &database).unwrap()));

        fs::write(folder.path().join(KEY_FILE), format!("{KEY}\n")).unwrap();
        assert!(opens(SettingsKey::read(Some(" "), &database).unwrap()));

        // The message doesn't hold what is wrong.
        let mistake = SettingsKey::read(Some("c2hvcnQ="), &database).err();
        assert_eq!(
            mistake.as_deref(),
            Some("SETTINGS_KEY must be 32 random bytes in base64")
        );
    }
}
