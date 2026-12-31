//! What an uploaded file is. Its contents say so: its name could say anything.

use std::io::{self, Read, Seek};

use serde::Serialize;

use super::model_reader::{Archive, MODEL, NoArchive};

/// A binary STL starts with a text of 80 bytes, and the number of triangles.
const STL_START: usize = 84;
const TRIANGLE: u64 = 50;

#[derive(Clone, Copy, Debug, PartialEq, Serialize)]
pub enum ModelKind {
    #[serde(rename = "3mf")]
    ThreeMf,
    #[serde(rename = "stl")]
    Stl,
}

impl ModelKind {
    pub fn name(self) -> &'static str {
        match self {
            Self::ThreeMf => "3mf",
            Self::Stl => "stl",
        }
    }

    /// None: it is neither.
    pub fn of(file: &mut (impl Read + Seek), size: u64) -> io::Result<Option<Self>> {
        match Archive::open(&mut *file) {
            // A zip is no STL, whatever else is in it.
            Ok(archive) => Ok(archive.has(MODEL).then_some(Self::ThreeMf)),
            Err(NoArchive::Broken) => Ok(None),
            Err(NoArchive::AnotherKind) => {
                file.rewind()?;
                let mut start = Vec::new();
                file.take(STL_START as u64).read_to_end(&mut start)?;
                Ok(is_stl(&start, size).then_some(Self::Stl))
            }
        }
    }
}

fn is_stl(start: &[u8], size: u64) -> bool {
    if let Some((_, triangles)) = start.split_last_chunk()
        && start.len() == STL_START
    {
        let triangles = u64::from(u32::from_le_bytes(*triangles));
        if size == STL_START as u64 + triangles * TRIANGLE {
            return true;
        }
    }
    // The other kind of STL is a text. Python counts the last of these as a space, and Rust not.
    let is_space = |byte: &u8| byte.is_ascii_whitespace() || *byte == b'\x0b';
    let text = start.iter().position(|byte| !is_space(byte));
    let text = text.and_then(|at| start[at..].first_chunk::<5>());
    text.is_some_and(|word| word.eq_ignore_ascii_case(b"solid"))
}
