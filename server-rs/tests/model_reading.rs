//! What is read from a 3MF when it is uploaded, and what isn't: the file comes from anybody.
//!
//! The reader's own tests (`src/print_requests/model_reader/`) have what can't be seen from here: its
//! deadline, and that no file makes it crash.

mod support;

use std::fmt::Write as _;

use insta::{assert_json_snapshot, assert_snapshot};
use rstest::rstest;
use serde_json::{Value, json};
use support::model_files::{
    ASCII_STL, MODEL, MODEL_SETTINGS, PROJECT_SETTINGS, SLICE_INFO, model_by, places_of, real,
    three_mf, zip, zip_with,
};
use support::requests::Desk;
use zip::CompressionMethod;

const UNREADABLE: &str = "RollCall couldn't read this model's details.";

/// A model by Bambu Studio.
fn bambu() -> String {
    model_by("BambuStudio-02.09.01.70", "")
}

/// Two plates, which use filaments 1 and 2.
const SLICED: &str = r##"<config><header><header_item key="X-BBL-Client-Version" value="1"/></header>
<plate><metadata key="index" value="1"/><metadata key="prediction" value="60"/>
<filament id="1" type="PLA" color="#8E9089" used_g="1.2"/>
<filament id="2" type="PETG" color="#000000FF" used_g="2"/></plate>
<plate><metadata key="index" value="2"/><metadata key="prediction" value="61.5"/>
<object name="lid"/><object name="left out" skipped="true"/>
<filament id="1" used_g="0.1"/></plate></config>"##;

/// A plate with a box, which prints in filament 2.
const PARTS: &str = r#"<config><object id="1"><metadata key="name" value="box"/>
<metadata key="extruder" value="2"/><part id="1"><metadata key="name" value="box.stl"/></part>
</object><plate><metadata key="plater_id" value="1"/>
<model_instance><metadata key="object_id" value="1"/></model_instance></plate></config>"#;

/// The details of files, by what each shows.
async fn read_all(files: impl IntoIterator<Item = (&str, Vec<u8>)>) -> String {
    let desk = Desk::new().await;
    let mut said = String::new();
    for (what, file) in files {
        let details = desk.details(file).await;
        writeln!(said, "{what}\n{details}\n").unwrap();
    }
    said
}

// --- The slicers' own files --------------------------------------------------------------------

#[rstest]
#[case("sliced-single-plate.gcode.3mf")]
#[case("sliced-all-plates.gcode.3mf")]
#[case("project.3mf")]
#[case("orca-sliced.gcode.3mf")]
#[tokio::test]
async fn a_real_file_is_read(#[case] name: &str) {
    let desk = Desk::new().await;
    let details = desk.details(real(name)).await;
    // With what is in stock that looks like each filament.
    assert_json_snapshot!(name, details);
    // As they are kept, without that. The file's name is another one on every run.
    desk.sql("UPDATE request_upload SET stored_name = 'file'")
        .await;
    assert_snapshot!(
        format!("{name}-stored"),
        desk.shelf.stored(&["request_upload"]).await
    );
}

// --- What the details are made of --------------------------------------------------------------

