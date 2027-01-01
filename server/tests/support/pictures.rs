//! Pictures to upload as photos, and reading those that the server made of them.
//!
//! Each is 48 x 32 pixels, or a multiple of it, with a red, a green, a blue and a white quarter,
//! so that a test sees how it was turned. `jpeg` and `png` make plain ones. The unusual ones are in
//! tests/pictures/, as Pillow wrote them.

use std::fs;
use std::io::Cursor;
use std::path::Path;

use image::codecs::jpeg::JpegEncoder;
use image::{ExtendedColorType, ImageEncoder, ImageFormat, RgbImage};
use reqwest::Method;
use reqwest::header::HeaderMap;
use serde_json::{Value, json};

use super::answer::{Answer, send};
use super::callers::cookie;
use super::requests::{Desk, REQUESTS};
use super::shelf::done;

pub const SIZE: (u32, u32) = (48, 32);

pub type Color = [u8; 3];
pub const RED: Color = [200, 30, 30];
pub const GREEN: Color = [30, 180, 40];
pub const BLUE: Color = [30, 50, 200];
pub const WHITE: Color = [240, 240, 240];

/// Something that only the metadata of a picture says.
const CAMERA: &str = "Pocket Phone";
const PLACE: &str = "51.5 N, 0.1 W";

pub fn of_file(name: &str) -> Vec<u8> {
    let folder = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/pictures");
    fs::read(folder.join(name)).unwrap()
}

/// The quarters, each `scale` times as large.
fn quarters(scale: u32) -> RgbImage {
    let (width, height) = (SIZE.0 * scale, SIZE.1 * scale);
    RgbImage::from_fn(width, height, |x, y| {
        let color = match (x < width / 2, y < height / 2) {
            (true, true) => RED,
            (false, true) => GREEN,
            (true, false) => BLUE,
            (false, false) => WHITE,
        };
        image::Rgb(color)
    })
}

/// A JPEG from a camera, which says where it was taken and how it was held.
pub fn jpeg(orientation: u8) -> Vec<u8> {
    jpeg_of(1, orientation)
}

pub fn jpeg_of(scale: u32, orientation: u8) -> Vec<u8> {
    let picture = quarters(scale);
    let mut jpeg = Vec::new();
    let mut encoder = JpegEncoder::new_with_quality(&mut jpeg, 95);
    encoder.set_exif_metadata(exif(orientation)).unwrap();
    let profile = b"not really a color profile".to_vec();
    encoder.set_icc_profile(profile).unwrap();
    let (width, height) = picture.dimensions();
    encoder
        .write_image(&picture, width, height, ExtendedColorType::Rgb8)
        .unwrap();
    jpeg
}

/// A PNG with the same metadata, and a text.
pub fn png(orientation: u8) -> Vec<u8> {
    let picture = quarters(1);
    write_png(SIZE, png::ColorType::Rgb, &picture, Some(orientation))
}

/// A PNG of one color that is see-through: red, green, blue and how opaque it is.
pub fn see_through_png(color: [u8; 4]) -> Vec<u8> {
    let pixels = color.repeat((SIZE.0 * SIZE.1) as usize);
    write_png(SIZE, png::ColorType::Rgba, &pixels, None)
}

/// A black PNG of this size, which is a small file.
pub fn black_png(width: u32, height: u32) -> Vec<u8> {
    let mut file = Vec::new();
    let mut encoder = png::Encoder::new(&mut file, width, height);
    encoder.set_color(png::ColorType::Grayscale);
    encoder.set_depth(png::BitDepth::One);
    let mut writer = encoder.write_header().unwrap();
    let row = width.div_ceil(8) as usize;
    let pixels = vec![0; row * height as usize];
    writer.write_image_data(&pixels).unwrap();
    writer.finish().unwrap();
    file
}

