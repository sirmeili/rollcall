//! What a scan does with the catalog: the product it fills in or links, and the possible
//! duplicates that Review then asks about.

mod support;

use insta::assert_snapshot;
use reqwest::Method;
use rollcall::decoder::SyntheticTag;
use serde_json::{Value, json};
use support::answer::{Answer, send};
use support::shelf::{PRODUCTS, REVIEW, Shelf, done, id_of, same_tag, told};

const HAND: &str = "/api/v1/shopping-list/hand-reasons";

/// A tag that BambuStudio's list has as this color, unlike the A00-K00 of an ordinary one.
fn listed(variant: &str) -> SyntheticTag {
    SyntheticTag {
        variant_id: variant.to_owned(),
        ..same_tag(1, "000000FF")
    }
}

/// Put a catalog color on the shopping list. Returns the ID of the product made for it.
async fn from_the_catalog(shelf: &Shelf, color: &str) -> i64 {
    let body = json!({"catalog_color": color, "spools": 2});
    done(shelf.post(HAND, body).await);
    let made = format!("SELECT id FROM product WHERE catalog_manual_uuid = '{color}'");
    shelf.server.count(&made).await
}

/// The products by ID: what the tag says, its catalog color, and what it is.
async fn products(shelf: &Shelf) -> String {
    let products = "SELECT group_concat(id || ': ' || display_name || ', '
                           || coalesce(material_id || '/' || variant_id, '-') || ' ' || color_rgba
                           || ', auto ' || coalesce(catalog_auto_uuid, '-')
                           || ', hand ' || coalesce(catalog_manual_uuid, '-')
                           || iif(provisional, ', provisional', '')
                           || iif(from_catalog, ', from the catalog', ''), char(10))
                    FROM product";
    shelf.server.value(products).await.unwrap()
}

// --- The link by tag ---------------------------------------------------------------------------

#[tokio::test]
async fn a_scan_links_a_new_product_to_its_catalog_color() {
    let shelf = Shelf::with_catalog().await;
    for (number, variant) in [
        (1, "A00-K0"),
        // Not listed.
        (2, "A00-K00"),
        // Listed with a code that no catalog color has.
        (3, "A00-Z9"),
        // Listed with two codes.
        (4, "A00-D0"),
        // A color with two article numbers has no code.
        (5, "A00-R0"),
    ] {
        let tag = SyntheticTag {
            variant_id: variant.to_owned(),
            ..same_tag(number, "000000FF")
        };
        shelf.scan(&tag, "received").await;
    }

    assert_snapshot!(products(&shelf).await);
}

/// A scan never replaces a link by hand, and a color has one product.
#[tokio::test]
async fn a_scan_leaves_a_color_that_is_linked_already() {
    let shelf = Shelf::with_catalog().await;
    let other = shelf.scan(&SyntheticTag::default(), "received").await;
    let path = format!("{PRODUCTS}/{}", other["product"]["id"]);
    done(shelf.patch(&path, json!({"catalog_color": "black"})).await);

    let scanned = shelf.scan(&listed("A00-K0"), "received").await;

    assert_ne!(scanned["product"]["id"], other["product"]["id"]);
    assert_snapshot!(products(&shelf).await);
}

/// The names that the AMS gave are told from the ones that people chose.
#[tokio::test]
async fn a_product_is_named_after_its_new_catalog_color() {
    let shelf = Shelf::with_catalog().await;
    let mut names = Vec::new();
    for (id, name) in [
        (1, "PLA Basic #010101"),
        (2, "pla #010101"),
        (3, "My black"),
        (4, "#010101"),
        (5, "PLA#010101"),
    ] {
        shelf
            .server
            .sql("DELETE FROM tag; DELETE FROM event; DELETE FROM spool; DELETE FROM product")
            .await;
        shelf
            .server
            .sql(&format!(
                "INSERT INTO product (id, material_id, filament_type, color_rgba, display_name,
                                      low_stock_threshold, provisional, from_ams, created_at)
                 VALUES ({id}, 'GFA00', 'PLA', '010101FF', '{name}', 0, 1, 1,
                         '2026-11-01 08:00:00.000000');
                 INSERT INTO spool (tray_uid, product_id, state, created_at)
                 VALUES ('01010101010101010101010101010101', {id}, 'open',
                         '2026-11-01 08:00:00.000000')"
            ))
            .await;
        let scanned = shelf.scan(&listed("A00-K0"), "opened").await;
        names.push(format!("{name}: {}", scanned["product"]["display_name"]));
    }

    assert_snapshot!(names.join("\n"));
}

