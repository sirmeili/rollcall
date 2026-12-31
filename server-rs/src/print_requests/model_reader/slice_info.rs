//! `Metadata/slice_info.config`: the slicer's estimates for each plate. It has plates only when the
//! file is sliced.

use std::io::{Read, Seek};

use super::elements::{Element, Piece, Xml};
use super::limits::{LARGEST_CONFIG, Limits, Unreadable};
use super::values::{color, grams, seconds, text, whole};
use super::{Archive, SLICE_INFO};

#[derive(Default)]
pub struct SliceInfo {
    /// Bambu Studio's version.
    pub client_version: Option<String>,
    pub orca_version: Option<String>,
    pub plates: Vec<SlicedPlate>,
}

#[derive(Default)]
pub struct SlicedPlate {
    /// None: it is numbered by its place among the plates.
    pub number: Option<i64>,
    pub seconds: Option<i64>,
    pub objects: Vec<String>,
    pub filaments: Vec<UsedFilament>,
    /// How many filaments have no number or no grams that can be read.
    unreadable_filaments: usize,
}

pub struct UsedFilament {
    pub number: i64,
    pub material: Option<String>,
    pub color: Option<String>,
    /// Rounded up.
    pub grams: Option<i64>,
}

impl SlicedPlate {
    /// Whether its time, and the grams of all its filaments, could be read.
    pub fn is_estimated(&self) -> bool {
        self.seconds.is_some() && !self.filaments.is_empty() && self.unreadable_filaments == 0
    }
}

/// None: the file has no estimates.
pub fn read<F: Read + Seek>(
    archive: &mut Archive<F>,
    limits: &Limits,
) -> Result<Option<SliceInfo>, Unreadable> {
    if !archive.has(SLICE_INFO) {
        return Ok(None);
    }
    let mut info = SliceInfo::default();
    let mut xml = Xml::open(archive, SLICE_INFO, LARGEST_CONFIG, limits)?;
    while let Some(piece) = xml.next()? {
        let Piece::Start(element) = piece else {
            continue;
        };
        match xml.place()[..] {
            ["plate"] => {
                limits.count(0)?;
                info.plates.push(SlicedPlate::default());
            }
            ["plate", what] => {
                // The one that is open.
                if let Some(plate) = info.plates.last_mut() {
                    add(plate, what, &element, limits)?;
                }
            }
            ["header", "header_item"] => {
                let value = element.get("value").unwrap_or_default();
                match element.get("key") {
                    Some("X-BBL-Client-Version") => info.client_version = text(value),
                    Some("OrcaSlicer-Version") => info.orca_version = text(value),
                    _ => {}
                }
            }
            _ => {}
        }
    }
    Ok(Some(info))
}

/// Add what an element in a plate says. When it says something twice, the last counts.
fn add(
    plate: &mut SlicedPlate,
    what: &str,
    element: &Element,
    limits: &Limits,
) -> Result<(), Unreadable> {
    let get = |name| element.get(name);
    match what {
        "metadata" => match get("key") {
            Some("index") => plate.number = get("value").and_then(whole),
            Some("prediction") => plate.seconds = get("value").and_then(seconds),
            _ => {}
        },
        "object" if get("skipped") != Some("true") => {
            if let Some(name) = get("name").filter(|name| !name.is_empty()) {
                plate.objects.push(limits.keep(name)?);
            }
        }
        "filament" => {
            let grams = get("used_g").and_then(grams);
            let number = get("id").and_then(whole);
            if number.is_none() || grams.is_none() {
                plate.unreadable_filaments += 1;
            }
            if let Some(number) = number {
                let material = get("type").and_then(text);
                limits.count(material.as_ref().map_or(0, String::len))?;
                plate.filaments.push(UsedFilament {
                    number,
                    material,
                    color: get("color").and_then(color),
                    grams,
                });
            }
        }
        _ => {}
    }
    Ok(())
}
