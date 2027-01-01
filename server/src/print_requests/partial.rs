//! A file that is being uploaded. It is written piece by piece, and never held whole.

use std::fs::{self, File, OpenOptions};
use std::io::{self, Write};
use std::path::{Path, PathBuf};

use sha2::{Digest, Sha256};

use super::files::delete_at;
use crate::decoder::to_hex;

/// Until it is kept, dropping this deletes the file. So nothing stays of one that is refused, is
/// too large, or whose client goes away, wherever that happens.
pub struct Partial {
    pub file: File,
    pub size: u64,
    path: PathBuf,
    hash: Sha256,
    is_kept: bool,
}

impl Partial {
    /// Start a file in this folder, which is made if there is none.
    pub fn create(folder: &Path, stored_name: &str) -> io::Result<Self> {
        fs::create_dir_all(folder)?;
        let path = folder.join(format!("{stored_name}.part"));
        let file = OpenOptions::new()
            .read(true)
            .write(true)
            .create_new(true)
            .open(&path)?;
        Ok(Self {
            file,
            size: 0,
            path,
            hash: Sha256::new(),
            is_kept: false,
        })
    }

    pub fn write(&mut self, piece: &[u8]) -> io::Result<()> {
        self.file.write_all(piece)?;
        self.hash.update(piece);
        self.size += piece.len() as u64;
        Ok(())
    }

    /// The hash of all of it, as the database has it.
    pub fn hash(&self) -> String {
        to_hex(&self.hash.clone().finalize()).to_lowercase()
    }

    /// Give it the name that it is stored under.
    pub fn rename(&mut self, stored_name: &str) -> io::Result<()> {
        let path = self.path.with_file_name(stored_name);
        fs::rename(&self.path, &path)?;
        self.path = path;
        Ok(())
    }

    /// The database knows it now.
    pub fn keep(mut self) {
        self.is_kept = true;
    }
}

impl Drop for Partial {
    fn drop(&mut self) {
        if !self.is_kept {
            delete_at(&self.path);
        }
    }
}
