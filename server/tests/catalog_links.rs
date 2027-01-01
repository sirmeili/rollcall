//! What a sync of the catalog does to the products: which catalog color each is, and the name
//! that a product gets with its first one.

mod support;

use insta::assert_snapshot;
use rollcall::decoder::SyntheticTag;
use serde_json::{Value, json};
use support::fake_catalog::{
    FakeCatalog, Reply, changed_export, color_codes, export, export_file, list_file, size, variant,
};
use support::shelf::{PRODUCTS, Shelf, done, id_of, same_tag};

/// PLA Basic Black, as BambuStudio's list has it.
fn black(number: u8) -> SyntheticTag {
    listed(number, "A00-K0")
}

fn listed(number: u8, variant: &str) -> SyntheticTag {
    SyntheticTag {
        variant_id: variant.to_owned(),
        ..same_tag(number, "000000FF")
    }
}

async fn scanned(shelf: &Shelf, tag: &SyntheticTag) -> i64 {
    id_of(&shelf.scan(tag, "received").await["product"])
}

async fn link(shelf: &Shelf, product: i64, color: &str) {
    let path = format!("{PRODUCTS}/{product}");
    done(shelf.patch(&path, json!({"catalog_color": color})).await);
}

/// The products by ID: their names, and their links as they are stored.
async fn links(shelf: &Shelf) -> String {
    let links = "SELECT group_concat(id || ': ' || display_name
                     || ', auto ' || coalesce(catalog_auto_uuid, '-')
                     || ', hand ' || coalesce(catalog_manual_uuid || ' (' || catalog_manual_name
                                              || ', ' || catalog_manual_line || ')', '-'),
                     char(10)) FROM product";
    shelf.server.value(links).await.unwrap()
}

/// The link as the API shows it.
async fn shown(shelf: &Shelf, product: i64) -> Value {
    shelf.product(product).await["product"]["catalog_link"].clone()
}

// --- By a product's tag ------------------------------------------------------------------------

/// And nothing else is changed: no event, and nothing in Review.
#[tokio::test]
async fn a_sync_links_products_by_their_tags() {
    let (_catalog, shelf) = Shelf::with_fake_catalog().await;
    for (number, variant) in [(1, "A00-K0"), (2, "A00-K00"), (3, "A00-Z9")] {
        shelf.scan(&listed(number, variant), "received").await;
    }
    // Neither says which color it is: one that a person made, and one that a printer did.
    shelf.product_made("By hand", "PLA", "000000FF").await;
    shelf
        .server
        .sql(
            "INSERT INTO product (material_id, variant_id, filament_type, color_rgba, display_name,
                                  low_stock_threshold, provisional, from_ams, created_at)
             VALUES ('GFA00', NULL, 'PLA', '000000FF', 'From the AMS', 0, 1, 1,
                     '2026-11-01 08:00:00.000000'),
                    ('GFA00', 'A00-K0', 'PLA', '010101FF', 'Provisional', 0, 1, 1,
                     '2026-11-01 08:00:00.000000'),
                    ('', 'A00-K0', 'PLA', '020202FF', 'No material', 0, 0, 0,
                     '2026-11-01 08:00:00.000000')",
        )
        .await;
    let tables = ["event", "spool", "tag"];
    let stored = shelf.stored(&tables).await;
    let review = shelf.read("/api/v1/review").await;

    shelf.refresh().await;

    let shown = serde_json::to_string_pretty(&shown(&shelf, 1).await).unwrap();
    assert_snapshot!(format!("{}\n{shown}", links(&shelf).await));
    assert_eq!(shelf.stored(&tables).await, stored);
    assert_eq!(shelf.read("/api/v1/review").await, review);
}

