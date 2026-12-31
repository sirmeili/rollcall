//! Reading what a 3MF says about itself: its slicer, plates, filaments and parts.
//!
//! A 3MF is a zip with XML in it, and anybody can upload one that was made to do harm. So:
//!
//! - Nothing here trusts a size or a count that the file declares. What is unpacked is counted as
//!   it comes out, and `limits.rs` says how much of everything there may be.
//! - Nothing is unpacked to disk, and no entry is held whole but the project's settings.
//! - The time is looked at with every piece that is read. Reading stops when it is up.
//! - A file that can't be read is no error: its details say so, and the file is kept.
//!
//! `archive.rs` finds an entry and unpacks it, and `elements.rs` reads its XML. `model.rs`,
//! `slice_info.rs`, `model_settings.rs` and `project_settings.rs` each read one entry. This file
//! makes the details of what they found. It goes by what is in the file, not by which slicer made
//! it: the other slicers that came from Bambu Studio write the same entries.

mod archive;
mod elements;
mod limits;
mod model;
mod model_settings;
mod project_settings;
mod slice_info;
mod values;

#[cfg(test)]
mod hostile_tests;
#[cfg(test)]
mod tests;

use std::collections::BTreeMap;
use std::io::{Read, Seek};
use std::sync::LazyLock;

use regex::Regex;

#[cfg(test)]
use self::limits::LONGEST;
use self::limits::{Limits, MOST_FILAMENTS, Unreadable};
use self::model::Model;
use self::model_settings::SettingsPlate;
use self::project_settings::ProjectFilaments;
use self::slice_info::{SliceInfo, SlicedPlate};
pub use self::archive::{Archive, NoArchive};
use super::model_details::{ModelDetails, ModelFilament, Part, Plate, Slicer};
use crate::clock::Clock;

/// The entry that makes a zip a 3MF. Names are compared in small letters.
pub const MODEL: &str = "3d/3dmodel.model";
const MODEL_SETTINGS: &str = "metadata/model_settings.config";
const PROJECT_SETTINGS: &str = "metadata/project_settings.config";
const SLICE_INFO: &str = "metadata/slice_info.config";

// What the details say that couldn't be read or isn't there, in the order in which it is shown.
pub const UNREADABLE: &str = "RollCall couldn't read this model's details.";
const NOT_SLICED: &str = "Not sliced: no grams or time in this file.";
const NO_ESTIMATES: &str =
    "Couldn't read the slicer's estimates: grams and time will be entered by hand.";
const NO_PARTS: &str = "Couldn't read the parts list.";
const NO_FILAMENTS: &str = "Couldn't read the filament list.";
const NO_SLICER_DETAILS: &str = "This file has no slicer details: only its objects are shown.";

/// The details of a 3MF. This takes up to five seconds, so call it where that is no harm.
pub fn read_details(file: impl Read + Seek, clock: &dyn Clock) -> ModelDetails {
    read(file, clock).unwrap_or_else(|Unreadable| unreadable())
}

/// The details of a file whose model can't be read.
pub fn unreadable() -> ModelDetails {
    details(None, false, vec![UNREADABLE.to_owned()])
}

fn read(file: impl Read + Seek, clock: &dyn Clock) -> Result<ModelDetails, Unreadable> {
    let limits = Limits::from_now(clock);
    let mut archive = Archive::open(file).map_err(|_| Unreadable)?;
    if archive.has_too_many_entries() || archive.is_encrypted() {
        return Err(Unreadable);
    }
    // Without its model, nothing else in the file counts.
    let model = model::read(&mut archive, &limits)?;
    if !archive.has_slicer_configs() {
        return Ok(only_objects(model));
    }
    let mut warnings = Vec::new();
    let slice_info = slice_info::read(&mut archive, &limits);
    if slice_info.is_err() {
        warnings.push(NO_ESTIMATES);
    }
    let slice_info = slice_info.unwrap_or_default();
    // Without it, some types and colors are unknown. That needs no warning.
    let project = project_settings::read(&mut archive, &limits).unwrap_or_default();
    let slicer = slicer(&model, slice_info.as_ref());

    let plates = slice_info.map(|info| info.plates).unwrap_or_default();
    let mut found = if plates.is_empty() {
        if warnings.is_empty() {
            warnings.push(NOT_SLICED);
        }
        let settings = model_settings::read(&mut archive, &limits);
        let settings = settings.unwrap_or_default();
        if settings.is_none() {
            warnings.push(NO_PARTS);
        }
        of_project(settings.unwrap_or_default(), &project, &limits)?
    } else {
        if !plates.iter().all(SlicedPlate::is_estimated) {
            warnings.push(NO_ESTIMATES);
        }
        of_sliced(plates, &project)?
    };
    if found.model_filaments.is_empty() {
        warnings.push(NO_FILAMENTS);
    }
    found.slicer = slicer;
    found.warnings = warnings.into_iter().map(str::to_owned).collect();
    Ok(found)
}

