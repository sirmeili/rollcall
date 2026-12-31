//! `3D/3dmodel.model`: which slicer made the file, and the names of the objects that are printed.
//! Nearly all of it is the shapes of the objects, which are passed over.

use std::collections::HashMap;
use std::io::{Read, Seek};

use super::elements::{Piece, Xml};
use super::limits::{LARGEST_MODEL, Limits, Unreadable};
use super::values::text;
use super::{Archive, MODEL};

#[derive(Default)]
pub struct Model {
    /// The slicer, with its version.
    pub application: Option<String>,
    /// OrcaSlicer's own version.
    pub orca_version: Option<String>,
    /// The names of the objects to print, in their order. Those without one are left out.
    pub objects: Vec<String>,
}

pub fn read<F: Read + Seek>(
    archive: &mut Archive<F>,
    limits: &Limits,
) -> Result<Model, Unreadable> {
    let mut model = Model::default();
    let mut names: HashMap<String, String> = HashMap::new();
    let mut printed: Vec<String> = Vec::new();
    // What a `<metadata>` is called, and its text up to the first element in it.
    let mut metadata: Option<(String, String)> = None;
    let mut is_before_elements = false;

    let mut xml = Xml::open(archive, MODEL, LARGEST_MODEL, limits)?;
    while let Some(piece) = xml.next()? {
        match piece {
            Piece::Start(element) => {
                is_before_elements = false;
                let get = |name| element.get(name).unwrap_or_default();
                match element.name.as_str() {
                    "object" if !get("name").is_empty() => {
                        limits.count(get("id").len())?;
                        limits.count(get("name").len())?;
                        names.insert(get("id").to_owned(), get("name").to_owned());
                    }
                    "item" => {
                        limits.count(get("objectid").len())?;
                        printed.push(get("objectid").to_owned());
                    }
                    "metadata" if xml.depth() == 2 => {
                        metadata = Some((get("name").to_owned(), String::new()));
                        is_before_elements = true;
                    }
                    _ => {}
                }
            }
            Piece::Text(part) if is_before_elements => {
                if let Some((_, value)) = &mut metadata {
                    limits.count(part.len())?;
                    value.push_str(&part);
                }
            }
            Piece::Text(_) => {}
            Piece::End => {
                is_before_elements = false;
                if xml.depth() == 2
                    && let Some((name, value)) = metadata.take()
                {
                    let value = text(&value);
                    match name.as_str() {
                        "Application" => model.application = value,
                        "OrcaSlicer" => model.orca_version = value,
                        _ => {}
                    }
                }
            }
        }
    }
    for id in &printed {
        if let Some(name) = names.get(id) {
            model.objects.push(limits.keep(name)?);
        }
    }
    Ok(model)
}
