//! Finding the few entries of a zip that are read, and unpacking them.
//!
//! The `zip` crate isn't used for this. It reads the whole directory into memory, where 95 MB can
//! name two million entries, and of two entries with one name it takes the last. This reads the
//! directory once and keeps the four entries that matter. What it accepts is what Python's
//! `zipfile` does, which read these files before.

use std::cmp::min;
use std::collections::HashMap;
use std::io::{self, BufReader, ErrorKind, Read, Seek, SeekFrom};

use flate2::Crc;
use flate2::read::DeflateDecoder;

use super::limits::{Limits, MOST_ENTRIES, PIECE, Unreadable};
use super::{MODEL, MODEL_SETTINGS, PROJECT_SETTINGS, SLICE_INFO};

const WANTED: [&str; 4] = [MODEL, MODEL_SETTINGS, PROJECT_SETTINGS, SLICE_INFO];

/// The end of a zip: 22 bytes that say where its directory is, and a comment.
const END: usize = 22;
const LONGEST_COMMENT: usize = 0xFFFF;
/// Before it, in a zip for large files: 56 bytes that say it again, and 20 that say where those
/// are.
const LARGE_END: usize = 56;
const LARGE_END_LOCATOR: usize = 20;
/// What the directory has for an entry, and what stands before the entry itself, each without the
/// name and the notes after it.
const IN_DIRECTORY: usize = 46;
const BEFORE_ENTRY: usize = 30;

/// The newest version of the format that is understood: 6.3.
const NEWEST_VERSION: u8 = 63;
/// The bits that say an entry is encrypted, and that it is a patch for another file or strongly
/// encrypted.
const ENCRYPTED: u16 = 0x1;
const CANT_BE_UNPACKED: u16 = 0x20 | 0x40;
/// A size or place that is in the notes for large files instead.
const IN_NOTES: u32 = 0xFFFF_FFFF;

#[derive(Debug, PartialEq)]
pub enum NoArchive {
    /// It isn't a zip at all.
    AnotherKind,
    /// It is one, but its directory can't be read.
    Broken,
}

/// Any mistake in the directory.
impl From<io::Error> for NoArchive {
    fn from(_: io::Error) -> Self {
        Self::Broken
    }
}

pub struct Archive<F> {
    file: F,
    /// By their names in small letters. The first of several with one name.
    entries: HashMap<&'static str, Entry>,
    count: usize,
    has_slicer_configs: bool,
    /// Where each entry starts, and then the directory. Only as many as are read.
    starts: Vec<i128>,
}

#[derive(Clone)]
struct Entry {
    /// As the directory has it.
    name: Vec<u8>,
    flags: u16,
    compression: u16,
    checksum: u32,
    packed: u64,
    unpacked: u64,
    start: i128,
}

/// Where the directory is.
struct Directory {
    start: u64,
    size: u64,
    /// What stands before the zip, such as a program that unpacks it: the places in the directory
    /// don't count it.
    before: i128,
}

impl<F: Read + Seek> Archive<F> {
    /// Read its directory.
    pub fn open(mut file: F) -> Result<Self, NoArchive> {
        // Python takes a zip with a broken end for no zip.
        let end = find_end(&mut file).ok().flatten();
        let directory = end.ok_or(NoArchive::AnotherKind)?;
        let directory = directory.ok_or(NoArchive::Broken)?;

        file.seek(SeekFrom::Start(directory.start))?;
        let mut content = BufReader::with_capacity(PIECE, (&mut file).take(directory.size));
        let mut entries = HashMap::new();
        let mut starts = vec![directory.start.into()];
        let (mut read, mut count, mut has_slicer_configs) = (0, 0, false);
        while read < directory.size {
            let (name, entry, length) = next_entry(&mut content, directory.before)?;
            read += length;
            count += 1;
            if starts.len() <= MOST_ENTRIES {
                starts.push(entry.start);
            }
            has_slicer_configs |= name.starts_with("metadata/") && name.ends_with(".config");
            if let Some(wanted) = WANTED.into_iter().find(|wanted| *wanted == name) {
                entries.entry(wanted).or_insert(entry);
            }
        }
        drop(content);
        Ok(Self {
            file,
            entries,
            count,
            has_slicer_configs,
            starts,
        })
    }

