//! Reading and writing PNGs.

use std::io::Cursor;

use png::{BitDepth, ColorType, Compression, Decoder, Encoder, Filter, Info, Transformations};

use super::held::Held;
use super::pixels::{Kind, Palette, Pixels};
use super::{Mistake, check_size};
use crate::decoder::from_hex;

/// The longest text that is unpacked. A small one can unpack to gigabytes.
const LONGEST_TEXT: usize = 1024 * 1024;

/// The first picture, if it is animated.
pub fn read(file: &[u8]) -> Result<(Pixels, Held), Mistake> {
    let not_read = |_| Mistake::NotAPicture;
    let mut decoder = Decoder::new(Cursor::new(file));
    // Of a color with 16 bits, the first 8 are kept.
    decoder.set_transformations(Transformations::STRIP_16);
    let mut reader = decoder.read_info().map_err(not_read)?;
    let (width, height) = reader.info().size();
    check_size(width, height)?;
    let size = reader.output_buffer_size().ok_or(Mistake::NotAPicture)?;
    let mut data = vec![0; size];
    let frame = reader.next_frame(&mut data).map_err(not_read)?;
    // What is said about the picture may also come after it. It is no loss if that is broken.
    let _ = reader.finish();
    let info = reader.info();

    let bits = frame.bit_depth as u8;
    if bits < 8 {
        // The colors of a palette are numbered, and shades of grey go from black to white.
        let numbered = frame.color_type == ColorType::Indexed;
        let step = if numbered { 1 } else { 255 / ((1 << bits) - 1) };
        data = unpacked(&data, frame.line_size, width as usize, bits, step);
    }
    let kind = match frame.color_type {
        ColorType::Grayscale => Kind::Grey,
        ColorType::GrayscaleAlpha => Kind::GreyAlpha,
        ColorType::Rgb => Kind::Rgb,
        ColorType::Rgba => Kind::Rgba,
        ColorType::Indexed => {
            let mut colors = info.palette.as_deref().unwrap_or_default().to_vec();
            // A number without a color is black.
            let most = data.iter().max().map_or(0, |most| usize::from(*most) + 1);
            colors.resize(colors.len().max(most * 3), 0);
            Kind::Palette(Palette {
                colors,
                alphas: info.trns.as_deref().unwrap_or_default().to_vec(),
            })
        }
    };
    let pixels = Pixels {
        width,
        height,
        kind,
        data,
    };
    Ok((pixels, held(info)))
}

/// One byte for each pixel of rows that have several pixels in a byte.
fn unpacked(data: &[u8], row: usize, width: usize, bits: u8, step: u8) -> Vec<u8> {
    let in_a_byte = usize::from(8 / bits);
    let mask = (1 << bits) - 1;
    let mut pixels = Vec::with_capacity(data.len() * in_a_byte);
    for row in data.chunks_exact(row) {
        pixels.extend((0..width).map(|x| {
            let from_the_right = in_a_byte - 1 - x % in_a_byte;
            let byte = row[x / in_a_byte] >> (from_the_right * usize::from(bits));
            (byte & mask) * step
        }));
    }
    pixels
}

/// It has a place for Exif, but some programs write that as a text, or XMP.
fn held(info: &Info) -> Held {
    let exif = info.exif_metadata.as_deref().and_then(Held::in_exif);
    exif.or_else(|| in_exif_text(info))
        .or_else(|| {
            let texts = &info.utf8_text;
            let xmp = texts.iter().find(|it| it.keyword == "XML:com.adobe.xmp")?;
            let mut xmp = xmp.clone();
            xmp.decompress_text_with_limit(LONGEST_TEXT).ok()?;
            Held::in_xmp(&xmp.get_text().ok()?)
        })
        .unwrap_or_default()
}

/// Three lines, such as `exif` and its length, and then the data in hexadecimal.
fn in_exif_text(info: &Info) -> Option<Held> {
    const KEYWORD: &str = "Raw profile type exif";
    let texts = &info.compressed_latin1_text;
    let packed = texts.iter().find(|text| text.keyword == KEYWORD);
    let text = if let Some(packed) = packed {
        let mut packed = packed.clone();
        packed.decompress_text_with_limit(LONGEST_TEXT).ok()?;
        packed.get_text().ok()?
    } else {
        let texts = &info.uncompressed_latin1_text;
        texts.iter().find(|text| text.keyword == KEYWORD)?.text.clone()
    };
    let data: String = text.lines().skip(3).map(str::trim).collect();
    Held::in_exif(&from_hex(&data).ok()?)
}

pub fn write(pixels: &Pixels) -> Result<Vec<u8>, Mistake> {
    let not_written = |_| Mistake::NotAPicture;
    let mut file = Vec::new();
    let mut encoder = Encoder::new(&mut file, pixels.width, pixels.height);
    encoder.set_depth(BitDepth::Eight);
    encoder.set_compression(Compression::Balanced);
    encoder.set_color(match &pixels.kind {
        Kind::Grey => ColorType::Grayscale,
        Kind::GreyAlpha => ColorType::GrayscaleAlpha,
        Kind::Rgb => ColorType::Rgb,
        Kind::Rgba => ColorType::Rgba,
        Kind::Palette(palette) => {
            encoder.set_palette(&palette.colors);
            if !palette.alphas.is_empty() {
                encoder.set_trns(&palette.alphas);
            }
            // The other filters are for shades that are close to each other.
            encoder.set_filter(Filter::NoFilter);
            ColorType::Indexed
        }
    });
    let mut writer = encoder.write_header().map_err(not_written)?;
    writer.write_image_data(&pixels.data).map_err(not_written)?;
    writer.finish().map_err(not_written)?;
    Ok(file)
}
