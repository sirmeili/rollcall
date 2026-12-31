//! Synthetic Bambu tags, for tests and the scan simulator. Real dumps hold real UIDs and keys.
//!
//! The UIDs, the keys and the signature are random; the caller chooses the rest. The signature
//! isn't valid, and nothing here can make a tag that a printer would accept.

use time::PrimitiveDateTime;
use time::macros::{datetime, format_description};

use super::blocks::{BLOCK_SIZE, BLOCKS, BLOCKS_PER_SECTOR, is_trailer, strip_trailers};
use super::hex::{from_hex, to_hex};
use super::keys::{Key, SECTORS, sector_keys};
use crate::python::{escaped, repr_text};

const ACCESS_BITS: [u8; 4] = [0x87, 0x87, 0x87, 0x69];
/// The blocks from here on hold the signature.
const SIGNATURE: usize = 40;

/// The values on a synthetic tag. The default is a roll of black PLA Basic with random UIDs. A
/// tag reads the same every time.
#[derive(Clone)]
pub struct SyntheticTag {
    pub tag_uid: [u8; 4],
    pub tray_uid: [u8; 16],
    pub variant_id: String,
    pub material_id: String,
    pub filament_type: String,
    pub detailed_filament_type: String,
    pub color_rgba: String,
    pub second_color_rgba: Option<String>,
    pub spool_weight_g: u16,
    pub filament_diameter_mm: f32,
    pub nozzle_diameter_mm: f32,
    pub spool_width_mm: f64,
    pub filament_length_m: u16,
    pub drying_temp_c: u16,
    pub drying_time_h: u16,
    pub bed_temp_type: u16,
    pub bed_temp_c: u16,
    pub max_hotend_temp_c: u16,
    pub min_hotend_temp_c: u16,
    pub production_date: PrimitiveDateTime,
    /// What the signature and the unused bytes are filled with.
    pub filler: [u8; (BLOCKS - SIGNATURE) * BLOCK_SIZE],
    /// The key in each sector trailer.
    pub keys: [Key; SECTORS],
}

impl Default for SyntheticTag {
    fn default() -> Self {
        Self {
            tag_uid: random(),
            tray_uid: random(),
            variant_id: "A00-K00".to_owned(),
            material_id: "GFA00".to_owned(),
            filament_type: "PLA".to_owned(),
            detailed_filament_type: "PLA Basic".to_owned(),
            color_rgba: "000000FF".to_owned(),
            second_color_rgba: None,
            spool_weight_g: 1000,
            filament_diameter_mm: 1.75,
            nozzle_diameter_mm: 0.2,
            spool_width_mm: 66.25,
            filament_length_m: 330,
            drying_temp_c: 55,
            drying_time_h: 8,
            bed_temp_type: 1,
            bed_temp_c: 35,
            max_hotend_temp_c: 230,
            min_hotend_temp_c: 190,
            production_date: datetime!(2026-09-14 08:30),
            filler: random(),
            keys: [(); SECTORS].map(|()| random()),
        }
    }
}

impl SyntheticTag {
    /// The whole tag, 1024 bytes, with its sector trailers. With a salt, they hold the keys that
    /// come from it, as on a real tag; without, random ones. An error says which value doesn't
    /// fit, in Python's words.
    pub fn image(&self, salt: Option<&[u8]>) -> Result<Vec<u8>, String> {
        let keys = salt.map_or(self.keys.to_vec(), |salt| sector_keys(&self.tag_uid, salt));
        let mut image = Vec::new();
        for absolute in 0..BLOCKS {
            if is_trailer(absolute) {
                let key = &keys[absolute / BLOCKS_PER_SECTOR];
                image.extend([key, ACCESS_BITS.as_slice(), &[0; 6]].concat());
            } else if absolute >= SIGNATURE {
                let start = (absolute - SIGNATURE) * BLOCK_SIZE;
                image.extend(&self.filler[start..start + BLOCK_SIZE]);
            } else {
                image.extend(self.block(absolute)?);
            }
        }
        Ok(image)
    }

