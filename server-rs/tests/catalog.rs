//! The Catalog page: the filament lines and their colors, which of them are on the shelf, and
//! what on the shelf looks like the others.

mod support;

use insta::{assert_json_snapshot, assert_snapshot};
use reqwest::Method;
use rollcall::decoder::SyntheticTag;
use serde_json::{Value, json};
use support::callers::time_from_now;
use support::server::Server;
use support::shelf::{PRODUCTS, SPOOLS, Shelf, done, same_tag};

const CATALOG: &str = "/api/v1/catalog";

/// The colors of a catalog by name.
async fn color(shelf: &Shelf, name: &str) -> Value {
    let catalog = shelf.read(CATALOG).await;
    let lines = catalog["lines"].as_array().unwrap();
    let mut colors = lines
        .iter()
        .flat_map(|line| line["colors"].as_array().unwrap());
    colors.find(|color| color["name"] == name).unwrap().clone()
}

/// A tag that BambuStudio's list has as Black.
fn black(number: u8) -> SyntheticTag {
    SyntheticTag {
        variant_id: "A00-K0".to_owned(),
        ..same_tag(number, "000000FF")
    }
}

/// A product made by hand, and linked by hand to a color. Returns its ID.
async fn linked(shelf: &Shelf, name: &str, rgba: &str, color: &str) -> i64 {
    let product = shelf.product_made(name, "PLA", rgba).await;
    let path = format!("{PRODUCTS}/{product}");
    done(shelf.patch(&path, json!({"catalog_color": color})).await);
    product
}

async fn act(shelf: &Shelf, spool: i64, action: &str) {
    let path = format!("{SPOOLS}/{spool}/events");
    done(shelf.post(&path, json!({"action": action})).await);
}

async fn on_order(shelf: &Shelf, product: i64, spools: i64) {
    let path = format!("/api/v1/shopping-list/items/{product}/on-order");
    done(shelf.put(&path, json!({"on_order": spools})).await);
}

// --- The catalog itself ------------------------------------------------------------------------

#[tokio::test]
async fn before_the_first_sync_it_is_empty() {
    let shelf = Shelf::new().await;

    assert_json_snapshot!(shelf.read(CATALOG).await);
}

/// In OFDB's order. A line can have no colors.
#[tokio::test]
async fn it_lists_the_lines_with_their_colors() {
    let shelf = Shelf::with_catalog().await;
    shelf
        .server
        .sql(
            "INSERT INTO catalog_filament (uuid, brand_uuid, position, name, material, moved_from)
             VALUES ('none', 'bambu', -1, 'New line', 'PA', '[]');
             UPDATE catalog_variant SET position = 9 WHERE uuid = 'black';
             INSERT INTO catalog_sync (source, started_at, finished_at, result, dataset_version)
             VALUES ('ofdb', '2026-11-01 03:00:00.000000', '2026-11-01 03:00:01.500000',
                     'updated', '2026.10.30'),
                    ('ofdb', '2026-11-02 03:00:00.000000', '2026-11-02 03:00:01.000000',
                     'not_modified', '2026.10.31'),
                    ('ofdb', '2026-11-03 03:00:00.000000', '2026-11-03 03:00:01.000000',
                     'failed', NULL),
                    ('bambustudio', '2026-11-04 03:00:00.000000', '2026-11-04 03:00:01.000000',
                     'updated', NULL)",
        )
        .await;

    assert_json_snapshot!(shelf.read(CATALOG).await);
}

