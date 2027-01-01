//! Refresh now and the status of the catalog's syncs: the two files downloaded, checked and
//! stored, and what the status says when that fails. `tests/catalog_links.rs` has what a sync
//! does to the products.

mod support;

use std::time::Duration;

use insta::{assert_json_snapshot, assert_snapshot};
use reqwest::Method;
use serde_json::{Value, json};
use support::answer::{Answer, send};
use support::callers::cookie;
use support::fake_catalog::{
    Asked, ETAG, LAST_MODIFIED, Reply, changed_export, color_codes, export, export_file, file,
    gzipped, list_file, size, variant,
};
use support::shelf::{CATALOG_SYNC, Shelf, refused};
use support::waiting::wait_until;

const TABLES: [&str; 5] = [
    "catalog_brand",
    "catalog_filament",
    "catalog_variant",
    "catalog_size",
    "bambu_color_code",
];

async fn refresh_now(shelf: &Shelf) -> Answer {
    shelf
        .by(&shelf.admin, Method::POST, CATALOG_SYNC, json!({}))
        .await
}

async fn status(shelf: &Shelf) -> Answer {
    let request = shelf.server.get(CATALOG_SYNC);
    send(request.header("Cookie", cookie(&shelf.admin))).await
}

// --- A sync that works -------------------------------------------------------------------------

#[tokio::test]
async fn before_any_sync_there_is_nothing_to_say() {
    let (_catalog, shelf) = Shelf::with_fake_catalog().await;

    assert_json_snapshot!(status(&shelf).await.json());
}

/// Only Bambu Lab's part is kept. How each column is written is part of it: an
/// upgraded database has rows that release 1.4.0 wrote.
#[tokio::test]
async fn both_files_are_stored() {
    let (catalog, shelf) = Shelf::with_fake_catalog().await;
    let mut export = export();
    let variants = export["variants"].as_array_mut().unwrap();
    variants.push(variant(
        "var-dual",
        "Aurora \"Purple\" é",
        "#7f3696",
        "id-fil-pla-basic",
        &json!({"color_hexes": ["#006ec9", "#7F3696"], "traits": {"coextruded": true},
                "moved_from": ["old-1", "oldé-2"]}),
    ));
    let blend = json!({"color_hexes": ["#112233", "#445566"],
                       "traits": {"gradual_color_change": true}});
    variants.push(variant(
        "var-blend",
        "Blend",
        "#112233",
        "id-fil-pla-basic",
        &blend,
    ));
    let sizes = export["sizes"].as_array_mut().unwrap();
    let light = json!({"filament_weight": 249.5, "article_number": null, "moved_from": ["s"]});
    sizes.push(size("size-dual", "id-var-dual", &light));
    let links = export["purchase_links"].as_array_mut().unwrap();
    for (size, store, url) in [
        (
            "id-size-dual",
            json!(null),
            "https://a.example/?q=\"é\"\u{1F600}",
        ),
        ("id-size-dual", json!("nobody"), "https://b.example/\\"),
        ("id-size-dual", json!("id-store"), "c\u{7f}\u{1}\n"),
    ] {
        links.push(json!({"size_id": size, "store_id": store, "url": url}));
    }
    catalog.ofdb.serve(&[export_file(&export, ETAG)]);

    let answer = refresh_now(&shelf).await;

    let times = ["last_success_at", "last_attempt_at"];
    assert_json_snapshot!(answer.json_without(&times));
    assert_snapshot!(shelf.stored(&TABLES).await);
    assert_snapshot!(shelf.stored(&["catalog_sync"]).await);
    assert_eq!(status(&shelf).await.text, answer.text);
}

#[tokio::test]
async fn the_first_sync_asks_for_the_whole_files() {
    let (catalog, shelf) = Shelf::with_fake_catalog().await;

    shelf.refresh().await;

    for source in [&catalog.ofdb, &catalog.bambustudio] {
        let requests = source.requests();
        assert_eq!(requests.len(), 1);
        assert!(source.url.ends_with(&requests[0].path));
        assert_eq!(
            requests[0].header("user-agent"),
            Some("RollCall catalog sync")
        );
        assert_eq!(asked_since(&requests[0]), (None, None));
    }
}