    pub fn has(&self, name: &str) -> bool {
        self.entries.contains_key(name)
    }

    pub fn has_too_many_entries(&self) -> bool {
        self.count > MOST_ENTRIES
    }

    /// Whether a slicer of Bambu Studio's family made it.
    pub fn has_slicer_configs(&self) -> bool {
        self.has_slicer_configs
    }

    /// Start to unpack an entry. Reading from it fails once more than `most` bytes came out, when
    /// the time is up, and when it isn't what the directory says.
    pub fn unpack<'a>(
        &'a mut self,
        name: &str,
        most: u64,
        limits: &'a Limits<'a>,
    ) -> Result<Unpacking<'a, F>, Unreadable> {
        let entry = self.entries.get(name).ok_or(Unreadable)?;
        find_contents(&mut self.file, entry, &self.starts).map_err(|_| Unreadable)?;
        let packed = (&mut self.file).take(entry.packed);
        let contents = match entry.compression {
            0 => Contents::AsItIs(packed),
            8 => Contents::Deflated(DeflateDecoder::new(packed)),
            _ => return Err(Unreadable),
        };
        Ok(Unpacking {
            contents,
            left: entry.unpacked,
            expected: entry.checksum,
            checksum: Crc::new(),
            may_come: most,
            limits,
        })
    }

    /// Whether an entry that is read is encrypted, in the way that a password opens. No slicer does
    /// that. An entry that can't be unpacked in any case is only broken.
    pub fn is_encrypted(&self) -> bool {
        let mut entries = self.entries.values();
        entries.any(|entry| entry.flags & (ENCRYPTED | CANT_BE_UNPACKED) == ENCRYPTED)
    }
}

/// Go to where the contents of an entry start.
fn find_contents<F: Read + Seek>(file: &mut F, entry: &Entry, starts: &[i128]) -> io::Result<()> {
    if entry.flags & CANT_BE_UNPACKED != 0 {
        return Err(broken());
    }
    let start = u64::try_from(entry.start).map_err(|_| broken())?;
    file.seek(SeekFrom::Start(start))?;
    let head: [u8; BEFORE_ENTRY] = read_array(file)?;
    let (name_length, notes_length) = (u16_at(&head, 26), u16_at(&head, 28));
    let mut name = vec![0; name_length.into()];
    file.read_exact(&mut name)?;
    if !head.starts_with(b"PK\x03\x04") || name != entry.name {
        return Err(broken());
    }
    let contents = file.seek(SeekFrom::Current(notes_length.into()))?;
    let end = i128::from(contents) + i128::from(entry.packed);
    // Entries that share their contents are how a small file unpacks to a very large one.
    let next = starts.iter().filter(|start| **start > entry.start).min();
    let is_alone = starts.iter().filter(|start| **start == entry.start).count() == 1;
    if is_alone && next.is_none_or(|next| end > *next) {
        return Err(broken());
    }
    Ok(())
}

/// The contents of an entry as they come out.
pub struct Unpacking<'a, F: Read> {
    contents: Contents<'a, F>,
    /// How much is still to come, going by the directory. The rest is cut off, as Python does.
    left: u64,
    expected: u32,
    checksum: Crc,
    /// How much may still come.
    may_come: u64,
    limits: &'a Limits<'a>,
}

