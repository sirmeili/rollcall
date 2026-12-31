//! Files that were changed at random: whatever is in one, reading it comes to an end, in a time and
//! with a result that isn't large, and without a panic.

use std::io::{Cursor, Read, Seek};
use std::time::Instant;

use proptest::prelude::*;
use proptest::sample::Index;

use super::limits::MOST_KEPT;
use super::tests::{BAMBU, Steps, zipped};
use super::*;

const SLICED: &str = r##"<?xml version="1.0" encoding="UTF-8"?><config><header>
<header_item key="X-BBL-Client-Version" value="1"/></header><plate>
<metadata key="index" value="1"/><metadata key="prediction" value="60"/>
<object name="a &amp; b" skipped="false"/><!-- c --><filament id="1" type="PLA" color="#8E9089"
used_g="1.2"/></plate></config>"##;
const PARTS: &str = r#"<config><object id="1"><metadata key="name" value="box"/>
<metadata key="extruder" value="2"/><part id="1"><metadata key="name" value="lid"/></part>
</object><plate><metadata key="plater_id" value="1"/><model_instance>
<metadata key="object_id" value="1"/></model_instance></plate></config>"#;
const PROJECT: &str = r##"{"filament_type": ["PLA", "ABS"], "filament_colour": ["#000000", 1]}"##;

/// One change to some bytes.
#[derive(Clone, Debug)]
enum Change {
    Replace(Index, u8),
    /// With a number that is large, or nearly.
    Number(Index, u32),
    Remove(Index, usize),
    Insert(Index, Vec<u8>),
    Repeat(Index, usize, usize),
}

impl Change {
    fn any() -> impl Strategy<Value = Self> {
        let place = any::<Index>;
        let number = prop_oneof![Just(u32::MAX), Just(1 << 31), 0..100_000_u32];
        let pieces: &[&[u8]] = &[
            b"<",
            b">",
            b"&",
            b"\"",
            b"</a>",
            b"<a>",
            b"<!DOCTYPE a [",
            b"<![CDATA[",
            b"]]>",
            b"<!--",
            b"xmlns:a=\"b\" ",
            b"a:",
            b"&#x0;",
            b"&#99999999;",
            b"\0",
            b"\xFF\xFE",
            b"PK\x05\x06",
            b"PK\x01\x02",
            b"PK\x06\x07",
            b"[",
            b"1e999",
            b"-",
            b"99999999999999999999",
        ];
        prop_oneof![
            (place(), any::<u8>()).prop_map(|(at, byte)| Self::Replace(at, byte)),
            (place(), number).prop_map(|(at, number)| Self::Number(at, number)),
            (place(), 1..60_usize).prop_map(|(at, length)| Self::Remove(at, length)),
            (place(), prop::sample::select(pieces))
                .prop_map(|(at, piece)| Self::Insert(at, piece.to_vec())),
            (place(), 1..80_usize, 1..2_000_usize)
                .prop_map(|(at, length, times)| Self::Repeat(at, length, times)),
        ]
    }

    fn make(&self, bytes: &mut Vec<u8>) {
        if bytes.is_empty() {
            return;
        }
        let length = bytes.len();
        let until = |at: usize, count: usize| at..length.min(at + count);
        match self {
            Self::Replace(at, byte) => bytes[at.index(length)] = *byte,
            Self::Number(at, number) => {
                let place = until(at.index(length), 4);
                let count = place.len();
                bytes[place].copy_from_slice(&number.to_le_bytes()[..count]);
            }
            Self::Remove(at, count) => {
                bytes.drain(until(at.index(length), *count));
            }
            Self::Insert(at, piece) => {
                let at = at.index(length);
                bytes.splice(at..at, piece.iter().copied());
            }
            Self::Repeat(at, count, times) => {
                let place = until(at.index(length), *count);
                let repeated = bytes[place.clone()].repeat(*times);
                bytes.splice(place, repeated);
            }
        }
    }
}

fn changes() -> impl Strategy<Value = Vec<Change>> {
    prop::collection::vec(Change::any(), 1..6)
}

/// How much text and how many things there are in the details.
fn size(details: &ModelDetails) -> usize {
    let objects = details.plates.iter().flat_map(|plate| &plate.objects);
    let parts = details.parts.iter().map(|part| &part.name);
    let texts: usize = objects.chain(parts).map(|text| 64 + text.len()).sum();
    texts + 64 * (details.plates.len() + details.model_filaments.len())
}

fn read_safely(file: impl Read + Seek) -> ModelDetails {
    let start = Instant::now();
    // The time never runs out, so it can't be what stops the reading.
    let details = read_details(file, &Steps::none());
    let taken = start.elapsed();
    assert!(taken < LONGEST, "it took {taken:?}");
    assert!(size(&details) <= MOST_KEPT);
    assert_eq!(
        details.warnings.iter().any(|it| it == UNREADABLE),
        details.warnings == [UNREADABLE]
    );
    for filament in &details.model_filaments {
        assert!(filament.number >= 1 && filament.grams.unwrap_or(0) >= 0);
    }
    details
}

fn entries() -> [(&'static str, &'static str); 4] {
    [
        (MODEL, BAMBU),
        (SLICE_INFO, SLICED),
        (MODEL_SETTINGS, PARTS),
        (PROJECT_SETTINGS, PROJECT),
    ]
}

#[test]
fn the_files_that_are_changed_can_be_read() {
    assert_eq!(
        read_safely(Cursor::new(zipped(&entries()))).warnings,
        [""; 0]
    );
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(2_000))]

    /// The zip itself: its directory, the sizes in it, and the packed contents.
    #[test]
    fn a_changed_zip_does_no_harm(changes in changes()) {
        let mut file = zipped(&entries());
        changes.iter().for_each(|change| change.make(&mut file));
        read_safely(Cursor::new(file));
    }

    /// What is in the zip, which is itself as it should be.
    #[test]
    fn a_changed_entry_does_no_harm(which in 0..4_usize, is_sliced: bool, changes in changes()) {
        let mut entries = entries().to_vec();
        let mut content = entries[which].1.as_bytes().to_vec();
        changes.iter().for_each(|change| change.make(&mut content));
        if !is_sliced && which != 1 {
            entries[1].1 = "<config/>";
        }
        read_safely(Cursor::new(zipped_bytes(&entries, which, &content)));
    }

    #[test]
    fn any_bytes_do_no_harm(start in prop::sample::select(vec![&b""[..], b"PK\x03\x04", b"PK\x05\x06"]),
                            bytes in prop::collection::vec(any::<u8>(), 0..500)) {
        read_safely(Cursor::new([start, &bytes[..]].concat()));
    }
}

fn zipped_bytes(entries: &[(&str, &str)], which: usize, content: &[u8]) -> Vec<u8> {
    use std::io::Write;

    let mut zip = zip::ZipWriter::new(Cursor::new(Vec::new()));
    for (number, (name, text)) in entries.iter().enumerate() {
        let options = zip::write::SimpleFileOptions::default();
        zip.start_file(*name, options).unwrap();
        let content = if number == which {
            content
        } else {
            text.as_bytes()
        };
        zip.write_all(content).unwrap();
    }
    zip.finish().unwrap().into_inner()
}