// --- A product made for the shopping list ------------------------------------------------------

/// Its spool arrives: the scan fills it in, and it keeps its name, link and place on the list.
#[tokio::test]
async fn a_scan_fills_in_the_product_made_for_its_color() {
    let shelf = Shelf::with_catalog().await;
    let made = from_the_catalog(&shelf, "black").await;

    let lookup = shelf.scan(&listed("A00-K0"), "lookup").await;
    assert_eq!(lookup["product"]["id"], made);
    let before = products(&shelf).await;
    let scanned = shelf.scan(&listed("A00-K0"), "received").await;

    assert_eq!(scanned["product"]["id"], made);
    assert_snapshot!(format!("{before}\n->\n{}", products(&shelf).await));
}

#[tokio::test]
async fn a_scan_fills_in_no_other_product() {
    let shelf = Shelf::with_catalog().await;
    let jade = from_the_catalog(&shelf, "jade").await;
    // One made by hand, also when it is linked to the color.
    let by_hand = shelf.product_made("By hand", "PETG", "050505FF").await;
    let link = json!({"catalog_color": "black"});
    done(shelf.patch(&format!("{PRODUCTS}/{by_hand}"), link).await);

    let scanned = shelf.scan(&listed("A00-K0"), "received").await;

    let made = scanned["product"]["id"].as_i64().unwrap();
    assert!(made > jade.max(by_hand));
    assert_snapshot!(products(&shelf).await);
}

// --- Possible duplicates -----------------------------------------------------------------------

/// Near black, on a tag that BambuStudio's list doesn't have.
fn near_black(number: u8) -> SyntheticTag {
    same_tag(number, "050505FF")
}

async fn duplicates(shelf: &Shelf) -> Vec<(i64, i64, Vec<i64>)> {
    let shown = shelf.review("possible_duplicates").await;
    let ids = |duplicate: &Value| {
        let candidates = duplicate["candidates"].as_array().unwrap();
        (
            id_of(duplicate),
            id_of(&duplicate["product"]),
            candidates.iter().map(id_of).collect(),
        )
    };
    shown.iter().map(ids).collect()
}

fn path(id: i64, action: &str) -> String {
    format!("{REVIEW}/duplicates/{id}/{action}")
}

async fn same(shelf: &Shelf, id: i64, candidate: i64) -> Answer {
    let body = json!({"candidate_id": candidate});
    shelf.post(&path(id, "same-product"), body).await
}

#[tokio::test]
async fn a_scan_that_could_be_a_catalog_product_asks_in_review() {
    let shelf = Shelf::with_catalog().await;
    let black = from_the_catalog(&shelf, "black").await;

    shelf.scan(&near_black(1), "lookup").await;
    assert_eq!(duplicates(&shelf).await, []);
    let scanned = shelf.scan(&near_black(1), "received").await;
    let scanned = scanned["product"]["id"].as_i64().unwrap();

    assert_eq!(duplicates(&shelf).await, [(1, scanned, vec![black])]);
    let tables = ["possible_duplicate", "possible_duplicate_candidate"];
    assert_snapshot!(shelf.stored(&tables).await);
    // The product isn't new now.
    shelf.scan(&near_black(2), "received").await;
    assert_eq!(duplicates(&shelf).await.len(), 1);
}

/// Far from it in color, of another line, or with a catalog color of its own.
#[tokio::test]
async fn a_scan_that_is_something_else_does_not_ask() {
    let shelf = Shelf::with_catalog().await;
    for color in ["black", "cream", "jade"] {
        from_the_catalog(&shelf, color).await;
    }
    let white = SyntheticTag {
        color_rgba: "FFFFFFFF".to_owned(),
        ..listed("A00-K0")
    };
    // Of a material that BambuStudio's list doesn't have.
    let unknown = SyntheticTag {
        material_id: "GFX99".to_owned(),
        ..near_black(5)
    };

    for tag in [
        same_tag(2, "808080FF"),
        same_tag(3, "F3E0B8FF"),
        white,
        unknown,
    ] {
        shelf.scan(&tag, "received").await;
    }

    assert_eq!(duplicates(&shelf).await, []);
}