    /// The 48 data blocks in hexadecimal, as a scanner sends them.
    pub fn data_blocks(&self) -> Result<Vec<String>, String> {
        let image = self.image(None)?;
        let blocks = strip_trailers(&image)?;
        Ok(blocks.into_iter().map(to_hex).collect())
    }

    /// One of the blocks before the signature.
    fn block(&self, absolute: usize) -> Result<Vec<u8>, String> {
        let block = match absolute {
            0 => {
                // The check byte, as on real tags: the UID's four bytes combined.
                let check = self.tag_uid.iter().fold(0, |check, byte| check ^ byte);
                [&self.tag_uid, [check].as_slice(), &self.filler[..11]].concat()
            }
            1 => [padded(&self.variant_id, 8)?, padded(&self.material_id, 8)?].concat(),
            2 => padded(&self.filament_type, BLOCK_SIZE)?,
            4 => padded(&self.detailed_filament_type, BLOCK_SIZE)?,
            5 => [
                color(&self.color_rgba)?.as_slice(),
                &self.spool_weight_g.to_le_bytes(),
                &[0; 2],
                &self.filament_diameter_mm.to_le_bytes(),
                &[0; 4],
            ]
            .concat(),
            6 => {
                let numbers = [
                    self.drying_temp_c,
                    self.drying_time_h,
                    self.bed_temp_type,
                    self.bed_temp_c,
                    self.max_hotend_temp_c,
                    self.min_hotend_temp_c,
                    0,
                    0,
                ];
                numbers.map(u16::to_le_bytes).concat()
            }
            8 => [[0; 12].as_slice(), &self.nozzle_diameter_mm.to_le_bytes()].concat(),
            9 => self.tray_uid.to_vec(),
            // A float becomes the nearest number that fits.
            10 => number_at_4((self.spool_width_mm * 100.0).round() as u16),
            12 => {
                let format = format_description!("[year]_[month]_[day]_[hour]_[minute]");
                let date = self.production_date.format(format);
                padded(&date.map_err(|error| error.to_string())?, BLOCK_SIZE)?
            }
            14 => number_at_4(self.filament_length_m),
            16 => match &self.second_color_rgba {
                None => vec![0; BLOCK_SIZE],
                Some(rgba) => {
                    // The format and the number of colors, then the color as ABGR.
                    let mut abgr = color(rgba)?;
                    abgr.reverse();
                    [[2, 0, 2, 0].as_slice(), &abgr, &[0; 8]].concat()
                }
            },
            _ => vec![0; BLOCK_SIZE],
        };
        Ok(block)
    }
}

fn random<const SIZE: usize>() -> [u8; SIZE] {
    let mut bytes = [0; SIZE];
    getrandom::fill(&mut bytes).expect("the system gives random bytes");
    bytes
}

fn number_at_4(number: u16) -> Vec<u8> {
    [[0; 4].as_slice(), &number.to_le_bytes(), &[0; 10]].concat()
}

fn color(rgba: &str) -> Result<Vec<u8>, String> {
    from_hex(rgba)
        .map_err(|at| format!("non-hexadecimal number found in fromhex() arg at position {at}"))
}

fn padded(text: &str, size: usize) -> Result<Vec<u8>, String> {
    if let Some(at) = text.chars().position(|c| !c.is_ascii()) {
        return Err(not_ascii(text, at));
    }
    if text.len() > size {
        return Err(format!("{} does not fit in {size} bytes", repr_text(text)));
    }
    let mut bytes = text.as_bytes().to_vec();
    bytes.resize(size, 0);
    Ok(bytes)
}

/// Which characters after the first `at` can't be on a tag.
fn not_ascii(text: &str, at: usize) -> String {
    let run: Vec<char> = text
        .chars()
        .skip(at)
        .take_while(|c| !c.is_ascii())
        .collect();
    let which = match run[..] {
        [c] => format!("character '{}' in position {at}", escaped(c)),
        _ => format!("characters in position {at}-{}", at + run.len() - 1),
    };
    format!("'ascii' codec can't encode {which}: ordinal not in range(128)")
}
