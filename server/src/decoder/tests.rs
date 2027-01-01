//! Reading tags, and that synthetic tags are written the way they are read.

use proptest::prelude::*;
use serde_json::{Value, json, to_value};
use time::macros::datetime;

use super::blocks::{BLOCK_SIZE, BLOCKS, is_trailer};
use super::*;

/// The tag that `BLOCKS_BEFORE_SIGNATURE` were made from.
fn known_tag() -> SyntheticTag {
    SyntheticTag {
        tag_uid: [0xa1, 0xb2, 0xc3, 0xd4],
        tray_uid: [
            0x00, 0x11, 0x22, 0x33, 0x44, 0x55, 0x66, 0x77, 0x88, 0x99, 0xaa, 0xbb, 0xcc, 0xdd,
            0xee, 0xff,
        ],
        variant_id: "A50-K0".to_owned(),
        material_id: "GFA50".to_owned(),
        filament_type: "PLA".to_owned(),
        detailed_filament_type: "PLA Matte".to_owned(),
        color_rgba: "FF8800FF".to_owned(),
        second_color_rgba: Some("11223344".to_owned()),
        spool_weight_g: 500,
        filament_diameter_mm: 1.75,
        nozzle_diameter_mm: 0.4,
        spool_width_mm: 66.25,
        filament_length_m: 165,
        drying_temp_c: 55,
        drying_time_h: 8,
        bed_temp_type: 1,
        bed_temp_c: 45,
        max_hotend_temp_c: 230,
        min_hotend_temp_c: 190,
        production_date: datetime!(2026-01-02 03:04),
        ..SyntheticTag::default()
    }
}

/// What the Python server wrote for the same tag. The end of the first block is random.
const BLOCKS_BEFORE_SIGNATURE: [&str; 13] = [
    "A1B2C3D4045A684E2DBA015DB33B52E3",
    "4135302D4B3000004746413530000000",
    "504C4100000000000000000000000000",
    "504C41204D6174746500000000000000",
    "FF8800FFF40100000000E03F00000000",
    "3700080001002D00E600BE0000000000",
    "000000000000000000000000CDCCCC3E",
    "00112233445566778899AABBCCDDEEFF",
    "00000000E11900000000000000000000",
    "323032365F30315F30325F30335F3034",
    "00000000000000000000000000000000",
    "00000000A50000000000000000000000",
    "02000200443322110000000000000000",
];

fn default_blocks() -> Vec<String> {
    SyntheticTag::default().data_blocks().unwrap()
}

/// The default tag's blocks with one changed. `start` is what the changed block starts with; the
/// rest of it is zeros.
fn with_block(absolute: usize, start: &[u8]) -> Vec<String> {
    let mut block = start.to_vec();
    block.resize(BLOCK_SIZE, 0);
    let mut blocks = default_blocks();
    blocks[data_index(absolute)] = to_hex(&block);
    blocks
}

fn mistake(blocks: &[String]) -> String {
    decode(blocks).unwrap_err().to_string()
}

#[test]
fn every_field_is_read() {
    let mut blocks = BLOCKS_BEFORE_SIGNATURE.map(str::to_owned).to_vec();
    blocks.resize(48, "00".repeat(16));

    let record = to_value(decode(&blocks).unwrap()).unwrap();

    let expected = json!({
        "decoder_version": 1,
        "tag_uid": "A1B2C3D4",
        "tray_uid": "00112233445566778899AABBCCDDEEFF",
        "material_id": "GFA50",
        "variant_id": "A50-K0",
        "filament_type": "PLA",
        "detailed_filament_type": "PLA Matte",
        "color_rgba": "FF8800FF",
        "second_color_rgba": "11223344",
        "spool_weight_g": 500,
        "filament_diameter_mm": 1.75,
        "nozzle_diameter_mm": 0.4,
        "spool_width_mm": 66.25,
        "filament_length_m": 165,
        "drying_temp_c": 55,
        "drying_time_h": 8,
        "bed_temp_type": 1,
        "bed_temp_c": 45,
        "max_hotend_temp_c": 230,
        "min_hotend_temp_c": 190,
        "production_date": "2026-01-02T03:04:00",
    });
    // As text, because the order of the fields matters too.
    assert_eq!(record.to_string(), expected.to_string());
}

#[test]
fn a_synthetic_tag_has_the_blocks_that_python_wrote() {
    let blocks = known_tag().data_blocks().unwrap();

    assert_eq!(blocks.len(), 48);
    assert_eq!(blocks[0][..10], BLOCKS_BEFORE_SIGNATURE[0][..10]);
    assert_eq!(blocks[1..13], BLOCKS_BEFORE_SIGNATURE[1..]);
}