/// Which copy it says it has.
fn asked_since(asked: &Asked) -> (Option<&str>, Option<&str>) {
    let [etag, date] = ["if-none-match", "if-modified-since"].map(|name| asked.header(name));
    (etag, date)
}

#[tokio::test]
async fn a_file_that_has_not_changed_is_kept() {
    let (catalog, shelf) = Shelf::with_fake_catalog().await;
    let first = shelf.refresh().await;
    let stored = shelf.stored(&TABLES).await;
    for source in [&catalog.ofdb, &catalog.bambustudio] {
        source.serve(&[Reply::Status(304)]);
    }

    let second = shelf.refresh().await;

    let asked = catalog.ofdb.last();
    assert_eq!(asked_since(&asked), (Some(ETAG), Some(LAST_MODIFIED)));
    let asked = catalog.bambustudio.last();
    assert_eq!(
        asked_since(&asked),
        (Some("\"bs-v1\""), Some(LAST_MODIFIED))
    );
    for source in ["ofdb", "bambustudio"] {
        let (first, second) = (&first[source], &second[source]);
        assert_eq!(second["last_result"], "not_modified");
        assert_eq!(second["last_reason"], Value::Null);
        assert_eq!(second["dataset_version"], first["dataset_version"]);
        assert_eq!(second["last_attempt_at"], second["last_success_at"]);
        assert!(second["last_success_at"].as_str() > first["last_success_at"].as_str());
    }
    assert_eq!(second["colors"], 4);
    assert_eq!(shelf.stored(&TABLES).await, stored);
    // The next one asks the same.
    shelf.refresh().await;
    let asked = catalog.ofdb.last();
    assert_eq!(asked_since(&asked), (Some(ETAG), Some(LAST_MODIFIED)));
}

#[tokio::test]
async fn a_changed_file_replaces_the_copy() {
    let (catalog, shelf) = Shelf::with_fake_catalog().await;
    shelf.refresh().await;
    let changed = export_file(&changed_export(), "\"v2-etag\"");
    catalog.ofdb.serve(&[changed]);
    let list = list_file(&color_codes(&[("10102", "GFA01", "W1")]));
    catalog.bambustudio.serve(&[list]);

    let status = shelf.refresh().await;

    assert_eq!(status["ofdb"]["dataset_version"], "2026.11.15");
    assert_snapshot!(shelf.stored(&TABLES).await);
    shelf.refresh().await;
    assert_eq!(asked_since(&catalog.ofdb.last()).0, Some("\"v2-etag\""));
}

/// A header that is missing, empty or longer than its column is not sent back. One that comes
/// with a 304 replaces the old one, if it fits.
#[tokio::test]
async fn the_headers_that_are_kept() {
    let (catalog, shelf) = Shelf::with_fake_catalog().await;
    let body = gzipped(export().to_string().as_bytes());
    let headers = |etag: &str, date: &str| {
        let headers = vec![
            ("ETag", etag.to_owned()),
            ("Last-Modified", date.to_owned()),
        ];
        Reply::File(body.clone(), headers)
    };
    let mut said = String::new();
    for reply in [
        Reply::File(body.clone(), Vec::new()),
        headers("", ""),
        headers(&"e".repeat(201), &"d".repeat(65)),
        headers(&"e".repeat(200), &"d".repeat(64)),
        Reply::Status(304),
        headers("W/\"weak\"", "whenever"),
    ] {
        catalog.ofdb.serve(&[reply]);
        shelf.refresh().await;
        shelf.refresh().await;
        let asked = catalog.ofdb.last();
        said += &format!("{:?}\n", asked_since(&asked));
    }
    assert_snapshot!(said);
}