fn details(slicer: Option<Slicer>, sliced: bool, warnings: Vec<String>) -> ModelDetails {
    ModelDetails {
        parser_version: super::model_details::READER_VERSION,
        slicer,
        sliced,
        plates: Vec::new(),
        model_filaments: Vec::new(),
        parts: Vec::new(),
        warnings,
    }
}

/// A file of a program that writes no more than the model.
fn only_objects(model: Model) -> ModelDetails {
    let slicer = slicer(&model, None);
    let mut found = details(slicer, false, vec![NO_SLICER_DETAILS.to_owned()]);
    if !model.objects.is_empty() {
        found.plates.push(Plate {
            number: 1,
            seconds: None,
            grams: None,
            objects: model.objects,
        });
    }
    found
}

/// OrcaSlicer says in its files that Bambu Studio made them, and adds its own version.
fn slicer(model: &Model, slice_info: Option<&SliceInfo>) -> Option<Slicer> {
    static NAME_AND_VERSION: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r"^(.+?)[-\s]v?(\d[^\s]*)$").expect("the tests use this pattern")
    });
    let named = |name: &str, version: Option<String>| {
        let name = name.to_owned();
        Some(Slicer { name, version })
    };
    let orca = model.orca_version.clone();
    let orca = orca.or_else(|| slice_info?.orca_version.clone());
    if orca.is_some() {
        return named("OrcaSlicer", orca);
    }
    if let Some(application) = &model.application {
        return match NAME_AND_VERSION.captures(application) {
            Some(found) => named(&found[1], Some(found[2].to_owned())),
            None => named(application, None),
        };
    }
    let client = slice_info?.client_version.clone()?;
    named("BambuStudio", Some(client))
}

/// What a sliced file says: the grams and the time of each plate.
fn of_sliced(
    plates: Vec<SlicedPlate>,
    project: &ProjectFilaments,
) -> Result<ModelDetails, Unreadable> {
    let mut found = details(None, true, Vec::new());
    let mut filaments: BTreeMap<i64, ModelFilament> = BTreeMap::new();
    for (number, plate) in (1..).zip(plates) {
        let mut on_plate = 0;
        for used in plate.filaments {
            // A plate's grams are rounded up before they are added: that much must be on a spool.
            on_plate += used.grams.unwrap_or(0);
            filaments
                .entry(used.number)
                // Unknown once the grams of one plate are.
                .and_modify(|filament| {
                    filament.grams = filament.grams.zip(used.grams).map(|(a, b)| a + b);
                })
                .or_insert_with(|| {
                    let mut filament = filament(used.number, project);
                    // What the estimates say comes before the project.
                    filament.material = used.material.or(filament.material);
                    filament.color = used.color.or(filament.color);
                    filament.grams = used.grams;
                    filament
                });
        }
        found.plates.push(Plate {
            number: plate.number.unwrap_or(number),
            seconds: plate.seconds,
            grams: Some(on_plate),
            objects: plate.objects,
        });
    }
    if filaments.len() > MOST_FILAMENTS {
        return Err(Unreadable);
    }
    found.model_filaments = filaments.into_values().collect();
    Ok(found)
}

/// What a file says that isn't sliced: which parts there are, and what each is printed in.
fn of_project(
    plates: Vec<SettingsPlate>,
    project: &ProjectFilaments,
    limits: &Limits,
) -> Result<ModelDetails, Unreadable> {
    let mut found = details(None, false, Vec::new());
    let mut filaments: BTreeMap<i64, ModelFilament> = BTreeMap::new();
    for (place, plate) in (1..).zip(plates) {
        let number = plate.number.unwrap_or(place);
        let mut objects = Vec::new();
        for object in plate.objects {
            // One object can be on many plates, so a small file could make a large answer.
            if !object.name.is_empty() {
                objects.push(limits.keep(&object.name)?);
            }
            for part in &object.parts {
                found.parts.push(Part {
                    name: limits.keep(&part.name)?,
                    plate: number,
                    model_filament: part.filament,
                });
                filaments
                    .entry(part.filament)
                    .or_insert_with(|| filament(part.filament, project));
            }
        }
        found.plates.push(Plate {
            number,
            seconds: None,
            grams: None,
            objects,
        });
    }
    if filaments.len() > MOST_FILAMENTS {
        return Err(Unreadable);
    }
    found.model_filaments = filaments.into_values().collect();
    Ok(found)
}

/// What the project says about a filament.
fn filament(number: i64, project: &ProjectFilaments) -> ModelFilament {
    ModelFilament {
        number,
        material: project.material(number),
        color: project.color(number),
        grams: None,
        similar: Vec::new(),
    }
}