/// The phone's own decoder is tested with these tags too, so the two read them alike.
#[test]
fn the_web_app_s_test_tags_are_read_as_its_tests_expect() {
    let tags: Vec<Value> =
        serde_json::from_str(include_str!("../../../web/src/test/tags.json")).unwrap();
    assert!(!tags.is_empty());
    for tag in tags {
        let blocks: Vec<String> = serde_json::from_value(tag["blocks"].clone()).unwrap();
        let read = decode(&blocks).ok().map(|record| {
            json!({
                "materialId": record.material_id,
                "variantId": record.variant_id,
                "filamentType": record.filament_type,
                "detailedType": record.detailed_filament_type,
                "colorRgba": record.color_rgba,
                "trayUid": record.tray_uid,
            })
        });
        assert_eq!(json!(read), tag["expected"], "{}", tag["name"]);
    }
}

#[test]
fn lower_case_is_read_too() {
    let blocks: Vec<String> = known_tag().data_blocks().unwrap();
    let lower: Vec<String> = blocks.iter().map(|block| block.to_lowercase()).collect();

    assert_eq!(decode(&lower), decode(&blocks));
    assert_eq!(decode(&lower).unwrap().tag_uid, "A1B2C3D4");
}

#[test]
fn two_rolls_of_a_product_differ_only_in_their_ids() {
    let (first, second) = (SyntheticTag::default(), SyntheticTag::default());
    let read = |tag: &SyntheticTag| decode(&tag.data_blocks().unwrap()).unwrap();
    let (first_record, second_record) = (read(&first), read(&second));

    assert_ne!(first_record.tray_uid, second_record.tray_uid);
    assert_ne!(first_record.tag_uid, second_record.tag_uid);
    let product = |record: TagRecord| (record.material_id, record.variant_id, record.color_rgba);
    let expected = ["GFA00", "A00-K00", "000000FF"].map(str::to_owned);
    assert_eq!(product(first_record), expected.clone().into());
    assert_eq!(product(second_record), expected.into());
}

#[test]
fn text_ends_at_the_first_zero_byte_and_is_trimmed() {
    let blocks = with_block(4, b" PLA Silk \x00junk\x00");
    assert_eq!(decode(&blocks).unwrap().detailed_filament_type, "PLA Silk");
}

#[test]
fn bytes_that_are_not_ascii_are_replaced() {
    let blocks = with_block(2, b"PL\xffA");
    assert_eq!(decode(&blocks).unwrap().filament_type, "PL\u{fffd}A");
}

#[test]
fn fields_without_a_usable_value_are_none() {
    let not_a_number = [
        &[0, 0, 0, 0xff, 0, 0, 0, 0],
        f32::NAN.to_le_bytes().as_slice(),
    ]
    .concat();
    let read = |absolute, start: &[u8]| decode(&with_block(absolute, start)).unwrap();

    assert_eq!(read(5, &not_a_number).filament_diameter_mm, None);
    assert_eq!(read(8, &[]).nozzle_diameter_mm, None);
    assert_eq!(read(10, &[]).spool_width_mm, None);
    assert_eq!(read(14, &[]).filament_length_m, None);
    assert_eq!(read(16, &[]).second_color_rgba, None);
    for date in [
        "",
        "not a date",
        "2026_13_01_00_00",
        "2026_01_02_03",
        "0000_01_01_00_00",
    ] {
        assert_eq!(read(12, date.as_bytes()).production_date, None, "{date}");
    }
    let without_date = to_value(read(12, &[])).unwrap();
    assert_eq!(without_date["production_date"], Value::Null);
}

#[test]
fn blocks_of_the_wrong_shape_are_refused() {
    for count in [0, 47, 49, 64] {
        assert_eq!(
            mistake(&vec!["00".repeat(16); count]),
            format!("expected 48 data blocks, got {count}")
        );
    }
    for (block, expected) in [
        ("zz".repeat(16), "data block 5 is not hex"),
        ("00".repeat(15), "data block 5 must be 16 bytes, got 15"),
        ("00".repeat(17), "data block 5 must be 16 bytes, got 17"),
    ] {
        let mut blocks = default_blocks();
        blocks[5] = block;
        assert_eq!(mistake(&blocks), expected);
    }
}

#[test]
fn a_tag_without_a_product_or_tray_uid_is_refused() {
    let blank = vec!["00".repeat(16); 48];
    assert_eq!(mistake(&blank), "tag has no material ID");
    assert_eq!(mistake(&with_block(9, &[])), "tag has no tray UID");
}