#[tokio::test]
async fn estimates_and_the_project_make_the_details() {
    let project = json!({
        "filament_type": ["PLA", " ABS ", 3], "filament_colour": ["#000000", "ff8800aa", null],
        "nested": [{"filament_type": ["TPU"]}],
    });
    let project = project.to_string();
    let plates = |plates: &str| format!("<config>{plates}</config>");
    let sliced = |info: &str| {
        three_mf(
            &bambu(),
            &[(SLICE_INFO, info), (PROJECT_SETTINGS, &project)],
        )
    };
    let unsliced = |parts: &str| {
        let others = [(MODEL_SETTINGS, parts), (PROJECT_SETTINGS, &project)];
        three_mf(&bambu(), &others)
    };
    let files = [
        // Rounded up on each plate, and then added.
        ("two plates", sliced(SLICED)),
        (
            "types and colors from the project",
            sliced(&plates(
                r#"<plate><metadata key="prediction" value="2.5"/><filament id="2" used_g="1"/>
               <filament id="3" used_g="1"/><filament id="4" color="red" used_g="1"/></plate>"#,
            )),
        ),
        (
            "numbers that are none",
            sliced(&plates(
                r#"<plate><metadata key="index" value="0"/><metadata key="prediction" value="soon"/>
               <filament id="1" used_g="lots"/><filament id="2" used_g="1.2"/></plate>
               <plate><metadata key="index" value="1.5"/><metadata key="prediction" value="-1"/>
               <filament id="x" used_g="1"/><filament id="2" used_g="nan"/></plate>
               <plate><metadata key="index" value=" 7 "/><metadata key="prediction" value="inf"/>
               <filament id="1234567890" used_g="1"/><filament used_g="1"/></plate>"#,
            )),
        ),
        (
            "numbers as Python writes them",
            sliced(&plates(
                r#"<plate><metadata key="index" value="007"/><metadata key="prediction" value="1_0e1"/>
               <filament id="1" used_g=" 1.5 "/><filament id="2" used_g=".5"/>
               <filament id="3" used_g="+2."/><filament id="4" used_g="-0"/></plate>"#,
            )),
        ),
        (
            "no filaments",
            sliced(&plates(
                r#"<plate><metadata key="prediction" value="60"/></plate>"#,
            )),
        ),
        (
            "the last value counts",
            sliced(&plates(
                r#"<plate><metadata key="index" value="1"/><metadata key="index" value="2"/>
               <metadata key="prediction" value="1"/><metadata key="prediction"/>
               <filament id="1" type="" used_g="1"/><filament id="1" type="PLA" used_g="1"/></plate>"#,
            )),
        ),
        (
            "only what is in its place",
            sliced(
                r#"<config xmlns:a="b"><a:plate/><other><plate/></other><header/>
               <plate><inner><filament id="1" used_g="1"/></inner><a:filament id="2" used_g="1"/>
               </plate></config>"#,
            ),
        ),
        (
            "no plates",
            three_mf(
                &bambu(),
                &[(SLICE_INFO, "<config/>"), (MODEL_SETTINGS, PARTS)],
            ),
        ),
        (
            "parts and modifiers",
            unsliced(
                r#"<config><object id="1"><metadata key="name" value=" box "/>
               <metadata key="extruder" value="1"/>
               <part subtype="normal_part"><metadata key="name" value="lid.stl"/>
               <metadata key="extruder" value="3"/></part>
               <part subtype="modifier_part"><metadata key="extruder" value="2"/></part>
               <part><metadata key="extruder" value="0"/></part></object>
               <object><part><metadata key="extruder" value="2"/></part></object>
               <plate><model_instance><metadata key="object_id" value="1"/></model_instance>
               <model_instance><metadata key="object_id" value="1"/></model_instance>
               <model_instance><metadata key="object_id" value="9"/></model_instance>
               <model_instance/></plate>
               <plate><metadata key="plater_id" value="5"/></plate></config>"#,
            ),
        ),
        (
            "parts without a filament",
            unsliced(&PARTS.replace(r#"value="2""#, r#"value="none""#)),
        ),
        ("no parts list", unsliced("<config><unclosed></config>")),
        ("no plates in the parts list", unsliced("<config/>")),
    ];
    assert_snapshot!(read_all(files).await);
}

#[tokio::test]
async fn the_slicer_is_whatever_the_file_says() {
    let named = |name: &str| three_mf(&model_by(name, ""), &[]);
    let with_header = |model: &str, items: &str| {
        let info = format!("<config><header>{items}</header></config>");
        three_mf(model, &[(SLICE_INFO, &info)])
    };
    let client = r#"<header_item key="X-BBL-Client-Version" value="02.09.01.70"/>"#;
    let orca = r#"<header_item key="OrcaSlicer-Version" value=" 2.5.2 "/>"#;
    let files = [
        ("version", named("PrusaSlicer-2.8.1+win64")),
        ("v", named("Some Slicer v1.2")),
        ("several numbers", named("My-3D-Slicer-4 beta")),
        ("another version", named("Slicer-1 2-3")),
        ("no version", named("SomeSlicer")),
        ("spaces", named(" \n Slic3r\t1.3 \u{a0}")),
        ("two lines", named("one\ntwo-3")),
        ("nothing", named(" ")),
        (
            "other signs",
            named("A &amp; B &#x41;&lt;<!-- not this --><![CDATA[&]]>-1"),
        ),
        ("with an element", named("Slicer<b>ignored</b>-1")),
        ("only a header", with_header("<model/>", client)),
        (
            "the header says Orca",
            with_header(&bambu(), &format!("{client}{orca}")),
        ),
        (
            "the model says Orca",
            with_header(
                &model_by(
                    "BambuStudio-2",
                    r#"<metadata name="OrcaSlicer">2.4</metadata>"#,
                ),
                orca,
            ),
        ),
        ("nobody", with_header("<model/>", "")),
        (
            "the last",
            three_mf(
                &model_by("A-1", r#"<metadata name="Application">B-2</metadata>"#),
                &[],
            ),
        ),
        (
            "deeper",
            three_mf(
                "<model><x><metadata name=\"Application\">A-1</metadata></x></model>",
                &[],
            ),
        ),
    ];
    assert_snapshot!(read_all(files).await);
}

/// A file of another program: only its model is read.
#[tokio::test]
async fn a_plain_3mf_gives_the_objects_on_its_build() {
    let model = |more: &str| three_mf(&model_by("PrusaSlicer-2.8.1", more), &[]);
    let files = [
        (
            "objects",
            model(
                r#"<resources><object id="1" name="Cube"><mesh><vertices><vertex x="0" y="0" z="0"/>
               </vertices></mesh></object><object id="2" name="Unused"/><object id="3"/>
               <object id="4" name=" Ball &quot;x&quot; "/></resources>
               <build><item objectid="4"/><item objectid="1"/><item objectid="3"/><item/>
               <item objectid="1"/></build>"#,
            ),
        ),
        (
            "in a namespace",
            three_mf(
                r#"<m:model xmlns:m="x"><m:object id="1" name="Cube"/><m:item objectid="1"/>
               <m:metadata name="Application">A-1</m:metadata></m:model>"#,
                &[],
            ),
        ),
        ("none", model("")),
        (
            "another entry",
            three_mf(&bambu(), &[("Metadata/notes.txt", "x")]),
        ),
        (
            "a config of its own",
            three_mf(&bambu(), &[("Metadata/other.config", "x")]),
        ),
        (
            "an entry with these letters",
            three_mf(&bambu(), &[("METADATA/Slice_Info.CONFIG", SLICED)]),
        ),
    ];
    assert_snapshot!(read_all(files).await);
}

// --- Files that are broken or hostile ----------------------------------------------------------

const LAUGHS: &str = r#"<?xml version="1.0"?><!DOCTYPE m [<!ENTITY a "ha"><!ENTITY b "&a;&a;">]>
<model><metadata name="Application">&b;</metadata></model>"#;
const EXTERNAL: &str = r#"<?xml version="1.0"?><!DOCTYPE m [<!ENTITY x SYSTEM "file:///etc/passwd">]>
<model><metadata name="Application">&x;</metadata></model>"#;

/// XML that isn't right, or not safe.
fn bad_xml() -> Vec<(&'static str, String)> {
    let deep = format!("{}{}", "<a>".repeat(200_000), "</a>".repeat(200_000));
    vec![
        ("entities", LAUGHS.to_owned()),
        ("a file of the server", EXTERNAL.to_owned()),
        ("a DTD", "<!DOCTYPE model><model/>".to_owned()),
        ("an unknown entity", "<model>&nbsp;</model>".to_owned()),
        ("nothing", String::new()),
        ("no XML", "a model".to_owned()),
        ("not closed", "<model><a></model>".to_owned()),
        ("cut off", "<model><a>".to_owned()),
        ("two of them", "<model/><model/>".to_owned()),
        (
            "the same attribute twice",
            "<model a=\"1\" a=\"2\"/>".to_owned(),
        ),
        ("a prefix that isn't declared", "<a:model/>".to_owned()),
        (
            "a character that isn't allowed",
            "<model>\u{1}</model>".to_owned(),
        ),
        ("not closed, and deep", deep[..600_000].to_owned()),
    ]
}

/// Without its model a file has no details, but it is kept: a person can look at it.
#[tokio::test]
async fn a_model_that_cant_be_read_is_kept_without_details() {
    let desk = Desk::new().await;
    for (what, model) in bad_xml() {
        let upload = desk.uploaded("a.3mf", three_mf(&model, &[])).await;
        assert_eq!(upload["kind"], "3mf", "{what}");
        assert_eq!(upload["details"], unreadable(), "{what}");
    }
    let not_utf8 = zip(&[(MODEL, b"<model>\xff</model>")]);
    assert_eq!(desk.details(not_utf8).await, unreadable());
}

fn unreadable() -> Value {
    json!({
        "parser_version": 1, "slicer": null, "sliced": false, "plates": [],
        "model_filaments": [], "parts": [], "warnings": [UNREADABLE],
    })
}

/// One of a slicer's own files that can't be read leaves the others.
#[tokio::test]
async fn a_config_that_cant_be_read_is_left_out() {
    let desk = Desk::new().await;
    let with = |name: &str, content: &str| {
        let others = [
            (SLICE_INFO, SLICED),
            (PROJECT_SETTINGS, r#"{"filament_type": ["PLA", "PLA"]}"#),
            (MODEL_SETTINGS, PARTS),
        ];
        let others = others.map(|(one, text)| (one, if one == name { content } else { text }));
        three_mf(&bambu(), &others)
    };
    let no_estimates =
        "Couldn't read the slicer's estimates: grams and time will be entered by hand.";
    let mut slice_info = json!(null);
    for (what, xml) in bad_xml() {
        let details = desk.details(with(SLICE_INFO, &xml)).await;
        assert_eq!(details["warnings"], json!([no_estimates]), "{what}");
        assert_eq!(details["parts"][0]["name"], "box.stl", "{what}");
        slice_info = details;
    }
    assert_json_snapshot!("without-estimates", slice_info);

    let deep = "[".repeat(100_000);
    for project in [
        "{not json",
        "[1, 2]",
        "",
        "3",
        "\u{1}",
        r#"{"filament_type": 3}"#,
        &deep,
    ] {
        let details = desk.details(with(PROJECT_SETTINGS, project)).await;
        let filaments = &details["model_filaments"];
        assert_eq!(filaments[1]["type"], "PETG", "{project}");
        assert_eq!(details["warnings"], json!([]), "{project}");
    }
}

/// A zip that isn't what it says it is.
#[tokio::test]
async fn a_zip_can_lie() {
    let good = || three_mf(&bambu(), &[(SLICE_INFO, SLICED), (MODEL_SETTINGS, PARTS)]);
    // Change some bytes of an entry, in the directory and where the entry is.
    let change = |name: &str, in_directory: Option<usize>, in_entry: Option<usize>, to: &[u8]| {
        let mut zip = good();
        let (directory, entry) = places_of(&zip, name);
        let places = [
            in_directory.map(|at| directory + at),
            in_entry.map(|at| entry + at),
        ];
        for at in places.into_iter().flatten() {
            zip[at..at + to.len()].copy_from_slice(to);
        }
        zip
    };
    let mut files = vec![("as it should be", good())];
    for (what, in_directory, in_entry, to) in [
        // How large it is once it is unpacked: too little, and far too much.
        ("small size", Some(24), Some(22), &[9, 0, 0, 0][..]),
        ("large size", Some(24), Some(22), &[0xF0, 0xFF, 0xFF, 0xFF]),
        ("small packed size", Some(20), Some(18), &[9, 0, 0, 0]),
        (
            "large packed size",
            Some(20),
            Some(18),
            &[0xF0, 0xFF, 0xFF, 0x7F],
        ),
        ("another checksum", Some(16), Some(14), &[1, 2, 3, 4]),
        ("encrypted", Some(8), Some(6), &[1, 0]),
        ("strongly encrypted", Some(8), Some(6), &[0x41, 0]),
        ("a patch", Some(8), Some(6), &[0x20, 0]),
        ("an unknown compression", Some(10), Some(8), &[99, 0]),
        ("not compressed, it says", Some(10), Some(8), &[0, 0]),
        ("another name there", None, Some(30), b"X"),
        ("no entry there", None, Some(0), b"XX"),
        (
            "a place outside the file",
            Some(42),
            None,
            &[0xF0, 0xFF, 0xFF, 0x7F],
        ),
        ("broken contents", None, Some(80), &[0xFF; 9]),
    ] {
        files.push((what, change(MODEL, in_directory, in_entry, to)));
        files.push((
            "the same of the estimates",
            change(SLICE_INFO, in_directory, in_entry, to),
        ));
    }
    assert_snapshot!(read_all(files).await);
}

/// The first of two entries with one name counts.
#[tokio::test]
async fn an_entry_can_be_there_twice() {
    let first = bambu();
    let twice = zip(&[
        (MODEL, first.as_bytes()),
        ("3d/3dMODEL.model", b"<model/>"),
        ("metadata/SLICE_info.config", SLICED.as_bytes()),
        (SLICE_INFO, b"<config/>"),
    ]);
    let stored = zip_with(CompressionMethod::Stored, &[(MODEL, first.as_bytes())]);
    let files = [("twice", twice), ("not compressed", stored)];
    assert_snapshot!(read_all(files).await);
}

/// What would take too much memory or time to unpack.
#[tokio::test]
async fn a_zip_bomb_isnt_unpacked() {
    const CONFIG: usize = 20 * 1024 * 1024;
    let desk = Desk::new().await;
    let padded = format!("{SLICED}{}", " ".repeat(CONFIG + 1 - SLICED.len()));
    let too_large = three_mf(&bambu(), &[(SLICE_INFO, &padded)]);
    let mut lying = too_large.clone();
    let (directory, entry) = places_of(&lying, SLICE_INFO);
    lying[directory + 24..directory + 28].copy_from_slice(&[100, 0, 0, 0]);
    lying[entry + 22..entry + 26].copy_from_slice(&[100, 0, 0, 0]);

    for file in [too_large, lying] {
        assert_eq!(desk.details(file).await["sliced"], false);
    }
    // 600 MB of spaces, in 600 KB.
    let model = format!("<model>{}</model>", " ".repeat(600 * 1024 * 1024));
    assert_eq!(desk.details(three_mf(&model, &[])).await, unreadable());
}

#[tokio::test]
async fn a_zip_has_at_most_2000_entries() {
    let desk = Desk::new().await;
    let names: Vec<String> = (0..2000).map(|number| format!("{number}.png")).collect();
    let model = bambu();
    let with = |others: usize| {
        let mut entries = vec![(MODEL, model.as_bytes())];
        entries.extend(names[..others].iter().map(|name| (name.as_str(), &b""[..])));
        zip(&entries)
    };
    assert_eq!(
        desk.details(with(1999)).await["slicer"]["name"],
        "BambuStudio"
    );
    assert_eq!(desk.details(with(2000)).await, unreadable());
}

// --- What a request does with them -------------------------------------------------------------

/// The grams of the filament that a choice is for, for as many prints as are asked for.
#[tokio::test]
async fn the_file_suggests_grams_to_whoever_approves() {
    let desk = Desk::new().await;
    let mut suggested = Vec::new();
    for name in ["sliced-all-plates.gcode.3mf", "project.3mf"] {
        let upload = desk.uploaded(name, real(name)).await;
        let choices = json!([
            {"product_id": 1, "model_filament": 1}, {"product_id": 1, "model_filament": 2},
            {"product_id": 1}, {"product_id": 1, "model_filament": 3},
        ]);
        let fields = json!({"upload_id": upload["id"], "quantity": 3, "choices": choices});
        let id = desk.submitted(fields).await;
        for session in [&desk.admin, &desk.editor, &desk.rita] {
            let choices = desk.seen(session, id).await["choices"].clone();
            let choices = choices.as_array().unwrap().iter();
            let grams = choices.map(|choice| choice.get("suggested_grams").cloned());
            suggested.push(json!(grams.collect::<Vec<_>>()));
        }
    }
    let nothing = json!([null, null, null, null]);
    let expected = [
        json!([9, 3, null, 3]),
        nothing.clone(),
        nothing.clone(),
        nothing.clone(),
        nothing.clone(),
        nothing,
    ];
    assert_eq!(suggested, expected);
}

#[tokio::test]
async fn an_stl_has_no_details() {
    let desk = Desk::new().await;
    let upload = desk.uploaded("cube.stl", ASCII_STL.to_vec()).await;
    assert_eq!(upload["details"], Value::Null);
    let request = desk.submitted_with(&upload).await;
    assert_eq!(request["model_details"], Value::Null);
}

/// The details stay with the request, also when there is only the one warning.
#[tokio::test]
async fn an_unreadable_file_can_be_asked_for() {
    let desk = Desk::new().await;
    let upload = desk.uploaded("a.3mf", three_mf("no XML", &[])).await;
    let request = desk.submitted_with(&upload).await;
    assert_eq!(request["model_details"], unreadable());
}