#[tokio::test]
async fn a_file_that_moved_is_followed() {
    let (catalog, shelf) = Shelf::with_fake_catalog().await;
    shelf.refresh().await;
    let moved = Reply::MovedTo(format!("{}/elsewhere", catalog.origin));
    let relative = Reply::MovedTo("/again".to_owned());
    let there = export_file(&changed_export(), ETAG);
    catalog.ofdb.serve(&[moved, relative, there]);

    let status = shelf.refresh().await;

    assert_eq!(status["ofdb"]["last_result"], "updated", "{status}");
    let asked = catalog.ofdb.last();
    assert_eq!(asked.path, "/again");
    assert_eq!(asked_since(&asked), (Some(ETAG), Some(LAST_MODIFIED)));

    // As often as a browser would, and no more.
    let twenty = [
        vec![Reply::MovedTo("/x".to_owned()); 20],
        vec![export_file(&export(), ETAG)],
    ];
    catalog.ofdb.serve(&twenty.concat());
    assert_eq!(shelf.refresh().await["ofdb"]["last_result"], "updated");
    let more = [vec![Reply::MovedTo("/x".to_owned())], twenty.concat()];
    catalog.ofdb.serve(&more.concat());
    let status = shelf.refresh().await;
    assert_eq!(status["ofdb"]["last_reason"], "could not reach OFDB");
}

// --- A sync that fails -------------------------------------------------------------------------

/// An address that nothing answers at.
fn nowhere() -> Reply {
    Reply::MovedTo("http://127.0.0.1:9/".to_owned())
}

/// Whatever goes wrong with one file, its copy stays, the status says why, and the other file is
/// synced all the same.
#[tokio::test]
async fn a_failed_download_keeps_the_copy() {
    let (catalog, shelf) = Shelf::with_fake_catalog().await;
    let mut last = shelf.refresh().await;
    let stored = shelf.stored(&TABLES).await;
    let whole = gzipped(export().to_string().as_bytes());
    let failures = [
        nowhere(),
        Reply::HangUp,
        Reply::CutShort(whole[..200].to_vec()),
        Reply::Status(500),
        Reply::Status(404),
        Reply::Status(204),
        Reply::Status(302),
    ];
    let mut said = String::new();
    for (source, name, other) in [
        (&catalog.ofdb, "ofdb", "bambustudio"),
        (&catalog.bambustudio, "bambustudio", "ofdb"),
    ] {
        let works = source.answers_now();
        for failure in &failures {
            source.serve(std::slice::from_ref(failure));
            let status = shelf.refresh().await;
            let failed = &status[name];
            assert_eq!(failed["last_result"], "failed", "{failure:?}");
            said += &format!("{name}: {}\n", failed["last_reason"].as_str().unwrap());
            let success = &last[name]["last_success_at"];
            assert_eq!(&failed["last_success_at"], success);
            assert!(failed["last_attempt_at"].as_str() > success.as_str());
            assert_eq!(failed["dataset_version"], last[name]["dataset_version"]);
            assert_eq!(status[other]["last_result"], "updated");
        }
        source.serve(&[works]);
        last = shelf.refresh().await;
    }
    assert_snapshot!(said);
    assert_eq!(shelf.stored(&TABLES).await, stored);
}

/// This takes a minute: that is how long the server waits for the file.
#[tokio::test]
async fn a_source_that_says_nothing_is_given_up_on() {
    let (catalog, shelf) = Shelf::with_fake_catalog().await;
    catalog.ofdb.serve(&[Reply::Silence]);

    let status = shelf.refresh().await;

    let reason = &status["ofdb"]["last_reason"];
    assert_eq!(reason, "OFDB did not answer in time");
    assert_eq!(status["bambustudio"]["last_result"], "updated");
}

/// Nothing was asked about, so it isn't an answer.
#[tokio::test]
async fn not_modified_without_a_copy_is_a_failure() {
    let (catalog, shelf) = Shelf::with_fake_catalog().await;
    catalog.ofdb.serve(&[Reply::Status(304)]);
    catalog.bambustudio.serve(&[Reply::Status(304)]);

    let status = shelf.refresh().await;

    assert_eq!(status["ofdb"]["last_reason"], "OFDB answered 304");
    assert_eq!(status["ofdb"]["last_success_at"], Value::Null);
    assert_eq!(status["bambustudio"]["last_reason"], "GitHub answered 304");
}

