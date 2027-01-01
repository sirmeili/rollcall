//! Saved tag dumps: a BambuTagScanner export (the ZIP that its Export button shares), or the
//! `.bin` inside it, which is an image of the whole tag.
//!
//! The image's sector trailers hold the tag's keys. They are left out of what a scan sends, and
//! the key files in an export are never read.

use std::fs::{self, File};
use std::io::Read;
use std::path::{Path, PathBuf};

use zip::ZipArchive;

use crate::decoder::{IMAGE_SIZE, strip_trailers, to_hex};
use crate::python::file_error;

/// What a scanner sends of a tag.
#[derive(Debug)]
pub struct Dump {
    /// The image's file name, which may start with the tag's UID.
    pub name: String,
    pub tag_uid: String,
    pub blocks: Vec<String>,
}

/// The error says what is wrong with the file, without its name.
pub fn load_dump(file: &Path) -> Result<Dump, String> {
    let (name, image) = load_image(file)?;
    Ok(Dump {
        name,
        tag_uid: to_hex(&image[..4]),
        blocks: strip_trailers(&image)?.into_iter().map(to_hex).collect(),
    })
}

/// The file name and the whole image, keys included.
pub fn load_image(file: &Path) -> Result<(String, Vec<u8>), String> {
    if !file.is_file() {
        return Err("not a file".to_owned());
    }
    let opened = File::open(file).map_err(|error| file_error(&error, file))?;
    if let Ok(archive) = ZipArchive::new(opened) {
        return image_in_zip(archive);
    }
    let size = fs::metadata(file)
        .map_err(|error| file_error(&error, file))?
        .len();
    if size != IMAGE_SIZE as u64 {
        return Err(format!("must be a {IMAGE_SIZE}-byte tag image"));
    }
    let image = fs::read(file).map_err(|error| file_error(&error, file))?;
    Ok((file_name(file), image))
}

fn image_in_zip(mut archive: ZipArchive<File>) -> Result<(String, Vec<u8>), String> {
    let is_dump = |name: &str| {
        let name = name.to_lowercase();
        name.ends_with(".bin") && !name.ends_with("-key.bin")
    };
    let mut dumps = Vec::new();
    for number in 0..archive.len() {
        // By its number, and without reading it: only the names and sizes are needed yet.
        let entry = archive.by_index_raw(number).map_err(unreadable)?;
        if is_dump(&entry.name().map_err(unreadable)?) {
            dumps.push(number);
        }
    }
    let [dump] = dumps[..] else {
        let count = dumps.len();
        return Err(format!("must contain exactly one tag dump, found {count}"));
    };
    let entry = archive.by_index(dump).map_err(unreadable)?;
    let wrong_size = format!("the dump inside must be a {IMAGE_SIZE}-byte tag image");
    if entry.size() != IMAGE_SIZE as u64 {
        return Err(wrong_size);
    }
    let name = file_name(Path::new(&*entry.name().map_err(unreadable)?));
    // One byte more than it may have, so that a wrong size in the ZIP can't fill the memory.
    let mut image = Vec::new();
    let mut entry = entry.take(IMAGE_SIZE as u64 + 1);
    entry.read_to_end(&mut image).map_err(unreadable)?;
    if image.len() != IMAGE_SIZE {
        return Err(wrong_size);
    }
    Ok((name, image))
}

fn unreadable(error: impl std::fmt::Display) -> String {
    format!("could not read the ZIP: {error}")
}

pub fn file_name(file: &Path) -> String {
    let name = file.file_name().unwrap_or_default();
    name.to_string_lossy().into_owned()
}

/// Each path whose name has a wildcard becomes the files that match, in order of name, because
/// PowerShell passes wildcards on as they are. One that matches nothing stays.
pub fn expand(paths: &[String]) -> Vec<PathBuf> {
    paths
        .iter()
        .flat_map(|path| matching(Path::new(path)))
        .collect()
}

/// Whether the path is a pattern, which matched no file if it is still there after `expand`.
pub fn is_pattern(path: &Path) -> bool {
    file_name(path).contains(['*', '?', '[']) && !path.exists()
}

fn matching(path: &Path) -> Vec<PathBuf> {
    if !is_pattern(path) {
        return vec![path.to_owned()];
    }
    let folder = path
        .parent()
        .filter(|folder| !folder.as_os_str().is_empty());
    let folder = folder.unwrap_or(Path::new("."));
    let mut found: Vec<PathBuf> = match (glob::Pattern::new(&file_name(path)), fs::read_dir(folder))
    {
        (Ok(pattern), Ok(entries)) => entries
            .filter_map(Result::ok)
            .map(|entry| entry.path())
            .filter(|file| pattern.matches(&file_name(file)))
            .collect(),
        _ => vec![],
    };
    if found.is_empty() {
        return vec![path.to_owned()];
    }
    found.sort();
    found
}