/// One entry in BambuStudio's list, and one color with its code. Anything else is no link, also
/// where there was one.
#[tokio::test]
async fn a_link_needs_one_entry_and_one_color() {
    let (catalog, shelf) = Shelf::with_fake_catalog().await;
    let product = scanned(&shelf, &black(1)).await;
    let usual = (export(), color_codes(&[]));
    let mut two_colors = export();
    let other = size(
        "size-jade",
        "id-var-jade",
        &json!({"article_number": "10101"}),
    );
    two_colors["sizes"].as_array_mut().unwrap().push(other);
    let mut two_codes = export();
    two_codes["sizes"][1]["article_number"] = json!("10199");
    let mut same_code = export();
    same_code["sizes"][1]["article_number"] = json!("10101");
    let list = |entries| (export(), color_codes(entries));
    let mut said = String::new();

    for (what, (export, codes)) in [
        ("usual", usual.clone()),
        (
            "two entries",
            list(&[("10101", "GFA00", "K0"), ("10102", "GFA00", "K0")]),
        ),
        (
            "an entry twice",
            list(&[("10101", "GFA00", "K0"), ("10101", "GFA00", "K0")]),
        ),
        ("two colors", (two_colors, color_codes(&[]))),
        ("a color with two codes", (two_codes, color_codes(&[]))),
        ("a color with its code twice", (same_code, color_codes(&[]))),
        ("another code", list(&[("99999", "GFA00", "K0")])),
        ("another material", list(&[("10101", "GFA01", "K0")])),
        ("usual again", usual),
    ] {
        catalog.ofdb.serve(&[export_file(&export, "\"e\"")]);
        catalog.bambustudio.serve(&[list_file(&codes)]);
        shelf.refresh().await;
        said += &format!("{what}: {}\n", shown(&shelf, product).await["uuid"]);
    }

    assert_snapshot!(said);
}

/// Such as after an upgrade: the catalog is there, and the product is older than its links.
#[tokio::test]
async fn links_are_worked_out_whatever_became_of_the_files() {
    let (catalog, shelf) = Shelf::with_fake_catalog().await;
    shelf.refresh().await;
    let product = scanned(&shelf, &black(1)).await;
    for status in [500, 304] {
        shelf
            .server
            .sql("UPDATE product SET catalog_auto_uuid = NULL")
            .await;
        for source in [&catalog.ofdb, &catalog.bambustudio] {
            source.serve(&[Reply::Status(status)]);
        }

        shelf.refresh().await;

        assert_eq!(shown(&shelf, product).await["uuid"], "var-black");
    }
}

// --- Made by hand ------------------------------------------------------------------------------

/// Jade White is gone from the export, or has become another color.
fn without_jade(merged_into: &[&str]) -> Reply {
    let mut export = changed_export();
    let variants = export["variants"].as_array_mut().unwrap();
    for uuid in merged_into {
        let more = json!({"moved_from": ["var-older", "var-jade"]});
        variants.push(variant(uuid, "White", "#FFFFFF", "id-fil-petg-hf", &more));
    }
    export_file(&export, "\"v2\"")
}

/// A black spool, which a person says is Jade White.
async fn with_jade_by_hand() -> (FakeCatalog, Shelf, i64) {
    let (catalog, shelf) = Shelf::with_fake_catalog().await;
    let product = scanned(&shelf, &black(1)).await;
    shelf.refresh().await;
    link(&shelf, product, "var-jade").await;
    (catalog, shelf, product)
}

/// A sync never replaces it, but for a color that became another. One that left the catalog is
/// remembered, and the tag's color isn't used instead.
#[tokio::test]
async fn a_link_by_hand_is_kept() {
    let mut said = String::new();
    for (what, files) in [
        ("the same", vec![]),
        ("renamed", {
            let mut export = export();
            export["filaments"][0]["name"] = json!("PLA Simple");
            export["variants"][1]["name"] = json!("Jade");
            vec![export_file(&export, "\"v2\"")]
        }),
        ("merged", vec![without_jade(&["var-white"])]),
        (
            "merged into two",
            vec![without_jade(&["var-white", "var-snow"])],
        ),
        ("gone", vec![without_jade(&[])]),
        (
            "gone and back",
            vec![without_jade(&[]), export_file(&export(), "\"v3\"")],
        ),
        ("still there, and also merged", {
            let mut export = export();
            let more = json!({"moved_from": ["var-jade"]});
            let white = variant("var-white", "White", "#FFFFFF", "id-fil-pla-basic", &more);
            export["variants"].as_array_mut().unwrap().push(white);
            vec![export_file(&export, "\"v2\"")]
        }),
    ] {
        let (catalog, shelf, product) = with_jade_by_hand().await;
        let before = shown(&shelf, product).await;

        for file in files {
            catalog.ofdb.serve(&[file]);
            shelf.refresh().await;
        }

        let after = shown(&shelf, product).await;
        for kept in ["how", "linked_by", "linked_at", "tag_link_exists"] {
            assert_eq!(after[kept], before[kept], "{what}: {kept}");
        }
        let mut told = after.as_object().unwrap().clone();
        told.retain(|name, _| !["linked_at", "linked_by", "how"].contains(&name.as_str()));
        let told = serde_json::to_string(&told).unwrap();
        said += &format!("{what}\n{}\n{told}\n\n", links(&shelf).await);
    }
    assert_snapshot!(said);
}