/// The store's address and the similarity cutoff are settings, and count at once.
#[tokio::test]
async fn the_settings_are_used_at_once() {
    let shelf = Shelf::on(Server::start_with(&[("SIMILARITY_CUTOFF", "3.25")])).await;
    let mut said = String::new();
    let settings = async || {
        let catalog = shelf.read(CATALOG).await;
        format!("{} {}\n", catalog["cutoff"], catalog["store_address"])
    };
    said += &settings().await;

    let values = json!({"values": {"similarity_cutoff": "1.5",
                                   "store_address": "https://eu.store.bambulab.com/"}});
    let path = "/api/v1/settings/catalog";
    done(shelf.by(&shelf.admin, Method::PUT, path, values).await);
    said += &settings().await;
    let values = json!({"values": {"similarity_cutoff": "20"}});
    done(shelf.by(&shelf.admin, Method::PUT, path, values).await);
    said += &settings().await;

    assert_snapshot!(said);
}

/// The syncs have failed since the last one that worked, and that was 14 days ago.
#[tokio::test]
async fn it_can_be_out_of_date() {
    let shelf = Shelf::new().await;
    let mut said = String::new();
    for (what, syncs) in [
        ("never worked", vec![("ofdb", "-30 days", "failed")]),
        ("not failed", vec![("ofdb", "-30 days", "updated")]),
        (
            "14 days",
            vec![
                ("ofdb", "-14 days", "updated"),
                ("ofdb", "-1 days", "failed"),
            ],
        ),
        (
            "less",
            vec![
                ("ofdb", "-335 hours", "updated"),
                ("ofdb", "-1 days", "failed"),
            ],
        ),
        (
            "works again",
            vec![
                ("ofdb", "-40 days", "updated"),
                ("ofdb", "-39 days", "failed"),
                ("ofdb", "-20 days", "not_modified"),
            ],
        ),
        (
            "only BambuStudio's list",
            vec![
                ("bambustudio", "-30 days", "updated"),
                ("ofdb", "-20 days", "updated"),
                ("bambustudio", "-1 days", "failed"),
            ],
        ),
    ] {
        shelf.server.sql("DELETE FROM catalog_sync").await;
        for (source, when, result) in syncs {
            let when = time_from_now(when);
            shelf
                .server
                .sql(&format!(
                    "INSERT INTO catalog_sync (source, started_at, finished_at, result)
                     VALUES ('{source}', {when}, {when}, '{result}')"
                ))
                .await;
        }
        let catalog = shelf.read(CATALOG).await;
        said += &format!(
            "{what}: {}, {}\n",
            catalog["synced"], catalog["out_of_date"]
        );
    }
    assert_snapshot!(said);
}

// --- What is on the shelf ----------------------------------------------------------------------

/// A color is owned while a product that is linked to it has a spool that isn't empty.
#[tokio::test]
async fn a_color_shows_the_products_linked_to_it() {
    let shelf = Shelf::with_catalog().await;
    let mine = linked(&shelf, "my Black", "050505aa", "black").await;
    let sealed = shelf.spool_added(mine).await;
    act(&shelf, sealed, "opened").await;
    shelf.spool_added(mine).await;
    // A tag can give the color to a second product.
    let scanned = shelf.scan(&black(1), "received").await;
    let scanned = scanned["product"]["id"].as_i64().unwrap();
    let jade = linked(&shelf, "Jade", "FFFFFFFF", "jade").await;
    let empty = shelf.spool_added(jade).await;
    act(&shelf, empty, "opened").await;
    act(&shelf, empty, "empty").await;
    // Of two products with one name, the older is first.
    let whisper = linked(&shelf, "Whisper", "9CDBD9FF", "whisper").await;
    shelf.spool_added(whisper).await;
    on_order(&shelf, mine, 2).await;
    on_order(&shelf, scanned, 1).await;
    on_order(&shelf, jade, 4).await;

    let mut said = String::new();
    for name in ["Black", "Jade White", "Arctic Whisper", "Red"] {
        let color = serde_json::to_string_pretty(&color(&shelf, name).await).unwrap();
        said += &format!("{color}\n");
    }
    assert_snapshot!(said);
}