/// At the limits: 64 MiB for the export as it is downloaded and 256 MiB unpacked, and 16 MiB for
/// the list.
#[tokio::test]
async fn a_file_that_is_too_large_is_refused() {
    let (catalog, shelf) = Shelf::with_fake_catalog().await;
    let spaces = |mebibytes: usize, more: usize| vec![b' '; mebibytes * 1024 * 1024 + more];
    let mut said = String::new();

    for (ofdb, list) in [
        (spaces(64, 1), spaces(16, 1)),
        (spaces(64, 0), spaces(16, 0)),
        (gzipped(&spaces(256, 1)), Vec::new()),
        (gzipped(&spaces(256, 0)), Vec::new()),
    ] {
        catalog.ofdb.serve(&[file(ofdb, ETAG)]);
        catalog.bambustudio.serve(&[file(list, ETAG)]);
        let status = shelf.refresh().await;
        said += &format!(
            "{} | {}\n",
            status["ofdb"]["last_reason"], status["bambustudio"]["last_reason"]
        );
    }

    assert_snapshot!(said);
}

/// Files that aren't what they should be, with the reason for each.
#[tokio::test]
async fn an_export_that_makes_no_sense_is_refused() {
    let (catalog, shelf) = Shelf::with_fake_catalog().await;
    let whole = gzipped(export().to_string().as_bytes());
    let gz = |text: &str| gzipped(text.as_bytes());
    let changed = |table: &str, value: Value| {
        let mut export = export();
        export[table] = value;
        gzipped(export.to_string().as_bytes())
    };
    let mut twice = export();
    twice["brands"][0]["slug"] = json!("bambu_lab");
    let mut no_lines = export();
    no_lines["filaments"].as_array_mut().unwrap().drain(..2);
    let files = [
        ("empty", Vec::new()),
        ("not gzip", b"not gzip at all".to_vec()),
        ("cut short", whole[..whole.len() - 40].to_vec()),
        ("without its checksum", whole[..whole.len() - 8].to_vec()),
        (
            "a wrong checksum",
            [&whole[..whole.len() - 8], &[0; 8]].concat(),
        ),
        ("with more after it", [&whole[..], b"more"].concat()),
        ("two in one", [&whole[..], &gz("x")].concat()),
        ("not JSON", gz("{not json")),
        ("no text", gz("")),
        ("not UTF-8", gzipped(b"{\"version\": \"\xff\"}")),
        ("a list", gz("[1, 2]")),
        ("null", gz("null")),
        ("no version", gz("{}")),
        ("a number as version", changed("version", json!(1))),
        ("an empty version", changed("version", json!(""))),
        ("a long version", changed("version", json!("é".repeat(65)))),
        (
            "a version that fits",
            changed("version", json!("é".repeat(64))),
        ),
        ("no brands", changed("brands", json!([]))),
        ("brands as an object", changed("brands", json!({}))),
        ("a brand as a text", changed("brands", json!(["x"]))),
        ("two Bambu Labs", gzipped(twice.to_string().as_bytes())),
        ("filaments as null", changed("filaments", json!(null))),
        ("no lines", gzipped(no_lines.to_string().as_bytes())),
        ("variants as an object", changed("variants", json!({}))),
        ("sizes as null", changed("sizes", json!(null))),
        ("stores as a list of lists", changed("stores", json!([[]]))),
        (
            "purchase links as a number",
            changed("purchase_links", json!(3)),
        ),
        ("no colors", changed("variants", json!([]))),
        ("NaN and more", {
            let text = export().to_string();
            gz(&text
                .replacen("1.26", "NaN", 1)
                .replacen("1.25", "Infinity", 1))
        }),
        ("a field twice", {
            let text = export().to_string();
            gz(&text.replacen("\"version\"", "\"version\":3,\"version\"", 1))
        }),
        ("half a character", {
            let text = export().to_string();
            gz(&text.replacen("PETG HF", "\\ud800", 1))
        }),
    ];
    let mut said = String::new();
    for (what, body) in files {
        catalog.ofdb.serve(&[file(body, ETAG)]);
        let status = shelf.refresh().await;
        let ofdb = &status["ofdb"];
        let (result, reason) = (&ofdb["last_result"], &ofdb["last_reason"]);
        said += &format!("{what}: {result} {reason}, {} colors\n", status["colors"]);
    }
    assert_snapshot!(said);
}