/// The setting on the Catalog page, or in .env, says how close is close.
#[tokio::test]
async fn how_close_a_color_must_be_is_a_setting() {
    use support::server::Server;
    let env = [("SIMILARITY_CUTOFF", "45")];
    let shelf = Shelf::on(Server::start_with(&env)).await;
    shelf.server.sql(include_str!("seeds/catalog.sql")).await;
    let black = from_the_catalog(&shelf, "black").await;
    let jade = from_the_catalog(&shelf, "jade").await;
    let set = async |cutoff: &str| {
        let values = json!({"values": {"similarity_cutoff": cutoff}});
        let set = shelf.by(
            &shelf.admin,
            Method::PUT,
            "/api/v1/settings/catalog",
            values,
        );
        done(set.await);
    };
    let mut found = Vec::new();

    shelf.scan(&same_tag(1, "808080FF"), "received").await;
    found.push(duplicates(&shelf).await[0].2.clone());
    for (number, cutoff, color) in [
        (2, "2.5", "060606FF"),
        (3, "2", "070707FF"),
        (4, "3.9", "090909FF"),
    ] {
        set(cutoff).await;
        shelf.scan(&same_tag(number, color), "received").await;
        found.push(duplicates(&shelf).await[0].2.clone());
    }

    assert_eq!(found[0], [black, jade]);
    assert_snapshot!(format!("{found:?} {}", duplicates(&shelf).await.len()));
}

/// The product on the shelf gets everything of the one on the list, which goes.
#[tokio::test]
async fn the_same_product_is_merged() {
    let shelf = Shelf::with_catalog().await;
    let black = from_the_catalog(&shelf, "black").await;
    let list = format!("/api/v1/shopping-list/items/{black}");
    let product = format!("{PRODUCTS}/{black}");
    done(
        shelf
            .patch(&product, json!({"low_stock_threshold": 3}))
            .await,
    );
    done(
        shelf
            .post(&format!("{list}/ordered"), json!({"spools": 3}))
            .await,
    );
    done(
        shelf
            .put(&format!("{list}/size"), json!({"size_g": 500}))
            .await,
    );
    done(shelf.post(&format!("{list}/dismiss"), json!({})).await);
    let suggest = json!({"product_id": black, "spools": 1});
    done(
        shelf
            .post("/api/v1/shopping-list/suggestions", suggest)
            .await,
    );
    done(
        shelf
            .post(HAND, json!({"product_id": black, "spools": 4}))
            .await,
    );
    let received = shelf.scan(&near_black(1), "received").await;
    shelf.scan(&near_black(2), "opened").await;
    // Also a candidate for this one, and then for nothing.
    shelf.scan(&same_tag(3, "0A0A0AFF"), "received").await;
    let scanned = received["product"]["id"].as_i64().unwrap();

    let merged = same(&shelf, 1, black).await;

    assert_eq!((merged.status, merged.text.as_str()), (204, ""));
    let tables = [
        "product",
        "spool",
        "possible_duplicate",
        "possible_duplicate_candidate",
        "shopping_list_item",
        "shopping_hand_reason",
        "shopping_suggestion",
        "shopping_history",
    ];
    assert_snapshot!(shelf.stored(&tables).await);
    // Two of the three on order have arrived, and undoing an arrival gives it back.
    assert_eq!(shelf.product(scanned).await["on_order"], 1);
    done(shelf.undo(&received["event_id"]).await);
    assert_eq!(shelf.product(scanned).await["on_order"], 2);
}

