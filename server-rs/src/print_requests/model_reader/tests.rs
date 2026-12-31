//! What can't be seen from outside: the limits, and unusual kinds of zip. What is read of a file is
//! tested in `tests/model_reading.rs`.

use std::fmt::Write as _;
use std::io::{self, Cursor, Write};
use std::pin::Pin;
use std::sync::Mutex;
use std::time::Duration;

use rstest::rstest;
use time::OffsetDateTime;
use zip::ZipWriter;
use zip::write::SimpleFileOptions;

use super::limits::{
    DEEPEST, LARGEST_CONFIG, LONGEST_TAG, Limits, MOST_FILAMENTS, MOST_KEPT, MOST_NAMESPACES,
};
use super::*;

pub const BAMBU: &str = r#"<model><metadata name="Application">BambuStudio-2.1</metadata></model>"#;

/// A clock that moves on by `step` each time somebody looks at it.
pub struct Steps {
    now: Mutex<Duration>,
    step: Duration,
}

impl Steps {
    pub fn of(step: Duration) -> Self {
        let now = Mutex::default();
        Self { now, step }
    }

    /// For a file that may take as long as it wants.
    pub fn none() -> Self {
        Self::of(Duration::ZERO)
    }
}

impl Clock for Steps {
    fn now(&self) -> OffsetDateTime {
        unimplemented!("a file is read without the date")
    }

    fn running(&self) -> Duration {
        let mut now = self.now.lock().unwrap();
        *now += self.step;
        *now
    }

    fn wait_until(&self, _: Duration) -> Pin<Box<dyn Future<Output = ()> + Send + '_>> {
        unimplemented!("nothing waits")
    }
}

pub fn zipped(entries: &[(&str, &str)]) -> Vec<u8> {
    let mut zip = ZipWriter::new(Cursor::new(Vec::new()));
    for (name, content) in entries {
        zip.start_file(*name, SimpleFileOptions::default()).unwrap();
        zip.write_all(content.as_bytes()).unwrap();
    }
    zip.finish().unwrap().into_inner()
}

/// The details of a zip with these entries.
fn found(entries: &[(&str, &str)]) -> ModelDetails {
    read_details(Cursor::new(zipped(entries)), &Steps::none())
}

fn is_unreadable(details: &ModelDetails) -> bool {
    details.warnings == [UNREADABLE]
}

// --- The time ----------------------------------------------------------------------------------

#[rstest]
#[case::in_time(Duration::from_millis(1), false)]
#[case::too_slow(LONGEST, true)]
fn reading_stops_when_the_time_is_up(#[case] step: Duration, #[case] expected: bool) {
    let file = Cursor::new(zipped(&[(MODEL, BAMBU)]));
    let details = read_details(file, &Steps::of(step));
    assert_eq!(is_unreadable(&details), expected);
}

/// The model was read in time, so what it says stays. The rest is left out, also what is small.
#[test]
fn what_was_read_in_time_is_shown() {
    let plate =
        r#"<plate><metadata key="prediction" value="1"/><filament id="1" used_g="1"/></plate>"#;
    let long = format!("<config>{plate}{}</config>", "<a/>".repeat(500_000));
    let file = zipped(&[
        (MODEL, BAMBU),
        (SLICE_INFO, &long),
        (MODEL_SETTINGS, "<config><plate/></config>"),
    ]);

    // A second for each piece that is read. There are 30 in the long entry.
    let details = read_details(Cursor::new(file), &Steps::of(Duration::from_secs(1)));

    assert_eq!(details.slicer.unwrap().name, "BambuStudio");
    assert!(!details.sliced && details.plates.is_empty());
    assert_eq!(details.warnings, [NO_ESTIMATES, NO_PARTS, NO_FILAMENTS]);
}

// --- How much ----------------------------------------------------------------------------------

#[test]
fn an_entry_unpacks_to_no_more_than_it_may() {
    let mut archive = Archive::open(Cursor::new(zipped(&[(MODEL, BAMBU)]))).unwrap();
    let clock = Steps::none();
    let limits = Limits::from_now(&clock);
    let mut unpacked = |most: usize| {
        let mut entry = archive.unpack(MODEL, most as u64, &limits).unwrap();
        io::copy(&mut entry, &mut io::sink()).ok()
    };
    assert_eq!(unpacked(BAMBU.len()), Some(BAMBU.len() as u64));
    assert_eq!(unpacked(BAMBU.len() - 1), None);
}

