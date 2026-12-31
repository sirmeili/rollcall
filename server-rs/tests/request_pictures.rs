//! What the server keeps of an uploaded photo: a picture of its own, turned as the camera was
//! held, with nothing else that was in the file, and a small copy for emails.

mod support;

use std::fs;

use image::ImageFormat::{self, Jpeg, Png};
use rstest::rstest;
use serde_json::json;
use support::pictures::{
    BLUE, Color, GREEN, Picture, RED, WHITE, black_png, download, files, jpeg, jpeg_of, of_file,
    png, see_through_png, upload, uploaded,
};
use support::requests::{DONE, Desk, PRINTING};

/// The two copies that are kept of a photo: the full one as rita downloads it, and the email's.
async fn kept(desk: &Desk, content: Vec<u8>) -> [Picture; 2] {
    let id = desk.submitted(json!({})).await;
    desk.put_in(id, PRINTING).await;
    let photo = uploaded(desk, &desk.admin, "photo", content).await;
    desk.moved(id, PRINTING, DONE, json!({"photo_ids": [photo]}))
        .await;
    let full = download(desk, &desk.rita, id, &photo, &[]).await;
    assert_eq!(full.status, 200);
    let name = format!(
        "SELECT email_stored_name FROM request_photo WHERE id = '{}'",
        photo.replace('-', "")
    );
    let name = desk.shelf.server.value(&name).await.unwrap();
    let folder = desk.shelf.server.program.folder.path();
    let email = fs::read(folder.join("request-files").join(name)).unwrap();
    [&full.content, &email].map(|content| Picture::read(content))
}

/// The quarters in the order of the corners, once a camera that was held this way is allowed for.
const TURNED: [(u8, [Color; 4]); 9] = [
    // No such way to hold it.
    (0, [RED, GREEN, BLUE, WHITE]),
    (1, [RED, GREEN, BLUE, WHITE]),
    (2, [GREEN, RED, WHITE, BLUE]),
    (3, [WHITE, BLUE, GREEN, RED]),
    (4, [BLUE, WHITE, RED, GREEN]),
    (5, [RED, BLUE, GREEN, WHITE]),
    (6, [BLUE, RED, WHITE, GREEN]),
    (7, [WHITE, GREEN, BLUE, RED]),
    (8, [GREEN, WHITE, RED, BLUE]),
];

/// The pictures have a place, a camera's name and a color profile. `Picture::read` checks that
/// none is left.
#[tokio::test]
async fn a_photo_is_turned_as_the_camera_was_held_and_loses_its_metadata() {
    let desk = Desk::new().await;
    for (orientation, colors) in TURNED {
        let size = if orientation < 5 { (48, 32) } else { (32, 48) };
        for (content, format) in [(jpeg(orientation), Jpeg), (png(orientation), Png)] {
            let [full, email] = kept(&desk, content).await;
            assert_eq!((full.format, full.size), (format, size), "{orientation}");
            assert_eq!((email.format, email.size), (Jpeg, size), "{orientation}");
            full.assert_shows(colors);
            email.assert_shows(colors);
        }
    }
}

/// Some programs write it as text.
#[tokio::test]
async fn the_way_the_camera_was_held_can_be_in_a_text() {
    let desk = Desk::new().await;
    for name in [
        "turned-by-xmp.jpg",
        "turned-by-xmp.png",
        "turned-by-text.png",
    ] {
        let [full, _] = kept(&desk, of_file(name)).await;
        assert_eq!(full.size, (32, 48), "{name}");
        full.assert_shows([BLUE, RED, WHITE, GREEN]);
    }
}

const GREYS: [Color; 4] = [[81; 3], [119; 3], [61; 3], [240; 3]];

/// It stays a JPEG or a PNG, and shows the same.
#[tokio::test]
async fn each_kind_of_jpeg_and_png_is_taken() {
    let desk = Desk::new().await;
    let colors = [RED, GREEN, BLUE, WHITE];
    let two = [[255; 3], [0; 3], [0; 3], [255; 3]];
    let cases: [(&str, ImageFormat, [Color; 4]); 8] = [
        ("progressive.jpg", Jpeg, colors),
        ("grey.jpg", Jpeg, GREYS),
        ("cmyk.jpg", Jpeg, colors),
        ("palette-too-short.png", Png, [RED, GREEN, BLUE, [0; 3]]),
        ("two-colors.png", Png, two),
        ("deep.png", Png, colors),
        ("interlaced.png", Png, colors),
        // Only the first picture.
        ("animated.png", Png, colors),
    ];
    for (name, format, colors) in cases {
        println!("{name}");
        let [full, email] = kept(&desk, of_file(name)).await;
        assert_eq!((full.format, full.size), (format, (48, 32)));
        assert_eq!((email.format, email.size), (Jpeg, (48, 32)));
        full.assert_shows(colors);
        email.assert_shows(colors);
    }
}

/// Unlike the Python server, which failed on the first, and showed the second as mostly white in
/// the email.
#[tokio::test]
async fn two_pictures_in_a_jpeg_and_deep_shades_of_grey_are_taken() {
    let desk = Desk::new().await;
    for (name, format, colors) in [
        ("two-pictures.jpg", Jpeg, [RED, GREEN, BLUE, WHITE]),
        ("deep-grey.png", Png, GREYS),
    ] {
        let [full, email] = kept(&desk, of_file(name)).await;
        assert_eq!(full.format, format, "{name}");
        full.assert_shows(colors);
        email.assert_shows(colors);
    }
}

