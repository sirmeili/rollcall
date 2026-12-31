//! `Metadata/model_settings.config`: in a project, the objects with their parts, which filament
//! each part is printed in, and which objects are on which plate.

use std::collections::{HashMap, HashSet};
use std::io::{Read, Seek};
use std::mem::take;
use std::rc::Rc;

use super::elements::{Element, Piece, Xml};
use super::limits::{LARGEST_CONFIG, Limits, Unreadable};
use super::values::{text, whole};
use super::{Archive, MODEL_SETTINGS};

pub struct SettingsPlate {
    /// None: it is numbered by its place among the plates.
    pub number: Option<i64>,
    pub objects: Vec<Rc<SettingsObject>>,
}

pub struct SettingsObject {
    /// Empty without one.
    pub name: String,
    pub parts: Vec<SettingsPart>,
}

pub struct SettingsPart {
    pub name: String,
    pub filament: i64,
}

/// What a `<metadata>` says about an object or a part.
#[derive(Default)]
struct Named {
    name: Option<String>,
    filament: Option<i64>,
}

/// The object that is being read. What it says about itself can come after its parts.
#[derive(Default)]
struct OpenObject {
    itself: Named,
    parts: Vec<Named>,
    /// Modifiers and supports aren't printed, so they are no parts.
    is_in_part: bool,
}

/// The plate that is being read, with the IDs of its objects. One can be without an ID.
#[derive(Default)]
struct OpenPlate {
    number: Option<i64>,
    objects: Vec<Option<String>>,
}

/// None: the file has no parts list.
pub fn read<F: Read + Seek>(
    archive: &mut Archive<F>,
    limits: &Limits,
) -> Result<Option<Vec<SettingsPlate>>, Unreadable> {
    if !archive.has(MODEL_SETTINGS) {
        return Ok(None);
    }
    let mut objects: HashMap<Option<String>, Rc<SettingsObject>> = HashMap::new();
    let mut plates: Vec<OpenPlate> = Vec::new();
    let mut id = None;
    let mut object = OpenObject::default();

    let mut xml = Xml::open(archive, MODEL_SETTINGS, LARGEST_CONFIG, limits)?;
    while let Some(piece) = xml.next()? {
        let element = match piece {
            Piece::Start(element) => element,
            Piece::End if xml.place() == ["object"] => {
                objects.insert(id.take(), Rc::new(take(&mut object).finish(limits)?));
                continue;
            }
            _ => continue,
        };
        let get = |name| element.get(name);
        match xml.place()[..] {
            ["object"] => id = keep(get("id"), limits)?,
            ["object", "metadata"] => object.itself.add(&element, limits)?,
            ["object", "part"] => {
                let kind = get("subtype").unwrap_or("normal_part");
                object.is_in_part = kind == "normal_part";
                if object.is_in_part {
                    limits.count(0)?;
                    object.parts.push(Named::default());
                }
            }
            ["object", "part", "metadata"] if object.is_in_part => {
                if let Some(part) = object.parts.last_mut() {
                    part.add(&element, limits)?;
                }
            }
            ["plate"] => {
                limits.count(0)?;
                plates.push(OpenPlate::default());
            }
            ["plate", ..] => {
                if let Some(plate) = plates.last_mut() {
                    plate.add(&xml.place()[1..], &element, limits)?;
                }
            }
            _ => {}
        }
    }
    let plates = plates.into_iter().map(|plate| plate.finish(&objects));
    Ok(Some(plates.collect()))
}

fn keep(text: Option<&str>, limits: &Limits) -> Result<Option<String>, Unreadable> {
    text.map(|text| limits.keep(text)).transpose()
}

impl Named {
    /// When it says something twice, the last counts.
    fn add(&mut self, metadata: &Element, limits: &Limits) -> Result<(), Unreadable> {
        let value = metadata.get("value");
        match metadata.get("key") {
            Some("name") => {
                self.name = value.and_then(text);
                limits.count(self.name.as_ref().map_or(0, String::len))?;
            }
            Some("extruder") => self.filament = value.and_then(whole),
            _ => {}
        }
        Ok(())
    }
}

impl OpenObject {
    /// A part without a name or a filament has those of its object. One that has no filament even
    /// so is left out.
    fn finish(self, limits: &Limits) -> Result<SettingsObject, Unreadable> {
        let name = self.itself.name.unwrap_or_default();
        let mut parts = Vec::new();
        for part in self.parts {
            if let Some(filament) = part.filament.or(self.itself.filament) {
                let name = match part.name {
                    Some(name) => name,
                    // Many parts can have the name of one object.
                    None => limits.keep(&name)?,
                };
                parts.push(SettingsPart { name, filament });
            }
        }
        Ok(SettingsObject { name, parts })
    }
}

impl OpenPlate {
    fn add(
        &mut self,
        place: &[&str],
        element: &Element,
        limits: &Limits,
    ) -> Result<(), Unreadable> {
        let key = element.get("key");
        match place {
            ["metadata"] if key == Some("plater_id") => {
                self.number = element.get("value").and_then(whole);
            }
            ["model_instance"] => {
                limits.count(0)?;
                self.objects.push(None);
            }
            ["model_instance", "metadata"] if key == Some("object_id") => {
                if let Some(object) = self.objects.last_mut() {
                    *object = keep(element.get("value"), limits)?;
                }
            }
            _ => {}
        }
        Ok(())
    }

    /// An object that is on the plate several times is listed once.
    fn finish(self, objects: &HashMap<Option<String>, Rc<SettingsObject>>) -> SettingsPlate {
        let mut listed = HashSet::new();
        let ids = self.objects.iter().filter(|id| listed.insert(*id));
        SettingsPlate {
            number: self.number,
            objects: ids.filter_map(|id| objects.get(id).cloned()).collect(),
        }
    }
}