/// Every field that is read, given in ways that it can't be, and in ways that it can.
#[tokio::test]
async fn an_export_s_fields_are_checked() {
    let (catalog, shelf) = Shelf::with_fake_catalog().await;
    let texts = [
        json!(null),
        json!(""),
        json!(1),
        json!([]),
        json!("x".repeat(201)),
    ];
    let numbers = [
        json!(null),
        json!("x"),
        json!("1000"),
        json!(" 1_0.5 "),
        json!("1e3"),
        json!(true),
        json!([]),
        json!(1.5),
        json!(1.0),
        json!(-3),
        json!(1e300),
    ];
    let flags = [
        json!(null),
        json!(0),
        json!(1),
        json!(2),
        json!(1.0),
        json!(0.5),
        json!("yes"),
        json!("OFF"),
        json!("maybe"),
        json!([]),
    ];
    let hexes = [
        json!("#12345"),
        json!("black"),
        json!("#aaBBcc\n"),
        json!("112233"),
    ];
    let lists = [
        json!([]),
        json!("x"),
        json!({}),
        json!([1]),
        json!(["ok", ""]),
        json!(["x".repeat(37)]),
    ];
    let long = |length: usize| vec![json!("é".repeat(length)), json!("é".repeat(length + 1))];
    let hex_lists = vec![
        json!(["#112233", "x"]),
        json!([]),
        json!(["#112233", "#ddeeff"]),
    ];
    let mut said = String::new();
    // Bambu Lab's own record in each table, and values for its fields.
    for (table, record, field, values) in [
        ("brands", 1, "uuid", [texts.to_vec(), long(36)].concat()),
        ("brands", 1, "id", texts.to_vec()),
        ("brands", 1, "moved_from", lists.to_vec()),
        ("brands", 1, "name", [texts.to_vec(), long(200)].concat()),
        ("filaments", 0, "uuid", texts.to_vec()),
        ("filaments", 0, "id", vec![json!(5)]),
        ("filaments", 0, "name", texts.to_vec()),
        (
            "filaments",
            0,
            "material",
            [texts.to_vec(), long(64)].concat(),
        ),
        ("filaments", 0, "brand_id", texts[..3].to_vec()),
        ("filaments", 0, "density", numbers.to_vec()),
        ("filaments", 0, "min_print_temperature", numbers.to_vec()),
        (
            "filaments",
            0,
            "max_print_temperature",
            vec![json!("a"), json!("7")],
        ),
        (
            "filaments",
            0,
            "min_bed_temperature",
            vec![json!("a"), json!("-7")],
        ),
        (
            "filaments",
            0,
            "max_bed_temperature",
            vec![json!("a"), json!(70)],
        ),
        ("variants", 1, "uuid", texts.to_vec()),
        ("variants", 1, "name", texts.to_vec()),
        (
            "variants",
            1,
            "color_hex",
            [texts.to_vec(), hexes.to_vec()].concat(),
        ),
        (
            "variants",
            1,
            "color_hexes",
            [lists.to_vec(), hex_lists].concat(),
        ),
        ("variants", 1, "discontinued", flags.to_vec()),
        (
            "variants",
            1,
            "traits",
            vec![json!(null), json!([]), json!({"a": 1})],
        ),
        (
            "variants",
            1,
            "traits",
            vec![json!({"gradual_color_change": 1})],
        ),
        ("sizes", 0, "uuid", texts.to_vec()),
        ("sizes", 0, "filament_weight", numbers.to_vec()),
        ("sizes", 0, "spool_refill", flags.to_vec()),
        (
            "sizes",
            0,
            "article_number",
            [texts.to_vec(), long(64)].concat(),
        ),
        ("sizes", 0, "discontinued", flags.to_vec()),
        (
            "purchase_links",
            0,
            "url",
            [texts.to_vec(), long(2000)].concat(),
        ),
        ("purchase_links", 0, "store_id", texts.to_vec()),
        ("purchase_links", 0, "size_id", vec![json!(null)]),
        ("stores", 0, "name", texts.to_vec()),
        ("stores", 0, "id", vec![json!(null), json!(3)]),
    ] {
        for value in [None].into_iter().chain(values.into_iter().map(Some)) {
            let mut export = export();
            let record = export[table][record].as_object_mut().unwrap();
            match &value {
                Some(value) => record.insert(field.to_owned(), value.clone()),
                None => record.shift_remove(field),
            };
            catalog.ofdb.serve(&[export_file(&export, ETAG)]);
            let status = shelf.refresh().await;
            let value = value.map_or("(none)".to_owned(), |value| value.to_string());
            let value = if value.len() > 30 {
                format!("({} characters)", value.chars().count() - 2)
            } else {
                value
            };
            said += &format!("{table}.{field} {value}: ");
            if status["ofdb"]["last_result"] == "failed" {
                said += status["ofdb"]["last_reason"].as_str().unwrap();
            } else {
                said += &stored_value(&shelf, table, field).await;
            }
            said.push('\n');
        }
    }
    assert_snapshot!(said);
}