// --- Names -------------------------------------------------------------------------------------

/// The same examples as in the web app's tests (web/src/lib/product-names.test.ts), and for
/// `products/names.rs`.
#[tokio::test]
async fn a_product_with_its_default_name_is_renamed() {
    let (_catalog, shelf) = Shelf::with_fake_catalog().await;
    for (name, color) in [
        ("PLA Basic #FF5C8D", "FF5C8DFF"),
        ("PLA #FFFFFF", "FFFFFFFF"),
        ("PLA Basic #ff5c8d", "FF5C8DFE"),
        ("PLA Basic #Ff5C8d", "ff5c8dff"),
        ("My own name #FF5C8D", "FF5C8DFD"),
        ("Hot Pink PLA Basic", "FF5C8DFC"),
        ("PLA Basic #FF5C8E", "FF5C8DFB"),
        ("PLA Basic #FF5C8", "FF5C8DFA"),
        ("PLA Basic#FF5C8D", "FF5C8DF0"),
        ("PLA Basic #FF5C8DFF", "FF5C8DF1"),
        ("PLA Basic #FF5C8D (spare)", "FF5C8DF2"),
        ("#FF5C8D", "FF5C8DF3"),
    ] {
        shelf
            .server
            .sql(&format!(
                "INSERT INTO product (material_id, variant_id, filament_type, color_rgba,
                                      display_name, low_stock_threshold, provisional, created_at)
                 VALUES ('GFA00', 'A00-K0', 'PLA', '{color}', '{name}', 0, 0,
                         '2026-11-01 08:00:00.000000')"
            ))
            .await;
    }

    shelf.refresh().await;

    assert_snapshot!(links(&shelf).await);
}

/// A name of the catalog's that is too long for a product is cut.
#[tokio::test]
async fn a_long_name_is_cut() {
    let (catalog, shelf) = Shelf::with_fake_catalog().await;
    let mut export = export();
    export["variants"][0]["name"] = json!("é".repeat(98));
    catalog.ofdb.serve(&[export_file(&export, "\"e\"")]);
    let product = scanned(&shelf, &black(1)).await;

    shelf.refresh().await;

    let name = &shelf.product(product).await["product"]["display_name"];
    assert_eq!(name, &format!("{} P", "é".repeat(98)));
}

/// It loses its color and gets it back. A color that becomes another is no new link.
#[tokio::test]
async fn only_a_new_link_renames_a_product() {
    let (catalog, shelf) = Shelf::with_fake_catalog().await;
    shelf.refresh().await;
    let product = shelf.product_made("PLA #FFFFFF", "PLA", "FFFFFFFF").await;
    link(&shelf, product, "var-jade").await;
    let mut said = String::new();

    for (what, file) in [
        ("merged", without_jade(&["var-white"])),
        ("gone", without_jade(&[])),
        ("back", without_jade(&["var-white"])),
        ("gone again", without_jade(&[])),
        ("back again", without_jade(&["var-white"])),
    ] {
        catalog.ofdb.serve(&[file]);
        shelf.refresh().await;
        said += &format!("{what}: {}\n", links(&shelf).await);
        if what == "back" {
            let path = format!("{PRODUCTS}/{product}");
            done(shelf.patch(&path, json!({"display_name": "Mine"})).await);
        }
    }

    assert_snapshot!(said);
}

// --- A change of the stock ---------------------------------------------------------------------

/// A request for a catalog color holds the product that is linked to it, so a new link can cover
/// one that waits.
#[tokio::test]
async fn a_sync_lets_waiting_requests_hold_what_it_linked() {
    let (_catalog, shelf) = Shelf::with_fake_catalog().await;
    shelf.scan(&black(1), "received").await;
    shelf
        .server
        .sql(
            "INSERT INTO print_request (id, requester_id, title, notes, quantity, priority, status,
                                        created_at, updated_at)
             VALUES (1, 1, 'Lamp', '', 1, 'normal', 'waiting_on_filament',
                     '2026-11-01 08:00:00.000000', '2026-11-01 08:00:00.000000');
             INSERT INTO filament_choice (id, request_id, position, catalog_uuid, note, grams)
             VALUES (10, 1, 0, 'var-black', '', 300)",
        )
        .await;

    shelf.refresh().await;

    let tables = ["print_request", "request_history", "spool_hold"];
    assert_snapshot!(shelf.stored(&tables).await);
}