#[test]
fn a_config_may_have_20_mb() {
    let plate =
        r#"<plate><metadata key="prediction" value="1"/><filament id="1" used_g="1"/></plate>"#;
    let config = |length: usize| {
        let start = format!("<config>{plate}");
        let end = "</config>";
        let comment = format!("<!--{}-->", " ".repeat(LONGEST_TAG / 2));
        let mut config = start;
        while config.len() + comment.len() + end.len() <= length {
            config += &comment;
        }
        let rest = length - config.len() - end.len();
        config + &" ".repeat(rest) + end
    };
    let largest = usize::try_from(LARGEST_CONFIG).unwrap();
    assert!(found(&[(MODEL, BAMBU), (SLICE_INFO, &config(largest))]).sliced);
    assert!(!found(&[(MODEL, BAMBU), (SLICE_INFO, &config(largest + 1))]).sliced);
}

/// One tag, text or comment is held whole, so none may be long.
#[rstest]
#[case::text("<model>", "x", "</model>")]
#[case::comment("<model><!--", "x", "--></model>")]
#[case::attribute("<model a='", "x", "'/>")]
#[case::attributes("<model", " a='1'", "/>")]
#[case::name("<", "x", "/>")]
#[case::spaces("<model/>", " ", "")]
#[case::instruction("<model><?a ", "x", "?></model>")]
#[case::namespaces("<model", " xmlns:a='b'", "/>")]
fn nothing_long_is_held(#[case] start: &str, #[case] piece: &str, #[case] end: &str) {
    let model = |length: usize| {
        let mut middle = String::with_capacity(length + piece.len());
        // Each attribute has its own name.
        let mut number = 0;
        while middle.len() < length {
            number += 1;
            let name = format!("a{number}=");
            middle += &piece.replace("a=", &name);
        }
        format!("{start}{middle}{end}")
    };
    assert!(is_unreadable(&found(&[(MODEL, &model(LONGEST_TAG + 1))])));
    assert!(!is_unreadable(&found(&[(MODEL, &model(500))])));
}

#[test]
fn elements_may_be_1000_deep() {
    let model = |depth: usize| format!("{}{}", "<a>".repeat(depth), "</a>".repeat(depth));
    assert!(!is_unreadable(&found(&[(MODEL, &model(DEEPEST))])));
    assert!(is_unreadable(&found(&[(MODEL, &model(DEEPEST + 1))])));
}

/// The XML crate copies the namespaces for every element.
#[test]
fn few_namespaces_may_be_declared() {
    let model = |count: usize| {
        let mut model = "<model".to_owned();
        for number in 0..count {
            write!(model, " xmlns:a{number}='b'").unwrap();
        }
        model + "/>"
    };
    // Two are always there, and one more is that there is none.
    assert!(!is_unreadable(&found(&[(
        MODEL,
        &model(MOST_NAMESPACES - 3)
    )])));
    assert!(is_unreadable(&found(&[(
        MODEL,
        &model(MOST_NAMESPACES + 1)
    )])));
}

/// An object can be printed many times, so a short file could make a very long list.
#[test]
fn a_name_that_is_used_often_counts_each_time() {
    let name = "x".repeat(MOST_KEPT / 200);
    let model = |times: usize| {
        let printed = "<item objectid='1'/>".repeat(times);
        format!("<model><object id='1' name='{name}'/>{printed}</model>")
    };
    let printed = found(&[(MODEL, &model(100))]).plates.remove(0).objects;
    assert_eq!(printed.len(), 100);
    assert!(is_unreadable(&found(&[(MODEL, &model(300))])));

    let settings = |plates: usize| {
        let on_plate = "<plate><model_instance><metadata key='object_id' value='1'/>\
                        </model_instance></plate>";
        format!(
            "<config><object id='1'><metadata key='name' value='{name}'/></object>{}</config>",
            on_plate.repeat(plates)
        )
    };
    let with = |plates: usize| found(&[(MODEL, BAMBU), (MODEL_SETTINGS, &settings(plates))]);
    assert_eq!(with(100).plates.len(), 100);
    assert!(is_unreadable(&with(300)));
}