/// What was stored for the records that the test above changes.
async fn stored_value(shelf: &Shelf, table: &str, field: &str) -> String {
    let (table, column, position) = match (table, field) {
        (_, "id" | "brand_id" | "size_id") => return "ok".to_owned(),
        ("brands", _) => ("catalog_brand", field, ""),
        ("filaments", _) => ("catalog_filament", field, "WHERE position = 0"),
        ("variants", "color_hexes") => ("catalog_variant", "extra_hexes", "WHERE position = 1"),
        ("variants", "traits") => ("catalog_variant", "gradient", "WHERE position = 1"),
        ("variants", _) => ("catalog_variant", field, "WHERE position = 1"),
        ("sizes", "spool_refill") => ("catalog_size", "refill", "ORDER BY rowid LIMIT 1"),
        ("sizes", _) => ("catalog_size", field, "ORDER BY rowid LIMIT 1"),
        _ => ("catalog_size", "purchase_links", "ORDER BY rowid LIMIT 1"),
    };
    let query = format!("SELECT quote({column}) FROM {table} {position}");
    let stored = shelf.server.value(&query).await.unwrap();
    if stored.len() > 200 {
        return format!("({} characters)", stored.chars().count());
    }
    stored
}

/// Two records with one name can't be told apart.
#[tokio::test]
async fn an_export_that_repeats_itself_is_refused() {
    let (catalog, shelf) = Shelf::with_fake_catalog().await;
    let mut said = String::new();
    for table in ["filaments", "variants", "sizes"] {
        for field in ["uuid", "id"] {
            let mut export = export();
            export[table][1][field] = export[table][0][field].clone();
            catalog.ofdb.serve(&[export_file(&export, ETAG)]);
            let status = shelf.refresh().await;
            said += &format!("{table} {field}: {}\n", status["ofdb"]["last_reason"]);
        }
    }
    // What is wrong with a field is said first, and records of other brands aren't looked at.
    let mut export = export();
    export["filaments"][1]["uuid"] = export["filaments"][0]["uuid"].clone();
    export["purchase_links"][0]["url"] = json!(null);
    export["variants"][4]["color_hex"] = json!("red");
    catalog.ofdb.serve(&[export_file(&export, ETAG)]);
    let status = shelf.refresh().await;
    said += &format!("both: {}\n", status["ofdb"]["last_reason"]);
    assert_snapshot!(said);
}

