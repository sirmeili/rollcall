//! The keys of a Bambu tag's 16 sectors.
//!
//! Each sector's key A comes from the tag's 4-byte UID by HKDF-SHA256, with the published
//! key-derivation constant as the salt. The constant is a setting (BAMBU_KDF_SALT), and is never
//! in the repository. The server works keys out only to check that constant against a saved dump;
//! it never sends, logs or prints one.

use hkdf::Hkdf;
use sha2::Sha256;

use super::blocks::{BLOCK_SIZE, BLOCKS_PER_SECTOR, check_size};

pub const SECTORS: usize = 16;
pub const KEY_SIZE: usize = 6;
const KEY_A: &[u8] = b"RFID-A\0";

pub type Key = [u8; KEY_SIZE];

pub fn sector_keys(uid: &[u8], salt: &[u8]) -> Vec<Key> {
    let mut bytes = [0; SECTORS * KEY_SIZE];
    Hkdf::<Sha256>::new(Some(salt), uid)
        .expand(KEY_A, &mut bytes)
        .expect("HKDF gives up to 8160 bytes");
    let (keys, _) = bytes.as_chunks();
    keys.to_vec()
}

/// How many of the 16 keys in a whole tag image the salt gives.
pub fn matching_keys(image: &[u8], salt: &[u8]) -> Result<usize, String> {
    check_size(image)?;
    let (sectors, _) = image.as_chunks::<{ BLOCKS_PER_SECTOR * BLOCK_SIZE }>();
    let matching = sectors
        .iter()
        .zip(sector_keys(&image[..4], salt))
        .filter(|(sector, key)| {
            let trailer = &sector[(BLOCKS_PER_SECTOR - 1) * BLOCK_SIZE..];
            trailer.starts_with(key)
        });
    Ok(matching.count())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::decoder::SyntheticTag;

    /// Made up: the real one is never in the repository.
    const SALT: [u8; 16] = [0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15];

    const FIRST: Key = [0xaf, 0x35, 0x20, 0xb7, 0xbd, 0xb2];
    const LAST: Key = [0xdd, 0xd4, 0x1d, 0x0b, 0x26, 0x21];

    /// The first and last keys the Python server's `sector_keys` gave for this UID and salt.
    #[test]
    fn the_keys_are_the_ones_the_python_server_gave() {
        let keys = sector_keys(&[1, 2, 3, 4], &SALT);

        assert_eq!(keys.len(), 16);
        assert_eq!(keys[0], FIRST);
        assert_eq!(keys[15], LAST);
    }

    #[test]
    fn it_counts_the_keys_that_the_salt_gives() {
        let tag = SyntheticTag::default();
        let image = tag.image(Some(&SALT)).unwrap();
        let mut one_changed = image.clone();
        one_changed[7 * BLOCK_SIZE] ^= 1;

        assert_eq!(matching_keys(&image, &SALT), Ok(16));
        assert_eq!(matching_keys(&one_changed, &SALT), Ok(15));
        assert_eq!(matching_keys(&image, &[0; 16]), Ok(0));
        assert_eq!(matching_keys(&tag.image(None).unwrap(), &SALT), Ok(0));
        assert!(matching_keys(&image[..10], &SALT).is_err());
    }
}
