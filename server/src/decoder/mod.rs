//! Bambu Lab RFID tags: reading them, and making synthetic ones.
//!
//! ```
//! use rollcall::decoder::{SyntheticTag, decode};
//!
//! let blocks = SyntheticTag::default().data_blocks()?;
//! assert_eq!(decode(&blocks)?.detailed_filament_type, "PLA Basic");
//! # Ok::<(), Box<dyn std::error::Error>>(())
//! ```
//!
//! Field offsets follow the Bambu Research Group's RFID Tag Guide (BambuLabRfid.md). All numbers
//! are little-endian. Decoding is pure: the same blocks always give the same record.

mod blocks;
mod hex;
mod keys;
mod record;
mod synthetic;

use std::fmt::{self, Display};

use time::{Date, Month, PrimitiveDateTime, Time};

use blocks::{BLOCK_SIZE, Block, DATA_BLOCKS, data_index};
pub use blocks::{IMAGE_SIZE, strip_trailers};
pub use hex::{from_hex, read_salt, to_hex};
pub use keys::{SECTORS, matching_keys};
pub use record::TagRecord;
pub use synthetic::SyntheticTag;

/// Stored with each record, so that records from an older decoder can be found.
pub const DECODER_VERSION: i64 = 1;

const SECOND_COLOR_FORMAT: u16 = 2;

/// Why the blocks aren't a readable Bambu Lab tag. It never holds what is on the tag.
#[derive(Debug, PartialEq)]
pub struct DecodeError(String);

impl Display for DecodeError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(&self.0)
    }
}

impl std::error::Error for DecodeError {}

/// Read the 48 data blocks a scanner sends, in hexadecimal and without the sector trailers.
pub fn decode<Text: AsRef<str>>(blocks: &[Text]) -> Result<TagRecord, DecodeError> {
    let blocks = parse(blocks)?;
    let block = |absolute: usize| &blocks[data_index(absolute)];

    let (variant_id, material_id) = block(1).split_at(8);
    let material_id = text(material_id);
    if material_id.is_empty() {
        return Err(DecodeError("tag has no material ID".to_owned()));
    }
    let tray_uid = block(9);
    if tray_uid.iter().all(|byte| *byte == 0) {
        return Err(DecodeError("tag has no tray UID".to_owned()));
    }

    let (color, temperatures) = (block(5), block(6));
    Ok(TagRecord {
        decoder_version: DECODER_VERSION,
        tag_uid: to_hex(&block(0)[..4]),
        tray_uid: to_hex(tray_uid),
        material_id,
        variant_id: text(variant_id),
        filament_type: text(block(2)),
        detailed_filament_type: text(block(4)),
        color_rgba: to_hex(&color[..4]),
        second_color_rgba: second_color(block(16)),
        spool_weight_g: number(color, 4),
        filament_diameter_mm: decimal(color, 8),
        nozzle_diameter_mm: decimal(block(8), 12),
        spool_width_mm: unless_zero(number(block(10), 4)).map(|width| f64::from(width) / 100.0),
        filament_length_m: unless_zero(number(block(14), 4)),
        drying_temp_c: number(temperatures, 0),
        drying_time_h: number(temperatures, 2),
        bed_temp_type: number(temperatures, 4),
        bed_temp_c: number(temperatures, 6),
        max_hotend_temp_c: number(temperatures, 8),
        min_hotend_temp_c: number(temperatures, 10),
        production_date: production_date(&text(block(12))),
    })
}

fn parse<Text: AsRef<str>>(blocks: &[Text]) -> Result<Vec<Block>, DecodeError> {
    if blocks.len() != DATA_BLOCKS {
        let count = blocks.len();
        return Err(DecodeError(format!(
            "expected {DATA_BLOCKS} data blocks, got {count}"
        )));
    }
    let parse_one = |(number, block): (usize, &Text)| {
        let bytes = from_hex(block.as_ref())
            .map_err(|_| DecodeError(format!("data block {number} is not hex")))?;
        let size = bytes.len();
        Block::try_from(bytes).map_err(|_| {
            DecodeError(format!(
                "data block {number} must be {BLOCK_SIZE} bytes, got {size}"
            ))
        })
    };
    blocks.iter().enumerate().map(parse_one).collect()
}

/// ASCII text up to the first zero byte.
fn text(bytes: &[u8]) -> String {
    let end = bytes.iter().position(|byte| *byte == 0);
    let characters = bytes[..end.unwrap_or(bytes.len())].iter().map(|byte| {
        if byte.is_ascii() {
            char::from(*byte)
        } else {
            char::REPLACEMENT_CHARACTER
        }
    });
    let text: String = characters.collect();
    // Python's `strip` counts these four separators as spaces too.
    let is_space = |c: char| c.is_whitespace() || ('\x1c'..='\x1f').contains(&c);
    text.trim_matches(is_space).to_owned()
}

fn number(block: &Block, at: usize) -> u16 {
    u16::from_le_bytes([block[at], block[at + 1]])
}

fn unless_zero(number: u16) -> Option<u16> {
    (number != 0).then_some(number)
}

/// A length in millimetres, to three decimals. None if the bytes hold no usable value.
fn decimal(block: &Block, at: usize) -> Option<f64> {
    let bytes = [block[at], block[at + 1], block[at + 2], block[at + 3]];
    let value = f32::from_le_bytes(bytes);
    if !value.is_finite() || value <= 0.0 {
        return None;
    }
    // Through text, which rounds the exact value, as Python's `round` does.
    format!("{:.3}", f64::from(value)).parse().ok()
}

fn second_color(block: &Block) -> Option<String> {
    if number(block, 0) != SECOND_COLOR_FORMAT {
        return None;
    }
    // Stored as ABGR.
    let [a, b, g, r] = [block[4], block[5], block[6], block[7]];
    Some(to_hex(&[r, g, b, a]))
}

/// A date and time such as `2026_09_14_08_30`.
fn production_date(text: &str) -> Option<PrimitiveDateTime> {
    let parts: Vec<&str> = text.split('_').collect();
    let [year, month, day, hour, minute] = parts[..] else {
        return None;
    };
    let of_length = |part: &str, lengths: &[usize]| {
        let digits = part.bytes().all(|byte| byte.is_ascii_digit());
        digits && lengths.contains(&part.len())
    };
    let rest = [month, day, hour, minute];
    if !of_length(year, &[4]) || !rest.iter().all(|part| of_length(part, &[1, 2])) {
        return None;
    }
    let year = year.parse().ok().filter(|year| *year > 0)?;
    let month = Month::try_from(month.parse::<u8>().ok()?).ok()?;
    let date = Date::from_calendar_date(year, month, day.parse().ok()?).ok()?;
    let time = Time::from_hms(hour.parse().ok()?, minute.parse().ok()?, 0).ok()?;
    Some(PrimitiveDateTime::new(date, time))
}

#[cfg(test)]
mod tests;
