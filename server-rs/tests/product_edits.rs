//! `POST /products` and `PATCH /products/{id}`, also the link to a catalog color by hand.

mod support;

use insta::assert_snapshot;
use reqwest::Method;
use rollcall::decoder::SyntheticTag;
use serde_json::{Value, json};
use support::answer::send;
use support::shelf::{PRODUCTS, Shelf, done, same_tag, told};

const PATH: &str = "/api/v1/products/1";

/// The body of a product that is right, with these fields added or replaced.
fn product(fields: &Value) -> Value {
    let mut body = json!({
        "display_name": "Black TPU", "filament_type": "TPU", "color_rgba": "0a0b0cff",
    });
    let fields = fields.as_object().unwrap().clone();
    body.as_object_mut().unwrap().extend(fields);
    body
}

#[tokio::test]
async fn a_product_made_by_hand_waits_for_its_tag() {
    let shelf = Shelf::new().await;
    let mut said = String::new();

    for fields in [
        json!({}),
        json!({"display_name": "  Trimmed ", "filament_type": " PLA  "}),
        json!({"low_stock_threshold": 1000, "nearly_out_pct": 100, "almost_gone_pct": 99}),
        json!({"low_stock_threshold": "2", "nearly_out_pct": 0.0, "almost_gone_pct": 0}),
        json!({"nearly_out_pct": 6}),
    ] {
        let answer = shelf.post(PRODUCTS, product(&fields)).await;
        said += &told(&fields, &answer);
    }

    assert_snapshot!(said);
    assert_snapshot!(shelf.stored(&["product"]).await);
}

#[tokio::test]
async fn what_is_wrong_with_a_new_product_is_told() {
    let shelf = Shelf::new().await;
    let mut said = String::new();

    for fields in [
        json!({"display_name": "  "}),
        json!({"display_name": "x".repeat(101), "filament_type": "x".repeat(33)}),
        json!({"display_name": null, "filament_type": "", "color_rgba": null}),
        json!({"color_rgba": "000000"}),
        json!({"color_rgba": "GG0000FF"}),
        json!({"color_rgba": " 000000FF"}),
        json!({"low_stock_threshold": -1, "nearly_out_pct": 101, "almost_gone_pct": -1}),
        json!({"low_stock_threshold": 1001, "nearly_out_pct": 5.5, "almost_gone_pct": "x"}),
        json!({"low_stock_threshold": null, "nearly_out_pct": true}),
        json!({"provisional": false}),
        json!({"default_price_minor": 5}),
        // Against each other.
        json!({"nearly_out_pct": 5}),
        json!({"nearly_out_pct": 0}),
        json!({"nearly_out_pct": 20, "almost_gone_pct": 21}),
        json!({"nearly_out_pct": 20, "almost_gone_pct": 20}),
    ] {
        let answer = shelf.post(PRODUCTS, product(&fields)).await;
        said += &told(&fields, &answer);
    }
    said += &told("nothing", &shelf.post(PRODUCTS, json!({})).await);

    assert_snapshot!(said);
    assert_eq!(shelf.server.count("SELECT count(*) FROM product").await, 0);
}

#[tokio::test]
async fn only_what_is_sent_of_a_product_changes() {
    let shelf = Shelf::new().await;
    done(shelf.post(PRODUCTS, product(&json!({}))).await);
    let mut said = String::new();

    for body in [
        json!({"display_name": " Matte Black ", "low_stock_threshold": 3}),
        json!({}),
        json!({"default_price_minor": 1999}),
        json!({"nearly_out_pct": 30, "almost_gone_pct": 29}),
        json!({"almost_gone_pct": 0, "nearly_out_pct": 0}),
        json!({"nearly_out_pct": 10}),
        json!({"almost_gone_pct": 9}),
        json!({"default_price_minor": 0}),
        json!({"default_price_minor": null}),
        // Refused, and nothing of it is kept.
        json!({"display_name": "Other", "nearly_out_pct": 9}),
        json!({"display_name": "Other", "almost_gone_pct": 10}),
        json!({"display_name": null}),
        json!({"display_name": "Other", "low_stock_threshold": null}),
        json!({"display_name": "Other", "nearly_out_pct": null}),
        json!({"almost_gone_pct": null}),
        json!({"display_name": " ", "low_stock_threshold": 1001, "nearly_out_pct": -1,
               "almost_gone_pct": 101, "default_price_minor": 1.0, "catalog_color": ""}),
        json!({"default_price_minor": 10_000_001, "catalog_color": "x".repeat(37)}),
        json!({"color_rgba": "FFFFFFFF"}),
    ] {
        said += &told(&body, &shelf.patch(PATH, body.clone()).await);
    }
    for path in ["/api/v1/products/99", "/api/v1/products/x"] {
        said += &told(path, &shelf.patch(path, json!({})).await);
    }

    assert_snapshot!(said);
    assert_snapshot!(shelf.stored(&["product"]).await);
}