#[rstest]
#[case::of_a_sliced_file(SLICE_INFO)]
#[case::of_a_project(MODEL_SETTINGS)]
fn a_file_has_at_most_1000_filaments(#[case] entry: &str) {
    let config = |count: usize| {
        let mut config = "<config>".to_owned();
        for number in 1..=count {
            let filament = match entry {
                SLICE_INFO => format!("<plate><filament id='{number}'/></plate>"),
                _ => format!(
                    "<object id='{number}'><metadata key='extruder' value='{number}'/><part/></object>\
                     <plate><model_instance><metadata key='object_id' value='{number}'/>\
                     </model_instance></plate>"
                ),
            };
            config += &filament;
        }
        config + "</config>"
    };
    let with = |count: usize| found(&[(MODEL, BAMBU), (entry, &config(count))]);
    assert_eq!(with(MOST_FILAMENTS).model_filaments.len(), MOST_FILAMENTS);
    assert!(is_unreadable(&with(MOST_FILAMENTS + 1)));
}

/// The rest of a very long list is passed over, and so is what isn't a text.
#[test]
fn a_projects_lists_can_have_anything_in_them() {
    let sliced = "<config><plate><filament id='1'/><filament id='2'/><filament id='20000'/></plate></config>";
    let long = r#""PLA","#.repeat(20_000);
    let project = format!(
        r#"{{"filament_type": [1], "filament_colour": [{{"a": [1]}}, "123456"],
            "other": [null, true, -1, 1.5], "filament_type": [[["x"]], {long} "PLA"]}}"#
    );
    let entries = [
        (MODEL, BAMBU),
        (SLICE_INFO, sliced),
        (PROJECT_SETTINGS, &project),
    ];
    let filaments = found(&entries).model_filaments;
    let said = filaments
        .iter()
        .map(|it| (it.material.as_deref(), it.color.as_deref()));
    let said: Vec<_> = said.collect();
    assert_eq!(
        said,
        [(None, None), (Some("PLA"), Some("123456")), (None, None)]
    );

    for value in ["null", "true", "-1", "1", "1.5", "\"x\"", "{\"a\": 1}"] {
        let project = format!(r#"{{"filament_type": {value}}}"#);
        let entries = [
            (MODEL, BAMBU),
            (SLICE_INFO, sliced),
            (PROJECT_SETTINGS, &project),
        ];
        assert_eq!(found(&entries).model_filaments[0].material, None);
    }
}

// --- Kinds of zip ------------------------------------------------------------------------------

/// The same zip with the end that one over 4 GB has, and maybe with something before all of it.
fn with_large_end(zip: &[u8], before: &[u8]) -> Vec<u8> {
    let (zip, end) = zip.split_at(zip.len() - 22);
    let (count, size, start) = (&end[8..10], &end[12..16], &end[16..20]);
    let mut large = [before, zip].concat();
    let count = [count, &[0; 6]].concat();
    large.extend(b"PK\x06\x06");
    large.extend(44_u64.to_le_bytes());
    large.extend([45, 0, 45, 0, 0, 0, 0, 0, 0, 0, 0, 0]);
    large.extend([&count[..], &count, size, &[0; 4], start, &[0; 4]].concat());
    large.extend(b"PK\x06\x07\0\0\0\0");
    large.extend((zip.len() as u64).to_le_bytes());
    large.extend(1_u32.to_le_bytes());
    large.extend(b"PK\x05\x06\0\0\0\0");
    large.extend([0xFF; 12]);
    large.extend([0, 0]);
    large
}

fn kind(zip: Vec<u8>) -> Result<bool, NoArchive> {
    let read = read_details(Cursor::new(zip.clone()), &Steps::none());
    let archive = Archive::open(Cursor::new(zip));
    let is_model = archive.map(|archive| archive.has(MODEL))?;
    assert_eq!(is_model, !is_unreadable(&read));
    Ok(is_model)
}

#[test]
fn a_zip_can_have_the_end_of_a_large_one() {
    let small = zipped(&[(MODEL, BAMBU)]);
    assert_eq!(kind(with_large_end(&small, b"")), Ok(true));
    assert_eq!(kind(with_large_end(&small, b"something else")), Ok(true));

    // Something wrong with each part of it: with those, Python takes it for no zip at all.
    let large = with_large_end(&small, b"");
    let from_end = |place: usize| large.len() - 22 - place;
    for (what, place) in [
        ("the size of the end", from_end(76 - 4)),
        ("the size of the directory", from_end(76 - 40)),
        ("the start of the directory", from_end(76 - 48)),
        ("the sign of the end", from_end(76)),
        ("the disk", from_end(20 - 4)),
        ("where the end is", from_end(20 - 8)),
        ("the number of disks", from_end(20 - 16)),
    ] {
        let mut broken = large.clone();
        broken[place] = broken[place].wrapping_add(100);
        assert_eq!(kind(broken), Err(NoArchive::AnotherKind), "{what}");
    }
    // Too short to have such an end, though it says so.
    let mut short = b"PK\x06\x07".to_vec();
    short.extend([0; 16]);
    short.extend(b"PK\x05\x06");
    short.extend([0; 18]);
    assert_eq!(kind(short), Err(NoArchive::AnotherKind));
}