fn write_png(
    (width, height): (u32, u32),
    color: png::ColorType,
    pixels: &[u8],
    orientation: Option<u8>,
) -> Vec<u8> {
    let mut file = Vec::new();
    let mut encoder = png::Encoder::new(&mut file, width, height);
    encoder.set_color(color);
    if orientation.is_some() {
        let place = PLACE.to_owned();
        encoder
            .add_text_chunk("Location".to_owned(), place)
            .unwrap();
    }
    let mut writer = encoder.write_header().unwrap();
    if let Some(orientation) = orientation {
        let kind = png::chunk::ChunkType(*b"eXIf");
        writer.write_chunk(kind, &exif(orientation)).unwrap();
    }
    writer.write_image_data(pixels).unwrap();
    writer.finish().unwrap();
    file
}

/// Exif data with a camera's name and how it was held.
fn exif(orientation: u8) -> Vec<u8> {
    let mut exif = b"MM\0\x2a\0\0\0\x08".to_vec();
    exif.extend([0, 2]);
    let after = 8 + 2 + 2 * 12 + 4;
    exif.extend([
        0x01,
        0x0f,
        0,
        2,
        0,
        0,
        0,
        CAMERA.len() as u8,
        0,
        0,
        0,
        after,
    ]);
    exif.extend([0x01, 0x12, 0, 3, 0, 0, 0, 1, 0, orientation, 0, 0]);
    exif.extend([0; 4]);
    exif.extend(CAMERA.as_bytes());
    exif
}

// --- Uploading and downloading -----------------------------------------------------------------

/// Upload what may be a photo. `query` comes after the path, such as `?name=lamp.jpg`.
pub async fn upload(desk: &Desk, session: &str, query: &str, content: Vec<u8>) -> Answer {
    let path = format!("{REQUESTS}/photo-uploads{query}");
    let request = desk.shelf.server.write(Method::POST, &path, session);
    send(request.body(content)).await
}

/// Upload a photo, and return its ID.
pub async fn uploaded(desk: &Desk, session: &str, name: &str, content: Vec<u8>) -> String {
    let answer = upload(desk, session, &format!("?name={name}"), content).await;
    done(answer)["id"].as_str().unwrap().to_owned()
}

/// Save uploads with a request.
pub async fn add(desk: &Desk, session: &str, request: i64, ids: &[&str]) -> Answer {
    let path = format!("/{request}/photos");
    let body = json!({ "photo_ids": ids });
    desk.ask(session, Method::POST, &path, &body).await
}

pub async fn remove(desk: &Desk, session: &str, request: i64, id: &str) -> Answer {
    let path = format!("/{request}/photos/{id}");
    desk.ask(session, Method::DELETE, &path, &Value::Null).await
}

/// A file as the server sent it.
pub struct Download {
    pub status: u16,
    pub headers: HeaderMap,
    pub content: Vec<u8>,
}

/// Ask for a photo, with these headers.
pub async fn download(
    desk: &Desk,
    session: &str,
    request: i64,
    id: &str,
    headers: &[(&str, &str)],
) -> Download {
    let path = format!("{REQUESTS}/{request}/photos/{id}");
    let mut asked = desk.shelf.server.get(&path);
    asked = asked.header("Cookie", cookie(session));
    for (name, value) in headers {
        asked = asked.header(*name, *value);
    }
    let answer = asked.send().await.unwrap();
    Download {
        status: answer.status().as_u16(),
        headers: answer.headers().clone(),
        content: answer.bytes().await.unwrap().to_vec(),
    }
}

/// The names of the files that are kept for requests.
pub fn files(desk: &Desk) -> Vec<String> {
    let folder = desk.shelf.server.program.folder.path();
    let Ok(files) = fs::read_dir(folder.join("request-files")) else {
        return Vec::new();
    };
    files
        .map(|file| file.unwrap().file_name().into_string().unwrap())
        .collect()
}

// --- Reading them ------------------------------------------------------------------------------

/// A picture that the server made.
pub struct Picture {
    pub format: ImageFormat,
    pub size: (u32, u32),
    /// Red, green, blue and how opaque it is, for each pixel.
    pixels: Vec<[u8; 4]>,
}