#[test]
fn an_image_is_a_whole_tag_and_reads_the_same_every_time() {
    let tag = known_tag();
    let image = tag.image(None).unwrap();

    assert_eq!(image.len(), IMAGE_SIZE);
    // The UID, and its check byte.
    assert_eq!(image[..5], [0xa1, 0xb2, 0xc3, 0xd4, 0x04]);
    for trailer in (0..BLOCKS).filter(|absolute| is_trailer(*absolute)) {
        let access_bits = trailer * BLOCK_SIZE + 6;
        assert_eq!(
            image[access_bits..access_bits + 4],
            [0x87, 0x87, 0x87, 0x69]
        );
    }
    assert_eq!(tag.image(None).unwrap(), image);
    assert_eq!(tag.data_blocks().unwrap(), tag.data_blocks().unwrap());
}

/// The words are Python's.
#[test]
fn values_that_do_not_fit_on_a_tag_are_refused() {
    let variant = |id: &str| SyntheticTag {
        variant_id: id.to_owned(),
        ..SyntheticTag::default()
    };
    let color = SyntheticTag {
        color_rgba: "zz".to_owned(),
        ..SyntheticTag::default()
    };
    for (tag, expected) in [
        (
            variant("TOO-LONG-ID"),
            "'TOO-LONG-ID' does not fit in 8 bytes",
        ),
        (
            variant("é"),
            r"'ascii' codec can't encode character '\xe9' in position 0: ordinal not in range(128)",
        ),
        (
            variant("aéé€b"),
            "'ascii' codec can't encode characters in position 1-3: ordinal not in range(128)",
        ),
        (
            color,
            "non-hexadecimal number found in fromhex() arg at position 0",
        ),
    ] {
        assert_eq!(tag.image(None).unwrap_err(), expected);
    }
}

proptest! {
    /// Whatever a scanner sends, the answer is a record or a reason.
    #[test]
    fn any_blocks_can_be_read_or_refused(bytes in any::<[[u8; 16]; 48]>()) {
        let blocks: Vec<String> = bytes.iter().map(|block| to_hex(block)).collect();
        if let Ok(record) = decode(&blocks) {
            prop_assert_eq!(record.tag_uid, to_hex(&bytes[0][..4]));
            prop_assert_eq!(record.tray_uid, to_hex(&bytes[data_index(9)]));
        }
    }

    #[test]
    fn any_text_can_be_read_or_refused(blocks in prop::collection::vec(".{0,40}", 46..50)) {
        let _ = decode(&blocks);
    }

    /// What is written on a synthetic tag is what is read from it.
    #[test]
    fn a_synthetic_tag_reads_as_it_was_written(
        tag_uid in any::<[u8; 4]>(),
        tray_uid in any::<[u8; 16]>().prop_filter("a tray UID isn't zero", |uid| *uid != [0; 16]),
        material_id in "[A-Z0-9]{1,8}",
        variant_id in "[A-Z0-9-]{0,8}",
        filament_type in "[A-Za-z0-9+-]{0,16}",
        colors in any::<[[u8; 4]; 2]>(),
        numbers in any::<[u16; 8]>(),
    ) {
        let tag = SyntheticTag {
            tag_uid,
            tray_uid,
            material_id,
            variant_id,
            detailed_filament_type: filament_type.clone(),
            filament_type,
            color_rgba: to_hex(&colors[0]),
            second_color_rgba: Some(to_hex(&colors[1])),
            spool_weight_g: numbers[0],
            filament_length_m: numbers[1],
            drying_temp_c: numbers[2],
            drying_time_h: numbers[3],
            bed_temp_type: numbers[4],
            bed_temp_c: numbers[5],
            max_hotend_temp_c: numbers[6],
            min_hotend_temp_c: numbers[7],
            ..SyntheticTag::default()
        };

        let record = decode(&tag.data_blocks().unwrap()).unwrap();

        prop_assert_eq!(record.tag_uid, to_hex(&tag_uid));
        prop_assert_eq!(record.tray_uid, to_hex(&tray_uid));
        prop_assert_eq!(record.material_id, tag.material_id);
        prop_assert_eq!(record.variant_id, tag.variant_id);
        prop_assert_eq!(record.filament_type, tag.filament_type);
        prop_assert_eq!(record.detailed_filament_type, tag.detailed_filament_type);
        prop_assert_eq!(record.color_rgba, tag.color_rgba);
        prop_assert_eq!(record.second_color_rgba, tag.second_color_rgba);
        let read = [
            record.spool_weight_g,
            record.filament_length_m.unwrap_or(0),
            record.drying_temp_c,
            record.drying_time_h,
            record.bed_temp_type,
            record.bed_temp_c,
            record.max_hotend_temp_c,
            record.min_hotend_temp_c,
        ];
        prop_assert_eq!(read, numbers);
        prop_assert_eq!(record.production_date, Some(tag.production_date));
    }
}
