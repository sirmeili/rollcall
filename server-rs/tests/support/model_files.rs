//! Model files to upload: small 3MFs made of the texts that matter, broken ones, and STLs. The
//! owner's real files are the Python server's fixtures.

use std::fs;
use std::io::{Cursor, Write};
use std::path::{Path, PathBuf};

use percent_encoding::{NON_ALPHANUMERIC, percent_encode};
use reqwest::Method;
use serde_json::{Value, json};
use zip::write::SimpleFileOptions;
use zip::{CompressionMethod, ZipWriter};

use super::answer::{Answer, send};
use super::requests::{Desk, REQUESTS};
use super::shelf::done;

pub const MODEL: &str = "3D/3dmodel.model";
pub const MODEL_SETTINGS: &str = "Metadata/model_settings.config";
pub const PROJECT_SETTINGS: &str = "Metadata/project_settings.config";
pub const SLICE_INFO: &str = "Metadata/slice_info.config";

pub const ASCII_STL: &[u8] = b"solid cube\n  facet normal 0 0 1\n  endfacet\nendsolid cube\n";

/// One of the owner's files, whole.
pub fn real(name: &str) -> Vec<u8> {
    let fixtures = "../server/tests/print_requests/fixtures/3mf";
    let folder = Path::new(env!("CARGO_MANIFEST_DIR")).join(fixtures);
    fs::read(folder.join(name)).unwrap()
}

/// A zip with these entries, in this order.
pub fn zip(entries: &[(&str, &[u8])]) -> Vec<u8> {
    zip_with(CompressionMethod::Deflated, entries)
}

pub fn zip_with(method: CompressionMethod, entries: &[(&str, &[u8])]) -> Vec<u8> {
    let mut zip = ZipWriter::new(Cursor::new(Vec::new()));
    let options = SimpleFileOptions::default().compression_method(method);
    for (name, content) in entries {
        zip.start_file(*name, options).unwrap();
        zip.write_all(content).unwrap();
    }
    zip.finish().unwrap().into_inner()
}

/// A 3MF with this model, and maybe other entries.
pub fn three_mf(model: &str, others: &[(&str, &str)]) -> Vec<u8> {
    let mut entries = vec![(MODEL, model.as_bytes())];
    entries.extend(others.iter().map(|(name, text)| (*name, text.as_bytes())));
    zip(&entries)
}

/// The model of a file that this slicer wrote, with more of it inside.
pub fn model_by(slicer: &str, more: &str) -> String {
    format!(
        "<model xmlns=\"http://schemas.microsoft.com/3dmanufacturing/core/2015/02\">\
         <metadata name=\"Application\">{slicer}</metadata>{more}</model>"
    )
}

/// Where the directory of a zip has the entry with this name, and where the entry itself is.
pub fn places_of(zip: &[u8], name: &str) -> (usize, usize) {
    let find = |signature: &[u8], name_at: usize| {
        let is_it = |at: &usize| {
            zip[*at..].starts_with(signature)
                && zip.get(at + name_at..at + name_at + name.len()) == Some(name.as_bytes())
        };
        (0..zip.len()).find(is_it).expect("the zip has the entry")
    };
    (find(b"PK\x01\x02", 46), find(b"PK\x03\x04", 30))
}

pub fn binary_stl(header: &str, triangles: u32) -> Vec<u8> {
    let mut stl = format!("{header:<80}").into_bytes();
    stl.extend(triangles.to_le_bytes());
    stl.extend(vec![0; 50 * triangles as usize]);
    stl
}

impl Desk {
    pub async fn upload(&self, session: &str, name: &str, content: Vec<u8>) -> Answer {
        let name = percent_encode(name.as_bytes(), NON_ALPHANUMERIC);
        let path = format!("{REQUESTS}/uploads?name={name}");
        let request = self.shelf.server.write(Method::POST, &path, session);
        let request = request.header("Content-Type", "application/octet-stream");
        send(request.body(content)).await
    }

    /// Upload one as rita. What she is told.
    pub async fn uploaded(&self, name: &str, content: Vec<u8>) -> Value {
        let answer = self.upload(&self.rita, name, content).await;
        assert_eq!(answer.status, 201, "{}", answer.text);
        answer.json()
    }

    /// What was read from it.
    pub async fn details(&self, content: Vec<u8>) -> Value {
        self.uploaded("model.3mf", content).await["details"].clone()
    }

    /// Submit a request with an upload, as rita. As she sees it.
    pub async fn submitted_with(&self, upload: &Value) -> Value {
        let filaments = upload["details"]["model_filaments"].as_array();
        let choice =
            |filament: &Value| json!({"product_id": 1, "model_filament": filament["number"]});
        let mut choices: Vec<Value> = filaments.into_iter().flatten().map(choice).collect();
        if choices.is_empty() {
            choices.push(json!({"product_id": 1}));
        }
        let id = self
            .submitted(json!({"upload_id": upload["id"], "choices": choices, "notes": ""}))
            .await;
        done(self.get(&self.rita, &format!("/{id}")).await)
    }

    /// The folder with the files of requests. It is there once something was uploaded.
    pub fn files(&self) -> PathBuf {
        let folder = self.shelf.server.program.folder.path();
        folder.join("request-files")
    }

    /// How many files are kept.
    pub fn number_of_files(&self) -> usize {
        fs::read_dir(self.files()).map_or(0, Iterator::count)
    }
}