// --- The link to a catalog color ---------------------------------------------------------------

#[tokio::test]
async fn a_product_is_linked_to_a_catalog_color_by_hand() {
    let shelf = Shelf::with_catalog().await;
    let listed = SyntheticTag {
        variant_id: "A00-K0".to_owned(),
        ..same_tag(1, "000000FF")
    };
    shelf.scan(&listed, "received").await;
    shelf.product_made("White", "PLA", "FFFFFFFF").await;
    let other = "/api/v1/products/2";
    let mut said = String::new();

    for (path, body) in [
        // The tag has linked it to Black, and a link by hand wins.
        (PATH, json!({"catalog_color": "red", "display_name": "Red"})),
        (PATH, json!({"catalog_color": "red"})),
        // Black is free now.
        (other, json!({"catalog_color": "black"})),
        // The link by tag can't have it back, and both are linked to it.
        (PATH, json!({"catalog_color": null})),
        (PATH, json!({"catalog_color": "black"})),
        (other, json!({"catalog_color": "jade"})),
        (
            PATH,
            json!({"catalog_color": "jade", "display_name": "Other"}),
        ),
        (PATH, json!({"catalog_color": "nothing"})),
        // Not a color of the catalog now, but what one was.
        (PATH, json!({"catalog_color": "old-black"})),
        (other, json!({"catalog_color": null})),
        (other, json!({"catalog_color": null})),
    ] {
        let answer = shelf.patch(path, body.clone()).await;
        said += &told(format!("{path} {body}"), &answer);
        let links = "SELECT group_concat(id || ': ' || coalesce(catalog_auto_uuid, '-') || ' '
                            || coalesce(catalog_manual_uuid, '-') || ' '
                            || coalesce(catalog_manual_line, '-') || ' '
                            || coalesce(catalog_manual_name, '-') || ' '
                            || coalesce(catalog_manual_by, '-') || ' '
                            || (catalog_manual_at IS NOT NULL), ', ') FROM product";
        said += &format!("{}\n\n", shelf.server.value(links).await.unwrap());
    }

    assert_snapshot!(said);
}

#[tokio::test]
async fn a_link_by_hand_records_which_token_made_it() {
    let shelf = Shelf::with_catalog().await;
    shelf.product_made("Black", "PLA", "000000FF").await;
    let token = shelf.server.machine_token("editor").await;

    let request = shelf.server.request(Method::PATCH, PATH);
    let link = json!({"catalog_color": "black"});
    let answer = send(request.bearer_auth(token).json(&link)).await;

    assert_eq!(answer.status, 200, "{}", answer.text);
    assert_snapshot!(shelf.stored(&["product"]).await);
}

/// A color that OpenFilamentDB dropped has no link, and the product keeps what it was called.
#[tokio::test]
async fn a_product_whose_color_the_catalog_dropped_is_not_linked() {
    let shelf = Shelf::with_catalog().await;
    shelf.product_made("Black", "PLA", "000000FF").await;
    shelf.product_made("Other", "PLA", "000000FF").await;
    done(shelf.patch(PATH, json!({"catalog_color": "jade"})).await);
    let dropped = "DELETE FROM catalog_size WHERE variant_uuid = 'jade';
                   DELETE FROM catalog_variant WHERE uuid = 'jade'";
    shelf.server.sql(dropped).await;

    let renamed = shelf.patch(PATH, json!({"display_name": "Kept"})).await;
    let gone = shelf
        .patch("/api/v1/products/2", json!({"catalog_color": "jade"}))
        .await;

    assert_snapshot!(told("rename", &renamed) + &told("link", &gone));
}