/// What the scanned product has of its own is kept where it says more.
#[tokio::test]
async fn a_merge_keeps_the_higher_of_what_both_have() {
    let shelf = Shelf::with_catalog().await;
    let black = from_the_catalog(&shelf, "black").await;
    let scanned = shelf.scan(&near_black(1), "received").await;
    let scanned = scanned["product"]["id"].as_i64().unwrap();
    for (id, threshold, size, spools) in [(black, 2, 500, 1), (scanned, 5, 250, 2)] {
        let list = format!("/api/v1/shopping-list/items/{id}");
        let product = format!("{PRODUCTS}/{id}");
        done(
            shelf
                .patch(&product, json!({"low_stock_threshold": threshold}))
                .await,
        );
        done(
            shelf
                .put(&format!("{list}/size"), json!({"size_g": size}))
                .await,
        );
        done(
            shelf
                .post(&format!("{list}/ordered"), json!({"spools": spools}))
                .await,
        );
        done(shelf.post(&format!("{list}/dismiss"), json!({})).await);
    }

    done(same(&shelf, 1, black).await);

    let tables = ["product", "spool", "shopping_list_item"];
    assert_snapshot!(shelf.stored(&tables).await);
}

#[tokio::test]
async fn a_possible_duplicate_is_kept_separate_and_brought_back() {
    let shelf = Shelf::with_catalog().await;
    from_the_catalog(&shelf, "black").await;
    shelf.scan(&near_black(1), "received").await;
    let token = shelf.server.machine_token("editor").await;
    let decided = "SELECT state || ' ' || coalesce(decided_by, '-') || ' '
                          || coalesce(decided_by_token_id, '-') || ' '
                          || (decided_at IS NOT NULL) FROM possible_duplicate";
    let mut said = String::new();

    for (who, action) in [
        ("editor", "keep-separate"),
        ("token", "keep-separate"),
        ("editor", "restore"),
        ("editor", "restore"),
        ("token", "keep-separate"),
    ] {
        let path = path(1, action);
        let answer = if who == "token" {
            let request = shelf.server.request(Method::POST, &path);
            send(request.bearer_auth(&token)).await
        } else {
            shelf.post(&path, json!({})).await
        };
        said += &told(format!("{who} {action}"), &answer);
        let row = shelf.server.value(decided).await.unwrap();
        let open = duplicates(&shelf).await.len();
        said += &format!("{row}, {open} in Review\n\n");
    }

    assert_snapshot!(said);
}

#[tokio::test]
async fn a_decision_that_can_t_be_made_is_refused() {
    let shelf = Shelf::with_catalog().await;
    let black = from_the_catalog(&shelf, "black").await;
    let scanned = shelf.scan(&near_black(1), "received").await;
    let scanned = scanned["product"]["id"].as_i64().unwrap();
    let mut said = String::new();

    said += &told("itself", &same(&shelf, 1, scanned).await);
    for body in [json!({}), json!({"candidate_id": "x", "why": 1}), json!([])] {
        let answer = shelf.post(&path(99, "same-product"), body.clone()).await;
        said += &told(&body, &answer);
    }
    let added = shelf.spool_added(black).await;
    said += &told("with spools", &same(&shelf, 1, black).await);
    shelf
        .server
        .sql(&format!(
            "DELETE FROM event WHERE spool_id = {added}; DELETE FROM spool WHERE id = {added}"
        ))
        .await;
    let as_text = json!({"candidate_id": black.to_string()});
    done(shelf.post(&path(1, "same-product"), as_text).await);
    said += &told("again", &same(&shelf, 1, black).await);
    for action in ["keep-separate", "restore"] {
        for id in ["1", "99", "x"] {
            let path = format!("{REVIEW}/duplicates/{id}/{action}");
            said += &told(&path, &shelf.post(&path, json!({})).await);
        }
    }
    said += &told("unknown", &same(&shelf, 99, black).await);

    assert_snapshot!(said);
}

/// A merge by a token, of a product whose color the token's own link has.
#[tokio::test]
async fn a_merge_records_which_token_made_it() {
    let shelf = Shelf::with_catalog().await;
    let token = shelf.server.machine_token("editor").await;
    let by_token = async |path: &str, body: Value| {
        let request = shelf.server.request(Method::POST, path);
        done(send(request.bearer_auth(&token).json(&body)).await)
    };
    by_token(HAND, json!({"catalog_color": "black", "spools": 1})).await;
    shelf.scan(&near_black(1), "received").await;

    by_token(&path(1, "same-product"), json!({"candidate_id": 1})).await;

    let tables = ["product", "possible_duplicate", "shopping_history"];
    assert_snapshot!(shelf.stored(&tables).await);
}
