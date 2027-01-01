//! Reading XML piece by piece, so that a file of any size takes little memory.
//!
//! The `xml` crate refuses what isn't well-formed. What is well-formed can still be made to do
//! harm: a document type (DTD) can define entities that grow without end or name a file of the
//! server, so it is refused. How deep elements are and how long a tag is have their limits in
//! `limits.rs`.

use std::io::{self, ErrorKind, Read, Seek};
use std::ops::Range;

use xml::ParserConfig;
use xml::attribute::OwnedAttribute;
use xml::name::OwnedName;
use xml::reader::{EventReader, XmlEvent};

use super::archive::{Archive, Unpacking};
use super::limits::{DEEPEST, LONGEST_TAG, Limits, MOST_NAMESPACES, PIECE, Unreadable};

pub struct Xml<'a, F: Read> {
    events: EventReader<Bytes<'a, F>>,
    /// The names of the elements that are open. One in a namespace starts with a colon, so it
    /// isn't mistaken for a name of the slicers' own files, which use none.
    open: Vec<String>,
    /// The last element has ended, and leaves `open` before the next piece is read.
    has_ended: bool,
}

pub enum Piece {
    Start(Element),
    /// A part of the text of the element that is open.
    Text(String),
    End,
}

pub struct Element {
    /// Without its namespace.
    pub name: String,
    attributes: Vec<OwnedAttribute>,
}

impl Element {
    pub fn get(&self, name: &str) -> Option<&str> {
        let found = self
            .attributes
            .iter()
            .find(|attribute| attribute.name.prefix.is_none() && attribute.name.local_name == name);
        found.map(|attribute| attribute.value.as_str())
    }
}

impl<'a, F: Read + Seek> Xml<'a, F> {
    pub fn open(
        archive: &'a mut Archive<F>,
        name: &str,
        most: u64,
        limits: &'a Limits<'a>,
    ) -> Result<Self, Unreadable> {
        let bytes = Bytes {
            source: archive.unpack(name, most, limits)?,
            piece: vec![0; PIECE].into(),
            unread: 0..0,
            since_last_event: 0,
        };
        let config = ParserConfig::new()
            .allow_multiple_root_elements(false)
            .cdata_to_characters(true)
            .whitespace_to_characters(true)
            // Each piece as it comes, so that none gets long.
            .coalesce_characters(false)
            .ignore_comments(false);
        Ok(Self {
            events: EventReader::new_with_config(bytes, config),
            open: Vec::new(),
            has_ended: false,
        })
    }
}

impl<F: Read> Xml<'_, F> {
    /// The next piece, or None at the end of the file.
    pub fn next(&mut self) -> Result<Option<Piece>, Unreadable> {
        if self.has_ended {
            self.open.pop();
            self.has_ended = false;
        }
        loop {
            self.events.source_mut().since_last_event = 0;
            match self.events.next().map_err(|_| Unreadable)? {
                XmlEvent::StartElement {
                    name,
                    attributes,
                    namespace,
                } => {
                    if self.open.len() >= DEEPEST || namespace.0.len() > MOST_NAMESPACES {
                        return Err(Unreadable);
                    }
                    self.open.push(place(&name));
                    let name = name.local_name;
                    return Ok(Some(Piece::Start(Element { name, attributes })));
                }
                XmlEvent::EndElement { .. } => {
                    self.has_ended = true;
                    return Ok(Some(Piece::End));
                }
                XmlEvent::Characters(text) => return Ok(Some(Piece::Text(text))),
                XmlEvent::Doctype { .. } => return Err(Unreadable),
                XmlEvent::EndDocument => return Ok(None),
                _ => {}
            }
        }
    }

    /// How many elements are open, with the one that just started or ended.
    pub fn depth(&self) -> usize {
        self.open.len()
    }

    /// Their names, without the outermost: `["plate", "metadata"]`.
    pub fn place(&self) -> Vec<&str> {
        self.open.iter().skip(1).map(String::as_str).collect()
    }
}

fn place(name: &OwnedName) -> String {
    let namespace = name.namespace.as_deref().unwrap_or_default();
    let colon = if namespace.is_empty() { "" } else { ":" };
    format!("{colon}{}", name.local_name)
}

/// The bytes of an entry for the XML crate, which takes them one by one and holds a whole tag,
/// text or comment. So this counts how long one is.
struct Bytes<'a, F: Read> {
    source: Unpacking<'a, F>,
    piece: Box<[u8]>,
    /// Which bytes of the piece are still to be read.
    unread: Range<usize>,
    since_last_event: usize,
}

impl<F: Read> Read for Bytes<'_, F> {
    fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
        if self.unread.is_empty() {
            self.unread = 0..self.source.read(&mut self.piece)?;
        }
        let length = self.unread.len().min(buffer.len());
        self.since_last_event += length;
        if self.since_last_event > LONGEST_TAG {
            return Err(io::Error::from(ErrorKind::InvalidData));
        }
        let start = self.unread.start;
        buffer[..length].copy_from_slice(&self.piece[start..start + length]);
        self.unread.start += length;
        Ok(length)
    }
}
