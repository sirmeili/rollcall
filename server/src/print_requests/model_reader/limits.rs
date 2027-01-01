//! How much of a 3MF is read, and for how long.

use std::cell::Cell;
use std::time::Duration;

use crate::clock::Clock;

/// More entries than this, and the file isn't read.
pub const MOST_ENTRIES: usize = 2_000;
/// What an entry may hold once it is unpacked: the model, most of which is passed over, and each
/// of the slicer's own files.
pub const LARGEST_MODEL: u64 = 500 * 1024 * 1024;
pub const LARGEST_CONFIG: u64 = 20 * 1024 * 1024;
/// The most that is unpacked before the time is looked at again.
pub const PIECE: usize = 64 * 1024;
/// How long reading a file may take, for all of its entries together.
pub const LONGEST: Duration = Duration::from_secs(5);
/// How long one tag, text or comment of an XML file may be, in bytes.
pub const LONGEST_TAG: usize = 1024 * 1024;
/// How deep elements may be inside each other.
pub const DEEPEST: usize = 1_000;
/// How many namespaces may be declared at once. The slicers declare about five.
pub const MOST_NAMESPACES: usize = 100;
/// The names, objects, plates, filaments and parts that are kept of a file, in bytes.
pub const MOST_KEPT: usize = 4 * 1024 * 1024;
/// What each of them counts for besides its text.
const EACH: usize = 64;
/// Each filament is compared with the whole stock.
pub const MOST_FILAMENTS: usize = 1_000;

/// An entry, or the whole file, can't be read. It doesn't matter why: a person is told only what
/// they don't get to see.
#[derive(Debug, PartialEq)]
pub struct Unreadable;

/// What is left for one file.
pub struct Limits<'a> {
    clock: &'a dyn Clock,
    until: Duration,
    /// A cell, because what counts what is kept is being read under the same limits.
    may_keep: Cell<usize>,
}

impl<'a> Limits<'a> {
    pub fn from_now(clock: &'a dyn Clock) -> Self {
        Self {
            clock,
            until: clock.running() + LONGEST,
            may_keep: Cell::new(MOST_KEPT),
        }
    }

    pub fn time_is_up(&self) -> bool {
        self.clock.running() >= self.until
    }

    /// Count something that is kept, with this many bytes of text.
    pub fn count(&self, length: usize) -> Result<(), Unreadable> {
        let left = self.may_keep.get().checked_sub(length.saturating_add(EACH));
        self.may_keep.set(left.ok_or(Unreadable)?);
        Ok(())
    }

    /// Keep a text.
    pub fn keep(&self, text: &str) -> Result<String, Unreadable> {
        self.count(text.len())?;
        Ok(text.to_owned())
    }
}
