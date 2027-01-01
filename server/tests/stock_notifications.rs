//! Low stock, Nearly out and Almost gone, told by email and on the phone. The server looks in the
//! database every 5 seconds (ADR-0009), so these tests change the database and wait. When what
//! is told depends on time passing, the tests are in stock_watch.rs.

mod support;

use std::time::Duration;

use serde_json::json;
use support::fake_mail::FakeMail;
use support::fake_push::FakePush;
use support::phones::WebPushPhone;
use support::server::Server;

const FOOTER: &str = "You can change these on your Account page.";

/// Longer than one look at the database: the first only learns where things stand.
async fn the_first_poll() {
    tokio::time::sleep(Duration::from_secs(6)).await;
}

struct Told {
    server: Server,
    mail: FakeMail,
    push: FakePush,
    phone: WebPushPhone,
}

/// A server that emails, and Sam, a viewer with an address, who chose these by email. His phone
/// gets what phones get by default.
async fn sam_chose(kinds: &[&str]) -> Told {
    let mail = FakeMail::start();
    let push = FakePush::start();
    let mut settings = mail.settings();
    settings.extend(push.settings());
    settings.push(("PUBLIC_URL", "https://rollcall.example.com"));
    let server = Server::start_with(&settings);
    server.session("viewer").await;
    server
        .sql("UPDATE user SET email = 'sam@example.com' WHERE username = 'viewer'")
        .await;
    for kind in kinds {
        server
            .sql(&format!(
                r#"INSERT INTO notification_choice (user_id, kind, channel, "on")
                   SELECT id, '{kind}', 'email', 1 FROM user WHERE username = 'viewer'"#
            ))
            .await;
    }
    let phone = WebPushPhone::new("pixel", &push);
    phone.register(&server, "viewer").await;
    Told {
        server,
        mail,
        push,
        phone,
    }
}