/// What can be seen through stays so, and is laid over white in the email.
#[tokio::test]
async fn a_png_that_is_see_through_stays_so() {
    let desk = Desk::new().await;
    let clear = see_through_png([0, 0, 0, 0]);
    let half = see_through_png([100, 20, 0, 128]);
    let grey = GREYS.map(|[grey, ..]| [grey, grey, grey, 255]);
    // Except with a palette, though this one has a color that is half see-through.
    let palette = [RED, GREEN, BLUE, WHITE];
    let opaque = palette.map(|[red, green, blue]| [red, green, blue, 255]);
    for (content, in_full, in_email) in [
        (clear, [[0, 0, 0, 0]; 4], [[255; 3]; 4]),
        (half, [[100, 20, 0, 128]; 4], [[177, 137, 127]; 4]),
        (of_file("grey-alpha.png"), grey, GREYS),
        (of_file("palette.png"), opaque, palette),
    ] {
        let [full, email] = kept(&desk, content).await;
        full.assert_is(in_full);
        email.assert_shows(in_email);
    }
}

/// The small copy is at most 1024 pixels wide and high.
#[tokio::test]
async fn a_large_photo_is_smaller_in_emails() {
    let desk = Desk::new().await;
    for (orientation, large, small) in [
        (1, (1920, 1280), (1024, 683)),
        (6, (1280, 1920), (683, 1024)),
    ] {
        let [full, email] = kept(&desk, jpeg_of(40, orientation)).await;
        assert_eq!((full.size, email.size), (large, small));
        assert_eq!(full.quarters().len(), 4);
        email.assert_shows(TURNED[usize::from(orientation)].1);
    }
    let [full, email] = kept(&desk, black_png(5000, 2)).await;
    assert_eq!((full.size, email.size), ((5000, 2), (1024, 1)));
}

/// By what is in it, whatever its name is. Nothing of it is kept.
#[tokio::test]
async fn what_is_not_a_photo_is_refused() {
    let desk = Desk::new().await;
    let jpeg = jpeg(1);
    let png = png(1);
    let cut_off = |file: &[u8]| file[..file.len() * 3 / 4].to_vec();
    let mut broken = png.clone();
    let end = broken.len() - 20;
    broken[end] ^= 0xFF;
    for (name, content) in [
        ("text", b"just some text, renamed\n".to_vec()),
        ("a page", b"<html><script>alert(1)</script></html>".to_vec()),
        ("a GIF", of_file("picture.gif")),
        ("a WebP picture", of_file("picture.webp")),
        ("nothing", Vec::new()),
        ("the start of a JPEG", vec![0xFF, 0xD8, 0xFF]),
        ("a JPEG that is cut off", cut_off(&jpeg)),
        ("one without its last byte", jpeg[..jpeg.len() - 1].to_vec()),
        ("a PNG that is cut off", cut_off(&png)),
        ("a PNG that is broken", broken),
        ("a PNG with no width", black_png_without_width()),
        ("a JPEG of two colors", jpeg_of_two_colors()),
    ] {
        let answer = upload(&desk, &desk.admin, "?name=photo.jpg", content).await;
        assert_eq!(answer.status, 422, "{name}");
        let problems = json!({"photo": "That isn't a JPEG or PNG photo."});
        let expected = json!({"detail": {"problems": problems}});
        assert_eq!(answer.json(), expected, "{name}");
    }
    assert_eq!(files(&desk), [""; 0]);
    assert!(!desk.shelf.server.program.log().contains("panicked"));
}

/// The size in the header of a PNG, with the checksum that goes with it.
fn png_that_says(width: u32, height: u32) -> Vec<u8> {
    let mut file = black_png(8, 8);
    file[16..20].copy_from_slice(&width.to_be_bytes());
    file[20..24].copy_from_slice(&height.to_be_bytes());
    let mut sum = flate2::Crc::new();
    sum.update(&file[12..29]);
    file[29..33].copy_from_slice(&sum.sum().to_be_bytes());
    file
}

fn black_png_without_width() -> Vec<u8> {
    png_that_says(0, 8)
}

/// A color is one, three or four numbers in a JPEG. This one's header says two.
fn jpeg_of_two_colors() -> Vec<u8> {
    let size = [0xFF, 0xC0, 0, 14, 8, 0, 8, 0, 8, 2, 1, 0x11, 0, 2, 0x11, 0];
    [&[0xFF, 0xD8][..], &size, &[0xFF, 0xD9]].concat()
}

/// The size that the file says it has is enough to refuse it: it isn't read any further.
#[rstest]
#[case::one_pixel_row_too_many(black_png(8000, 5001))]
#[case::a_png_that_says_so(png_that_says(10_000, 10_000))]
#[tokio::test]
async fn a_photo_over_40_megapixels_is_refused(#[case] content: Vec<u8>) {
    let desk = Desk::new().await;

    let answer = upload(&desk, &desk.admin, "", content).await;

    assert_eq!(answer.status, 422);
    let problems = json!({"photo": "That photo is too large. Use one under 40 megapixels."});
    assert_eq!(answer.json(), json!({"detail": {"problems": problems}}));
    assert_eq!(files(&desk), [""; 0]);
}

#[tokio::test]
async fn a_photo_of_40_megapixels_is_taken() {
    let desk = Desk::new().await;

    let [full, email] = kept(&desk, black_png(8000, 5000)).await;

    assert_eq!((full.size, email.size), ((8000, 5000), (1024, 640)));
}