#[tokio::test]
async fn a_list_that_makes_no_sense_is_refused() {
    let (catalog, shelf) = Shelf::with_fake_catalog().await;
    let mut lists: Vec<(String, Vec<u8>)> = [
        r#"{"data": [{"fila_"#,
        "",
        "[1, 2]",
        "3",
        r#"{"entries": []}"#,
        r#"{"data": {}}"#,
        r#"{"data": [1]}"#,
        r#"{"data": [], "total": 0}"#,
        r#"{"data": [{}]}"#,
    ]
    .map(|text| (text.to_owned(), text.as_bytes().to_vec()))
    .to_vec();
    lists.push(("not UTF-8".to_owned(), b"{\"\xff\": 1}".to_vec()));
    for (field, values) in [
        ("fila_color_code", vec!["", "10-1", "1010a", "١", "10101\n"]),
        ("fila_id", vec!["", "GF A00", "GFÄ00", "gfa00"]),
        ("color_code", vec!["", "K-0", "00"]),
    ] {
        let number = "1".repeat(17);
        let values = values.into_iter().chain([number.as_str(), &number[1..]]);
        let values = values
            .map(|text| json!(text))
            .chain([json!(null), json!(10101)]);
        for value in values {
            let mut list = color_codes(&[]);
            list["data"][1][field] = value.clone();
            lists.push((format!("{field} {value}"), list.to_string().into_bytes()));
        }
        let mut list = color_codes(&[]);
        list["data"][1].as_object_mut().unwrap().shift_remove(field);
        lists.push((format!("no {field}"), list.to_string().into_bytes()));
    }
    let mut said = String::new();
    for (what, body) in lists {
        catalog.bambustudio.serve(&[file(body, ETAG)]);
        let status = shelf.refresh().await;
        let list = &status["bambustudio"];
        said += &format!("{what}: {} {}\n", list["last_result"], list["last_reason"]);
    }
    assert_snapshot!(said);
}

/// The database refuses it, and nothing of it is kept.
#[tokio::test]
async fn a_copy_that_can_t_be_stored_is_a_failure() {
    let (_catalog, shelf) = Shelf::with_fake_catalog().await;
    shelf.refresh().await;
    let stored = shelf.stored(&TABLES).await;
    let refuse = "CREATE TRIGGER full BEFORE INSERT ON catalog_size
                  BEGIN SELECT RAISE(ABORT, 'the disk is full'); END;
                  CREATE TRIGGER also_full BEFORE INSERT ON bambu_color_code
                  BEGIN SELECT RAISE(ABORT, 'the disk is full'); END";
    shelf.server.sql(refuse).await;

    let status = shelf.refresh().await;

    let reason = &status["ofdb"]["last_reason"];
    assert_eq!(reason, "could not store the ofdb copy");
    let reason = &status["bambustudio"]["last_reason"];
    assert_eq!(reason, "could not store the bambustudio copy");
    assert_eq!(shelf.stored(&TABLES).await, stored);
}

// --- One at a time -----------------------------------------------------------------------------

/// While it downloads, a second one doesn't start, and others can write.
#[tokio::test]
async fn a_second_sync_does_not_start_while_one_runs() {
    let (catalog, shelf) = Shelf::with_fake_catalog().await;
    catalog.ofdb.hold();

    let during = async {
        wait_until("the download", || !catalog.ofdb.requests().is_empty()).await;
        let second = refresh_now(&shelf).await;
        let write = shelf.product_made("Black", "PLA", "000000FF").await;
        assert_eq!(status(&shelf).await.json()["colors"], 0);
        catalog.ofdb.release();
        (second, write)
    };
    let (first, (second, _)) = tokio::join!(shelf.refresh(), during);

    assert_eq!(first["ofdb"]["last_result"], "updated");
    let running = "A catalog sync is already running".to_owned();
    assert_eq!(refused(&second), (409, running));
    assert_eq!(catalog.ofdb.requests().len(), 1);
    // The next one may.
    shelf.refresh().await;
}

/// Whoever asked for it may leave.
#[tokio::test]
async fn a_sync_goes_on_when_its_admin_leaves() {
    let (catalog, shelf) = Shelf::with_fake_catalog().await;
    catalog.ofdb.hold();
    let request = shelf.server.write(Method::POST, CATALOG_SYNC, &shelf.admin);
    let request = request.timeout(Duration::from_millis(500));

    assert!(request.send().await.unwrap_err().is_timeout());
    assert_eq!(catalog.ofdb.requests().len(), 1);
    catalog.ofdb.release();

    let done = "SELECT count(*) FROM catalog_sync";
    while shelf.server.count(done).await < 2 {
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    let status = status(&shelf).await.json();
    assert_eq!(status["bambustudio"]["last_result"], "updated");
}