/// The notes after the name of the only entry in the directory.
fn with_notes(zip: &[u8], name: &str, notes: &[u8]) -> Vec<u8> {
    let (rest, end) = zip.split_at(zip.len() - 22);
    let directory = rest.len() - 46 - name.len();
    let mut zip = rest.to_vec();
    zip[directory + 30..directory + 32]
        .copy_from_slice(&u16::try_from(notes.len()).unwrap().to_le_bytes());
    zip.extend(notes);
    let mut end = end.to_vec();
    let size = u32::try_from(46 + name.len() + notes.len()).unwrap();
    end[12..16].copy_from_slice(&size.to_le_bytes());
    zip.extend(end);
    zip
}

fn note(kind: u16, content: &[u8]) -> Vec<u8> {
    let length = u16::try_from(content.len()).unwrap();
    [&kind.to_le_bytes(), &length.to_le_bytes(), content].concat()
}

#[test]
fn an_entry_can_have_its_name_in_the_notes() {
    let zip = zipped(&[("a", BAMBU)]);
    let checksum = |name: &[u8]| {
        let mut checksum = flate2::Crc::new();
        checksum.update(name);
        checksum.sum().to_le_bytes()
    };
    let named = |version: u8, of: &[u8], name: &[u8]| {
        let content = [&[version], &checksum(of)[..], name].concat();
        kind(with_notes(&zip, "a", &note(0x7075, &content)))
    };
    assert_eq!(named(1, b"a", b"3D/3dmodel.model"), Ok(true));
    assert_eq!(named(1, b"a", b"3D/3dmodel.model\0.txt"), Ok(true));
    // For another name, of another version, and empty: then it doesn't count.
    assert_eq!(named(1, b"b", b"3D/3dmodel.model"), Ok(false));
    assert_eq!(named(2, b"a", b"3D/3dmodel.model"), Ok(false));
    assert_eq!(named(1, b"a", b""), Ok(false));
    assert_eq!(named(1, b"a", b"\xFF"), Err(NoArchive::Broken));
    assert_eq!(
        kind(with_notes(&zip, "a", &note(0x7075, b"\x01"))),
        Err(NoArchive::Broken)
    );
}

#[test]
fn an_entry_can_have_its_sizes_in_the_notes() {
    let name = "3D/3dmodel.model";
    let zip = zipped(&[(name, BAMBU)]);
    let directory = zip.len() - 22 - 46 - name.len();
    let packed: [u8; 4] = zip[directory + 20..directory + 24].try_into().unwrap();
    let mut large = zip.clone();
    large[directory + 20..directory + 28].fill(0xFF);
    large[directory + 42..directory + 46].fill(0xFF);
    let numbers = [BAMBU.len() as u64, u32::from_le_bytes(packed).into(), 0];
    let numbers: Vec<u8> = numbers.into_iter().flat_map(u64::to_le_bytes).collect();
    let with = |notes: &[u8]| kind(with_notes(&large, name, notes));

    assert_eq!(with(&[note(9, b"x"), note(1, &numbers)].concat()), Ok(true));
    assert_eq!(with(&note(1, &numbers[..20])), Err(NoArchive::Broken));
    assert_eq!(with(&note(1, b"")), Err(NoArchive::Broken));
    assert_eq!(with(&[1, 0, 9, 0]), Err(NoArchive::Broken));
}

/// How a few thousand bytes unpack to terabytes: every entry has the contents of the next inside.
#[test]
fn entries_that_overlap_arent_read() {
    let mut zip = zipped(&[(MODEL, BAMBU), ("other", "x")]);
    // The directory says that the second entry starts inside the first.
    let last = zip.len() - 22 - 5 - 46;
    zip[last + 42..last + 46].copy_from_slice(&50_u32.to_le_bytes());
    assert!(is_unreadable(&read_details(
        Cursor::new(zip),
        &Steps::none()
    )));
}
