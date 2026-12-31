//! How the camera was held. It stores a picture as its sensor saw it, and says beside it how to
//! turn it. The copies have no such note, so they are turned.

use std::sync::LazyLock;

use regex::Regex;

/// The numbers that Exif has for it. Also those for a mirrored picture, which no camera makes.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub enum Held {
    #[default]
    Upright,
    Mirrored,
    UpsideDown,
    MirroredUpsideDown,
    MirroredLeft,
    Left,
    MirroredRight,
    Right,
}

const ORIENTATION: u16 = 0x0112;
/// Both are whole numbers, of two and of four bytes.
const SHORT: u16 = 3;
const LONG: u16 = 4;

impl Held {
    fn of(number: u32) -> Self {
        match number {
            2 => Self::Mirrored,
            3 => Self::UpsideDown,
            4 => Self::MirroredUpsideDown,
            5 => Self::MirroredLeft,
            6 => Self::Left,
            7 => Self::MirroredRight,
            8 => Self::Right,
            _ => Self::Upright,
        }
    }

    /// Whether the picture's width becomes its height.
    pub fn is_on_its_side(self) -> bool {
        matches!(
            self,
            Self::MirroredLeft | Self::Left | Self::MirroredRight | Self::Right
        )
    }

    /// From Exif data, which has the form of a TIFF file. None: it doesn't say.
    pub fn in_exif(exif: &[u8]) -> Option<Self> {
        let exif = exif.strip_prefix(b"Exif\0\0").unwrap_or(exif);
        let little_endian = match exif.get(..4)? {
            b"II\x2a\0" => true,
            b"MM\0\x2a" => false,
            _ => return None,
        };
        let short = |at: usize| {
            let bytes = exif.get(at..at.checked_add(2)?)?.try_into().ok()?;
            Some(if little_endian {
                u16::from_le_bytes(bytes)
            } else {
                u16::from_be_bytes(bytes)
            })
        };
        let long = |at: usize| {
            let bytes = exif.get(at..at.checked_add(4)?)?.try_into().ok()?;
            Some(if little_endian {
                u32::from_le_bytes(bytes)
            } else {
                u32::from_be_bytes(bytes)
            })
        };
        // The number of fields, and then 12 bytes for each: its number, its type, how many
        // values it has, and the value.
        let fields = usize::try_from(long(4)?).ok()?;
        for number in 0..usize::from(short(fields)?) {
            let field = fields.checked_add(2 + 12 * number)?;
            if short(field)? != ORIENTATION {
                continue;
            }
            let value = field.checked_add(8)?;
            return match short(field.checked_add(2)?)? {
                SHORT => short(value).map(|number| Self::of(number.into())),
                LONG => long(value).map(Self::of),
                _ => None,
            };
        }
        None
    }

    /// From XMP, which is XML. Some programs write only that.
    pub fn in_xmp(xmp: &str) -> Option<Self> {
        static ORIENTATION: LazyLock<Regex> = LazyLock::new(|| {
            Regex::new(r#"tiff:Orientation(?:="|>)([0-9])"#).expect("it is always the same")
        });
        let found = ORIENTATION.captures(xmp)?;
        found[1].parse().ok().map(Self::of)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// One field with this type and value.
    fn exif(kind: u8, value: [u8; 4]) -> Vec<u8> {
        let mut exif = b"MM\0\x2a\0\0\0\x08\0\x01\x01\x12\0".to_vec();
        exif.extend([kind, 0, 0, 0, 1]);
        exif.extend(value);
        exif
    }

    #[test]
    fn exif_says_it_in_either_byte_order() {
        assert_eq!(Held::in_exif(&exif(3, [0, 6, 0, 0])), Some(Held::Left));
        assert_eq!(
            Held::in_exif(&exif(4, [0, 0, 0, 3])),
            Some(Held::UpsideDown)
        );
        let little = b"Exif\0\0II\x2a\0\x08\0\0\0\x01\0\x12\x01\x03\0\x01\0\0\0\x08\0\0\0";
        assert_eq!(Held::in_exif(little), Some(Held::Right));
        // A number that means nothing.
        assert_eq!(Held::in_exif(&exif(3, [1, 6, 0, 0])), Some(Held::Upright));
        assert_eq!(Held::in_exif(&exif(2, [6; 4])), None);
    }

    /// It comes from anyone, so it can say anything.
    #[test]
    fn broken_exif_says_nothing() {
        let whole = exif(3, [0, 6, 0, 0]);
        for length in 0..whole.len() - 2 {
            assert_eq!(Held::in_exif(&whole[..length]), None, "{length}");
        }
        assert_eq!(Held::in_exif(b"MM\0\x2a\xff\xff\xff\xff\xff\xff"), None);
    }
}