/// Neither the tag's color nor any other is owned then.
#[tokio::test]
async fn a_link_to_a_color_that_is_gone_counts_nowhere() {
    let shelf = Shelf::with_catalog().await;
    shelf.scan(&black(1), "received").await;
    shelf
        .server
        .sql("UPDATE product SET catalog_manual_uuid = 'gone', catalog_manual_name = 'Gone'")
        .await;
    on_order(&shelf, 1, 2).await;

    let black = color(&shelf, "Black").await;

    let of = |field: &str| black[field].clone();
    assert_eq!((of("owned"), of("on_order")), (json!(false), json!(0)));
    assert_eq!(of("linked_none_in_stock"), json!([]));
    // It is like the color, as any other product is.
    assert_eq!(of("similar").as_array().unwrap().len(), 1);
}

/// The closest first, then the same material, then by name.
#[tokio::test]
async fn a_color_shows_what_looks_like_it() {
    let shelf = Shelf::with_catalog().await;
    for (name, material, color, actions) in [
        ("Gray", "PLA", "808080FF", &[][..]),
        ("Near black", "PLA-CF", "0A0A0AFF", &[]),
        ("b", "PETG", "000000FF", &["opened"]),
        ("a", "pla", "00000000", &["opened"]),
        ("B", "p LA", "000000ff", &[]),
        ("a", "PETG", "000000FF", &[]),
        ("Empty", "PLA", "000000FF", &["opened", "empty"]),
        ("Snow", "PLA", "FEFEFEFF", &[]),
    ] {
        let product = shelf.product_made(name, material, color).await;
        let spool = shelf.spool_added(product).await;
        for action in actions {
            act(&shelf, spool, action).await;
        }
    }
    // No spool at all.
    shelf.product_made("None", "PLA", "000000FF").await;
    let owned = linked(&shelf, "Its own", "000000FF", "black").await;
    shelf.spool_added(owned).await;

    let mut said = String::new();
    for name in ["Black", "Jade White", "Arctic Whisper", "Red"] {
        said += &format!("{name}\n");
        for similar in color(&shelf, name).await["similar"].as_array().unwrap() {
            said += &format!("  {similar}\n");
        }
    }
    assert_snapshot!(said);
}

/// How far each color is from Black, as it is shown.
#[tokio::test]
async fn differences_are_rounded_after_they_are_compared() {
    let shelf = Shelf::on(Server::start_with(&[("SIMILARITY_CUTOFF", "50")])).await;
    shelf.server.sql(include_str!("seeds/catalog.sql")).await;
    for number in 0..40 {
        let color = format!(
            "{:02X}{:02X}{:02X}FF",
            number * 6,
            number * 3,
            255 - number * 5
        );
        let product = shelf
            .product_made(&format!("{number:02}"), "PLA", &color)
            .await;
        shelf.spool_added(product).await;
    }
    let mut said = String::new();
    for name in ["Black", "Cream"] {
        for similar in color(&shelf, name).await["similar"].as_array().unwrap() {
            let (hex, delta_e) = (&similar["hex"], &similar["delta_e"]);
            said += &format!("{name} {}: {delta_e}\n", hex.as_str().unwrap());
        }
    }
    assert_snapshot!(said);

    // Just over the cutoff, although it would be shown as 1.6.
    let found = async |cutoff: &str| {
        let values = json!({"values": {"similarity_cutoff": cutoff}});
        let path = "/api/v1/settings/catalog";
        done(shelf.by(&shelf.admin, Method::PUT, path, values).await);
        let black = color(&shelf, "Black").await;
        black["similar"].as_array().unwrap().len()
    };
    let near = shelf.product_made("Near", "PLA", "0A0A0AFF").await;
    shelf.spool_added(near).await;
    let mut counts = Vec::new();
    for cutoff in ["1.5", "1.55", "1.6", "1.65", "2"] {
        counts.push(format!("{cutoff}: {}", found(cutoff).await));
    }
    assert_snapshot!(counts.join("\n"));
}