impl Picture {
    /// Read one, which must have no metadata.
    pub fn read(content: &[u8]) -> Self {
        let format = image::guess_format(content).unwrap();
        match format {
            ImageFormat::Jpeg => {
                assert_only(&jpeg_parts(content), &JPEG_PARTS);
                let picture = image::load_from_memory(content).unwrap().into_rgba8();
                Self {
                    format,
                    size: picture.dimensions(),
                    pixels: picture.pixels().map(|pixel| pixel.0).collect(),
                }
            }
            ImageFormat::Png => {
                assert_only(
                    &png_parts(content),
                    &["IHDR", "PLTE", "tRNS", "IDAT", "IEND"],
                );
                let mut decoder = png::Decoder::new(Cursor::new(content));
                let to_8_bits = png::Transformations::normalize_to_color8();
                decoder.set_transformations(to_8_bits | png::Transformations::ALPHA);
                let mut reader = decoder.read_info().unwrap();
                let mut pixels = vec![0; reader.output_buffer_size().unwrap()];
                let read = reader.next_frame(&mut pixels).unwrap();
                let pixels = pixels.chunks(read.color_type.samples());
                Self {
                    format,
                    size: (read.width, read.height),
                    pixels: pixels
                        .map(|pixel| match *pixel {
                            [grey, alpha] => [grey, grey, grey, alpha],
                            [red, green, blue, alpha] => [red, green, blue, alpha],
                            _ => panic!("{} samples", pixel.len()),
                        })
                        .collect(),
                }
            }
            other => panic!("{other:?}"),
        }
    }

    /// The color in the middle of the upper left, upper right, lower left and lower right quarter.
    pub fn quarters(&self) -> [[u8; 4]; 4] {
        let (width, height) = self.size;
        [(1, 1), (3, 1), (1, 3), (3, 3)].map(|(x, y)| {
            let (x, y) = (width * x / 4, height * y / 4);
            self.pixels[(y * width + x) as usize]
        })
    }

    /// Check the quarters. A JPEG doesn't keep a color exactly.
    pub fn assert_shows(&self, expected: [Color; 4]) {
        self.assert_is(expected.map(|[red, green, blue]| [red, green, blue, 255]));
    }

    pub fn assert_is(&self, expected: [[u8; 4]; 4]) {
        let found = self.quarters();
        let far = |(a, b): (&u8, &u8)| a.abs_diff(*b) > 6;
        let differs = found.as_flattened().iter().zip(expected.as_flattened());
        assert!(
            !differs.into_iter().any(far),
            "{found:?} isn't {expected:?}"
        );
    }
}

/// The markers of what a JPEG needs: its version and how its colors are stored, the tables, the
/// size and the picture.
const JPEG_PARTS: [&str; 8] = ["E0", "EE", "DB", "C0", "C2", "C4", "DA", "D9"];

fn assert_only(parts: &[String], allowed: &[&str]) {
    let extra = parts.iter().find(|part| !allowed.contains(&part.as_str()));
    assert_eq!(extra, None, "in {parts:?}");
}

/// The markers in a JPEG up to its first picture, in hexadecimal.
fn jpeg_parts(jpeg: &[u8]) -> Vec<String> {
    let mut parts = Vec::new();
    let mut at = 2;
    while parts.last().is_none_or(|part| part != "DA") {
        assert_eq!(jpeg[at], 0xFF);
        parts.push(format!("{:02X}", jpeg[at + 1]));
        at += 2 + usize::from(u16::from_be_bytes([jpeg[at + 2], jpeg[at + 3]]));
    }
    parts
}

/// The names of a PNG's chunks.
fn png_parts(png: &[u8]) -> Vec<String> {
    let mut parts = Vec::new();
    let mut at = 8;
    while at < png.len() {
        let length = u32::from_be_bytes(png[at..at + 4].try_into().unwrap());
        parts.push(String::from_utf8_lossy(&png[at + 4..at + 8]).into_owned());
        at += 12 + length as usize;
    }
    parts
}