enum Contents<'a, F: Read> {
    AsItIs(io::Take<&'a mut F>),
    Deflated(DeflateDecoder<io::Take<&'a mut F>>),
}

impl<F: Read> Read for Unpacking<'_, F> {
    fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
        if self.limits.time_is_up() {
            return Err(io::Error::from(ErrorKind::TimedOut));
        }
        let wanted = min(buffer.len(), PIECE);
        let wanted = min(wanted, usize::try_from(self.left).unwrap_or(PIECE));
        if buffer.is_empty() {
            return Ok(0);
        }
        let buffer = &mut buffer[..wanted];
        let length = match &mut self.contents {
            Contents::AsItIs(contents) => contents.read(buffer)?,
            Contents::Deflated(contents) => contents.read(buffer)?,
        };
        self.checksum.update(&buffer[..length]);
        self.left -= length as u64;
        self.may_come = self
            .may_come
            .checked_sub(length as u64)
            .ok_or_else(broken)?;
        if length == 0 && self.checksum.sum() != self.expected {
            return Err(broken());
        }
        Ok(length)
    }
}

/// Look for the end of the zip. None: this is no zip. Inside: None if it can't be right.
fn find_end<F: Read + Seek>(file: &mut F) -> io::Result<Option<Option<Directory>>> {
    let size = file.seek(SeekFrom::End(0))?;
    // The end is the last thing in the file, unless there is a comment. A comment is searched for
    // from its end, because the same bytes could be in the contents.
    let from = size.saturating_sub((END + LONGEST_COMMENT) as u64);
    file.seek(SeekFrom::Start(from))?;
    let mut last = Vec::new();
    file.take((END + LONGEST_COMMENT) as u64)
        .read_to_end(&mut last)?;
    let is_end = |at: &usize| last[*at..].starts_with(b"PK\x05\x06");
    let without_comment = last.len().checked_sub(END);
    let without_comment = without_comment.filter(|at| is_end(at) && last.ends_with(&[0, 0]));
    let at = without_comment.or_else(|| (0..last.len()).rev().find(is_end));
    let Some((at, end)) = at.and_then(|at| Some((at, last.get(at..at + END)?))) else {
        return Ok(None);
    };
    let place = from + at as u64;
    let small = (place, u32_at(end, 12).into(), u32_at(end, 16).into());
    let (place, size, start) = find_large_end(file, place)?.unwrap_or(small);
    let directory = place.checked_sub(size).map(|found| Directory {
        start: found,
        size,
        before: i128::from(found) - i128::from(start),
    });
    Ok(Some(directory))
}

/// The end of a zip for large files, if there is one before `end`: where it is, and the size and
/// the start of the directory.
fn find_large_end<F: Read + Seek>(file: &mut F, end: u64) -> io::Result<Option<(u64, u64, u64)>> {
    let Some(locator_place) = end.checked_sub(LARGE_END_LOCATOR as u64) else {
        return Ok(None);
    };
    file.seek(SeekFrom::Start(locator_place))?;
    let locator: [u8; LARGE_END_LOCATOR] = read_array(file)?;
    if !locator.starts_with(b"PK\x06\x07") {
        return Ok(None);
    }
    let (disk, said, disks) = (
        u32_at(&locator, 4),
        u64_at(&locator, 8),
        u32_at(&locator, 16),
    );
    let last_place = locator_place
        .checked_sub(LARGE_END as u64)
        .ok_or_else(broken)?;
    if disk != 0 || disks > 1 || said > last_place {
        return Err(broken());
    }
    let mut read_at = |place: u64| -> io::Result<[u8; LARGE_END]> {
        file.seek(SeekFrom::Start(place))?;
        read_array(file)
    };
    let is_right = |found: &[u8]| found.starts_with(b"PK\x06\x06");
    let (mut place, mut found) = (said, read_at(said)?);
    if !is_right(&found) {
        // Something may stand before the zip, so the place that it says isn't right.
        (place, found) = (last_place, read_at(last_place)?);
    }
    let (size, start) = (u64_at(&found, 40), u64_at(&found, 48));
    let length = u128::from(u64_at(&found, 4)) + 12;
    if !is_right(&found)
        || u128::from(start) + u128::from(size) != u128::from(said)
        || length != u128::from(last_place - place) + LARGE_END as u128
    {
        return Err(broken());
    }
    Ok(Some((place, size, start)))
}

