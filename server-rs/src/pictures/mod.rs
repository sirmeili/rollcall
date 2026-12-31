//! Pictures that people upload: checking one, and making copies of it that are the server's own.
//!
//! A copy is written from the pixels alone. So nothing else that was in the file is in it, such as
//! where a photo was taken, and a file made to harm whoever opens it does so no more.
//!
//! This is slow and takes a lot of memory: run it off the async threads, and few at once.

mod held;
mod jpeg;
mod pixels;
mod png;

use image::DynamicImage;
use image::imageops::FilterType;

use held::Held;
use pixels::Pixels;

/// A small file can say that it is a huge picture, so this is checked before its pixels are read.
const MOST_PIXELS: u64 = 40_000_000;
/// The width and height that a small copy fits in.
const SMALL: u32 = 1024;
/// How good a JPEG is, of 100.
const FULL_QUALITY: u8 = 92;
const SMALL_QUALITY: u8 = 85;

#[derive(Debug, PartialEq)]
pub enum Mistake {
    /// It isn't a JPEG or PNG, or it is broken.
    NotAPicture,
    TooManyPixels,
}

pub struct Copies {
    /// As large as the picture was, and still a JPEG or a PNG.
    pub full: Vec<u8>,
    /// How the name of a file with it ends: `.jpg` or `.png`.
    pub ending: &'static str,
    /// A JPEG for emails.
    pub small: Vec<u8>,
}

/// Goes by what is in the file. Its name doesn't matter.
pub fn copies(file: &[u8]) -> Result<Copies, Mistake> {
    let is_jpeg = file.starts_with(&[0xFF, 0xD8, 0xFF]);
    let (pixels, held) = if is_jpeg {
        jpeg::read(file)?
    } else {
        png::read(file)?
    };
    let pixels = pixels.turned(held);
    let (full, ending) = if is_jpeg {
        (jpeg::write(&pixels, FULL_QUALITY)?, ".jpg")
    } else {
        (png::write(&pixels)?, ".png")
    };
    let small = jpeg::write(&small(pixels)?, SMALL_QUALITY)?;
    Ok(Copies {
        full,
        ending,
        small,
    })
}

fn check_size(width: u32, height: u32) -> Result<(), Mistake> {
    match u64::from(width) * u64::from(height) {
        0 => Err(Mistake::NotAPicture),
        pixels if pixels > MOST_PIXELS => Err(Mistake::TooManyPixels),
        _ => Ok(()),
    }
}

fn small(pixels: Pixels) -> Result<Pixels, Mistake> {
    let (width, height) = (pixels.width, pixels.height);
    let pixels = pixels.over_white();
    let longest = width.max(height);
    if longest <= SMALL {
        return Ok(pixels);
    }
    let scaled = |side: u32| {
        let side = f64::from(side) * f64::from(SMALL) / f64::from(longest);
        (side.round() as u32).max(1)
    };
    let picture = image::RgbImage::from_raw(width, height, pixels.data);
    let picture = DynamicImage::ImageRgb8(picture.ok_or(Mistake::NotAPicture)?);
    let picture = picture.resize_exact(scaled(width), scaled(height), FilterType::CatmullRom);
    Ok(Pixels {
        width: picture.width(),
        height: picture.height(),
        kind: pixels.kind,
        data: picture.into_rgb8().into_raw(),
    })
}