#[tokio::test]
async fn a_product_that_goes_low_is_told() {
    let told = sam_chose(&["low_stock"]).await;
    told.server
        .sql(
            "INSERT INTO product (id, filament_type, color_rgba, display_name, low_stock_threshold,
                                  provisional, created_at)
             VALUES (7, 'PLA', '000000FF', 'Black PLA Basic', 0, 0, '2026-10-01 08:00:00');
             INSERT INTO spool (product_id, state, created_at) VALUES
                 (7, 'sealed', '2026-10-01 08:00:00'), (7, 'sealed', '2026-10-01 08:00:00');
             INSERT INTO shopping_list_item (product_id, on_order) VALUES (7, 1)",
        )
        .await;
    the_first_poll().await;

    told.server
        .sql("UPDATE product SET low_stock_threshold = 2 WHERE id = 7")
        .await;

    let [email] = told.mail.wait_for().await;
    assert_eq!(email.to, ["sam@example.com"]);
    assert_eq!(email.subject(), "Low stock: Black PLA Basic");
    let link = "https://rollcall.example.com/?q=Black%20PLA%20Basic";
    assert_eq!(
        email.text().replace('\r', ""),
        format!(
            "Black PLA Basic is low: 2 Sealed spools left. 1 spool is on order but isn't in \
             stock yet.\n\nOpen Inventory: {link}\n\n{FOOTER}\n"
        )
    );
    assert!(
        email
            .html()
            .contains(&format!(r#"<a href="{link}">Open Inventory</a>"#)),
        "{}",
        email.html()
    );
    let [message] = told.push.wait_for().await;
    assert_eq!(
        told.phone.decrypt(&message),
        json!({
            "kind": "low_stock",
            "title": "Low stock: Black PLA Basic",
            "text": "Black PLA Basic is low: 2 Sealed spools left. 1 spool is on order but isn't \
                     in stock yet.",
            "path": "/?q=Black%20PLA%20Basic",
        })
    );
    // Once only, while it stays low.
    tokio::time::sleep(Duration::from_secs(6)).await;
    assert_eq!(told.mail.emails().len(), 1);
    assert_eq!(told.push.messages().len(), 1);
}

#[tokio::test]
async fn a_spool_in_an_ams_that_runs_low_is_told_nearly_out_then_almost_gone() {
    let told = sam_chose(&["nearly_out", "almost_gone"]).await;
    told.server
        .sql(
            "INSERT INTO printer (id, name, serial, host) VALUES (3, 'P1S', '01P00A000000003', 'h');
             INSERT INTO product (id, filament_type, color_rgba, display_name, low_stock_threshold,
                                  provisional, created_at, nearly_out_pct, almost_gone_pct)
             VALUES (7, 'PLA', '000000FF', 'Black PLA Basic', 0, 0, '2026-10-01 08:00:00', 15, 5);
             INSERT INTO spool (id, tray_uid, product_id, state, remaining_pct, created_at)
             VALUES (4, 'A1B2C3D4E5F60718293A4B5C6D7E8F90', 7, 'open', 60, '2026-10-01 08:00:00');
             INSERT INTO printer_slot (printer_id, ams_index, tray_index, spool_id, remaining_pct,
                                       updated_at)
             VALUES (3, 0, 1, 4, 60, '2026-10-01 08:00:00')",
        )
        .await;
    the_first_poll().await;

    told.server
        .sql("UPDATE spool SET remaining_pct = 15 WHERE id = 4")
        .await;

    let [email] = told.mail.wait_for().await;
    assert_eq!(email.to, ["sam@example.com"]);
    assert_eq!(
        email.subject(),
        "Nearly out: Black PLA Basic in AMS 1, slot 2 on P1S"
    );
    let link = "https://rollcall.example.com/spools/4";
    assert_eq!(
        email.text().replace('\r', ""),
        format!(
            "Black PLA Basic in AMS 1, slot 2 on P1S has about 15% left.\n\n\
             Open the spool: {link}\n\n{FOOTER}\n"
        )
    );
    assert!(
        email
            .html()
            .contains(&format!(r#"<a href="{link}">Open the spool</a>"#)),
        "{}",
        email.html()
    );
    let [nearly_out] = told.push.wait_for().await;
    assert_eq!(
        told.phone.decrypt(&nearly_out),
        json!({
            "kind": "nearly_out",
            "title": "Nearly out: Black PLA Basic in AMS 1, slot 2 on P1S",
            "text": "Black PLA Basic in AMS 1, slot 2 on P1S has about 15% left.",
            "path": "/spools/4",
        })
    );
    let when = "SELECT nearly_out_notified_at IS NOT NULL AND almost_gone_notified_at IS NULL
                FROM spool WHERE id = 4";
    assert_eq!(told.server.value(when).await.as_deref(), Some("1"));

    told.server
        .sql("UPDATE spool SET remaining_pct = 5 WHERE id = 4")
        .await;

    let [_, email] = told.mail.wait_for().await;
    assert_eq!(
        email.subject(),
        "Almost gone: Black PLA Basic in AMS 1, slot 2 on P1S"
    );
    assert_eq!(
        email.text().replace('\r', ""),
        format!(
            "Black PLA Basic in AMS 1, slot 2 on P1S has about 5% left and will soon run out.\
             \n\nOpen the spool: {link}\n\n{FOOTER}\n"
        )
    );
    let [_, almost_gone] = told.push.wait_for().await;
    assert_eq!(
        told.phone.decrypt(&almost_gone),
        json!({
            "kind": "almost_gone",
            "title": "Almost gone: Black PLA Basic in AMS 1, slot 2 on P1S",
            "text": "Black PLA Basic in AMS 1, slot 2 on P1S has about 5% left and will soon \
                     run out.",
            "path": "/spools/4",
        })
    );
    // Both levels are quiet about it now, for 24 hours.
    let when = "SELECT almost_gone_notified_at = nearly_out_notified_at FROM spool WHERE id = 4";
    assert_eq!(told.server.value(when).await.as_deref(), Some("1"));
}