/// Read what the directory says of the next entry: its name in small letters, the entry, and how
/// long all of it is.
fn next_entry(directory: &mut impl Read, before: i128) -> io::Result<(String, Entry, u64)> {
    let head: [u8; IN_DIRECTORY] = read_array(directory)?;
    if !head.starts_with(b"PK\x01\x02") || head[6] > NEWEST_VERSION {
        return Err(broken());
    }
    let lengths = [28, 30, 32].map(|at| u16_at(&head, at));
    let mut name = vec![0; lengths[0].into()];
    directory.read_exact(&mut name)?;
    let mut notes = vec![0; lengths[1].into()];
    directory.read_exact(&mut notes)?;
    let mut comment = vec![0; lengths[2].into()];
    directory.read_exact(&mut comment)?;

    let mut entry = Entry {
        name,
        flags: u16_at(&head, 8),
        compression: u16_at(&head, 10),
        checksum: u32_at(&head, 16),
        packed: u32_at(&head, 20).into(),
        unpacked: u32_at(&head, 24).into(),
        start: u32_at(&head, 42).into(),
    };
    let other_name = read_notes(&notes, &mut entry)?;
    entry.start += before;
    let name = other_name.as_deref().unwrap_or(&entry.name);
    // Only ASCII letters matter for the names that are looked for.
    let name = name.split(|byte| *byte == 0).next().unwrap_or_default();
    let name = String::from_utf8_lossy(name).to_ascii_lowercase();
    let length = lengths.into_iter().map(u64::from).sum::<u64>() + IN_DIRECTORY as u64;
    Ok((name, entry, length))
}

/// The notes after an entry's name: the sizes and the place of a large one, and its name in
/// Unicode, which is returned.
fn read_notes(mut notes: &[u8], entry: &mut Entry) -> io::Result<Option<Vec<u8>>> {
    let mut other_name = None;
    while notes.len() >= 4 {
        let (kind, length) = (u16_at(notes, 0), usize::from(u16_at(notes, 2)));
        let note = notes.get(4..4 + length).ok_or_else(broken)?;
        notes = &notes[4 + length..];
        match kind {
            0x0001 => {
                let mut numbers = note.chunks(8).map(|number| {
                    let number = number.try_into().map(u64::from_le_bytes);
                    number.map_err(|_| broken())
                });
                let mut next = || numbers.next().unwrap_or_else(|| Err(broken()));
                let in_notes = u64::from(IN_NOTES);
                if [in_notes, u64::MAX].contains(&entry.unpacked) {
                    entry.unpacked = next()?;
                }
                if entry.packed == in_notes {
                    entry.packed = next()?;
                }
                if entry.start == i128::from(IN_NOTES) {
                    entry.start = next()?.into();
                }
            }
            0x7075 => {
                let (head, name) = note.split_at_checked(5).ok_or_else(broken)?;
                let mut checksum = Crc::new();
                checksum.update(&entry.name);
                if head[0] == 1 && u32_at(head, 1) == checksum.sum() {
                    std::str::from_utf8(name).map_err(|_| broken())?;
                    if !name.is_empty() {
                        other_name = Some(name.to_vec());
                    }
                }
            }
            _ => {}
        }
    }
    Ok(other_name)
}

fn broken() -> io::Error {
    io::Error::from(ErrorKind::InvalidData)
}

fn read_array<const LENGTH: usize>(from: &mut impl Read) -> io::Result<[u8; LENGTH]> {
    let mut bytes = [0; LENGTH];
    from.read_exact(&mut bytes)?;
    Ok(bytes)
}

// A zip's numbers have their lowest byte first. What these read is always that long.

fn u16_at(bytes: &[u8], at: usize) -> u16 {
    u16::from_le_bytes([bytes[at], bytes[at + 1]])
}

fn u32_at(bytes: &[u8], at: usize) -> u32 {
    u32::from(u16_at(bytes, at)) | u32::from(u16_at(bytes, at + 2)) << 16
}

fn u64_at(bytes: &[u8], at: usize) -> u64 {
    u64::from(u32_at(bytes, at)) | u64::from(u32_at(bytes, at + 4)) << 32
}
