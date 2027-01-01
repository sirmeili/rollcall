//! Reading and writing JPEGs.

use image::ExtendedColorType;
use image::codecs::jpeg::JpegEncoder;
use jpeg_decoder::{Decoder, PixelFormat};

use super::held::Held;
use super::pixels::{Kind, Pixels};
use super::{Mistake, check_size};

pub fn read(file: &[u8]) -> Result<(Pixels, Held), Mistake> {
    let not_read = |_| Mistake::NotAPicture;
    let mut decoder = Decoder::new(file);
    // Only what comes before the picture.
    decoder.read_info().map_err(not_read)?;
    let info = decoder.info().ok_or(Mistake::NotAPicture)?;
    check_size(info.width.into(), info.height.into())?;
    let data = decoder.decode().map_err(not_read)?;
    let held = decoder.exif_data().and_then(Held::in_exif);
    let held = held.or_else(|| Held::in_xmp(&String::from_utf8_lossy(decoder.xmp_data()?)));
    let (kind, data) = match info.pixel_format {
        PixelFormat::L8 => (Kind::Grey, data),
        PixelFormat::RGB24 => (Kind::Rgb, data),
        PixelFormat::CMYK32 => (Kind::Rgb, rgb_of_ink(&data)),
        // Nothing that people take photos with makes these.
        PixelFormat::L16 => return Err(Mistake::NotAPicture),
    };
    let pixels = Pixels {
        width: info.width.into(),
        height: info.height.into(),
        kind,
        data,
    };
    Ok((pixels, held.unwrap_or_default()))
}

/// A JPEG made for a printing press says how much cyan, magenta, yellow and black ink to use.
fn rgb_of_ink(data: &[u8]) -> Vec<u8> {
    let mut colors = Vec::with_capacity(data.len() / 4 * 3);
    for [cyan, magenta, yellow, black] in data.as_chunks::<4>().0 {
        let light = u16::from(255 - black);
        colors.extend([cyan, magenta, yellow].map(|ink| {
            let left = light * u16::from(255 - ink) / 255;
            u8::try_from(left).unwrap_or(u8::MAX)
        }));
    }
    colors
}

/// The pixels must be grey, or red, green and blue.
pub fn write(pixels: &Pixels, quality: u8) -> Result<Vec<u8>, Mistake> {
    let colors = match pixels.kind {
        Kind::Grey => ExtendedColorType::L8,
        _ => ExtendedColorType::Rgb8,
    };
    let mut file = Vec::new();
    JpegEncoder::new_with_quality(&mut file, quality)
        .encode(&pixels.data, pixels.width, pixels.height, colors)
        // Only a picture that no JPEG can hold.
        .map_err(|_| Mistake::NotAPicture)?;
    Ok(file)
}
