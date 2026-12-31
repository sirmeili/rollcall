//! Low stock, Nearly out and Almost gone (ADR-0009): who is told, and when. The database poll runs
//! in the test's own process, one step at a time, with a clock that the test moves. Another poll
//! on the same database is the poll after a restart. How the emails and phone notifications look
//! is in stock_notifications.rs, with the server's own poll.
//!
//! Each "nothing more" is checked with a last email or phone notification that the test sends
//! itself: they are sent in turn, so whatever the poll sent arrives before it.

mod support;

use std::sync::{Arc, Mutex};

use rollcall::mail::Email;
use rollcall::poll::DatabasePoll;
use rollcall::push::{PhoneNotification, Push};
use rstest::rstest;
use serde_json::Value;
use support::callers::new_user;
use support::fake_mail::FakeMail;
use support::fake_push::FakePush;
use support::in_process::InProcess;
use support::phones::WebPushPhone;
use support::waiting::wait_until;
use time::Duration;

const FOOTER: &str = "You can change these on your Account page.";
const MARKER: &str = "marker@example.com";
const BLACK: i64 = 4;
const WHITE: i64 = 5;
const DAY: Duration = Duration::hours(24);
const ALMOST_GONE: &str = "Almost gone: Black PLA Basic in AMS 1, slot 1 on P1S";
const NEARLY_OUT: &str = "Nearly out: Black PLA Basic in AMS 1, slot 1 on P1S";

/// What arrived at the mail server.
#[derive(Debug, PartialEq)]
struct Sent {
    to: String,
    subject: String,
    text: String,
    html: String,
}

struct Watch {
    app: InProcess,
    mail: FakeMail,
    push: FakePush,
    poll: Arc<DatabasePoll>,
    /// How many emails and phone notifications have been looked at.
    seen: Mutex<(usize, usize)>,
    /// When the AMS last reported, so the slot reported last is the newest.
    reports: Mutex<i64>,
}

impl Watch {
    /// A server that emails, with links to the public URL, if it has one.
    async fn start(public_url: &str) -> Self {
        let mail = FakeMail::start();
        let push = FakePush::start();
        let mut settings = mail.settings();
        settings.extend(push.settings());
        if !public_url.is_empty() {
            settings.push(("PUBLIC_URL", public_url));
        }
        let app = InProcess::start_with(&settings).await;
        app.sql(
            "INSERT INTO printer (id, name, serial, host) VALUES
                 (1, 'P1S', '01P00A000000001', 'h'), (2, 'X1C', '00M00A000000002', 'h')",
        )
        .await;
        Self {
            poll: app.database_poll(),
            app,
            mail,
            push,
            seen: Mutex::default(),
            reports: Mutex::new(0),
        }
    }

    async fn new() -> Self {
        Self::start("https://rollcall.example.com").await
    }

    /// One poll, as the server makes every 5 seconds.
    async fn step(&self) {
        self.poll.step().await;
    }

    /// The server is started again: a new poll.
    fn restart(&mut self) {
        self.poll = self.app.database_poll();
    }

    /// A user with an address, who chose `kinds` by email.
    async fn person(&self, name: &str, role: &str, kinds: &[&str]) {
        self.app.sql(&new_user(name, role)).await;
        self.app
            .sql(&format!(
                "UPDATE user SET email = '{name}@example.com' WHERE username = '{name}'"
            ))
            .await;
        self.choose(name, kinds, true).await;
    }

    async fn choose(&self, name: &str, kinds: &[&str], on: bool) {
        for kind in kinds {
            self.app
                .sql(&format!(
                    r#"INSERT INTO notification_choice (user_id, kind, channel, "on")
                       SELECT id, '{kind}', 'email', {on} FROM user WHERE username = '{name}'"#,
                    on = i32::from(on)
                ))
                .await;
        }
    }

    /// A product with `sealed` Sealed spools and a low stock threshold.
    async fn product(&self, id: i64, name: &str, sealed: usize, threshold: i64) {
        self.app
            .sql(&format!(
                "INSERT INTO product (id, filament_type, color_rgba, display_name,
                                      low_stock_threshold, provisional, created_at,
                                      nearly_out_pct, almost_gone_pct)
                 VALUES ({id}, 'PLA', '000000FF', '{name}', {threshold}, 0,
                         '2026-10-01 08:00:00', 15, 5)"
            ))
            .await;
        self.sealed(id, sealed).await;
    }

    async fn sealed(&self, product: i64, count: usize) {
        for _ in 0..count {
            self.app
                .sql(&format!(
                    "INSERT INTO spool (product_id, state, created_at)
                     VALUES ({product}, 'sealed', '2026-10-01 08:00:00')"
                ))
                .await;
        }
    }

    async fn threshold(&self, product: i64, threshold: i64) {
        self.app
            .sql(&format!(
                "UPDATE product SET low_stock_threshold = {threshold} WHERE id = {product}"
            ))
            .await;
    }

    /// Open one of the product's Sealed spools.
    async fn open_one(&self, product: i64) {
        self.app
            .sql(&format!(
                "UPDATE spool SET state = 'open' WHERE id = (
                     SELECT min(id) FROM spool WHERE product_id = {product} AND state = 'sealed')"
            ))
            .await;
    }

    /// The products of the two spools that go in the AMS: Black PLA Basic (7) with spool 4, and
    /// White PLA Basic (8) with spool 5, both Open.
    async fn ams_spools(&self) {
        self.product(7, "Black PLA Basic", 0, 0).await;
        self.product(8, "White PLA Basic", 0, 0).await;
        self.app
            .sql(
                "INSERT INTO spool (id, product_id, state, created_at) VALUES
                     (4, 7, 'open', '2026-10-01 08:00:00'), (5, 8, 'open', '2026-10-01 08:00:00')",
            )
            .await;
    }

    /// A printer's first AMS reports the spool in slot `slot` (0-based) at `pct` remaining.
    async fn ams(&self, spool: i64, slot: i64, pct: i64, printer: i64) {
        let at = self.next_report();
        self.app
            .sql(&format!(
                "UPDATE spool SET remaining_pct = {pct} WHERE id = {spool};
                 UPDATE printer_slot SET spool_id = NULL WHERE spool_id = {spool};
                 INSERT INTO printer_slot (printer_id, ams_index, tray_index, spool_id,
                                           remaining_pct, updated_at)
                 VALUES ({printer}, 0, {slot}, {spool}, {pct}, '{at}')
                 ON CONFLICT (printer_id, ams_index, tray_index) DO UPDATE
                     SET spool_id = excluded.spool_id, remaining_pct = excluded.remaining_pct,
                         updated_at = excluded.updated_at"
            ))
            .await;
    }

    /// The slot is empty: the spool keeps its remaining %.
    async fn taken_out(&self, slot: i64, printer: i64) {
        let at = self.next_report();
        self.app
            .sql(&format!(
                "UPDATE printer_slot SET spool_id = NULL, remaining_pct = NULL, updated_at = '{at}'
                 WHERE printer_id = {printer} AND ams_index = 0 AND tray_index = {slot}"
            ))
            .await;
    }

    fn next_report(&self) -> String {
        let mut reports = self.reports.lock().unwrap();
        *reports += 1;
        format!("2026-11-01 09:00:{:02}.000000", *reports)
    }

    async fn product_pct(&self, column: &str, pct: i64) {
        self.app
            .sql(&format!("UPDATE product SET {column} = {pct} WHERE id = 7"))
            .await;
    }

    fn pass(&self, time: Duration) {
        self.app.clock.pass(time);
    }

    /// The emails sent since the last look.
    async fn sent(&self) -> Vec<Sent> {
        self.app.mail.send_later([Email {
            to: MARKER.to_owned(),
            subject: "Marker".to_owned(),
            text: "Marker\n".to_owned(),
            html: "<p>Marker</p>".to_owned(),
            images: Vec::new(),
        }]);
        let from = self.seen.lock().unwrap().0;
        let arrived = || {
            let emails = self.mail.emails();
            emails.iter().skip(from).any(|email| email.to == [MARKER])
        };
        wait_until("the last email", arrived).await;
        let emails = self.mail.emails();
        let new: Vec<Sent> = emails[from..]
            .iter()
            .take_while(|email| email.to != [MARKER])
            .map(|email| Sent {
                to: email.to.join(", "),
                subject: email.subject(),
                text: email.text().replace('\r', ""),
                html: email.html(),
            })
            .collect();
        self.seen.lock().unwrap().0 = from + new.len() + 1;
        new
    }

    async fn subjects(&self) -> Vec<String> {
        let sent = self.sent().await;
        sent.into_iter().map(|email| email.subject).collect()
    }

    /// The first poll: it only learns where things stand.
    async fn started(&self) {
        self.step().await;
        assert_eq!(self.sent().await, []);
    }

    /// What the phone was sent since the last look.
    async fn pushed(&self, phone: &WebPushPhone) -> Vec<Value> {
        let marker = PhoneNotification {
            kind: "marker".to_owned(),
            title: "Marker".to_owned(),
            text: String::new(),
            path: "/".to_owned(),
            photo: None,
        };
        self.app.push.send_later([Push {
            phone: "pixel".to_owned(),
            payload: marker.payload(),
        }]);
        let from = self.seen.lock().unwrap().1;
        let decrypted = || -> Vec<Value> {
            let messages = self.push.messages();
            messages[from..]
                .iter()
                .map(|message| phone.decrypt(message))
                .collect()
        };
        wait_until("the last phone notification", || {
            self.push.messages().len() > from
                && decrypted()
                    .iter()
                    .any(|payload| payload["kind"] == "marker")
        })
        .await;
        let new: Vec<Value> = decrypted()
            .into_iter()
            .take_while(|payload| payload["kind"] != "marker")
            .collect();
        self.seen.lock().unwrap().1 = from + new.len() + 1;
        new
    }

    /// Vera, a viewer whose phone gets what phones get by default.
    async fn veras_phone(&self) -> WebPushPhone {
        self.app.sql(&new_user("vera", "viewer")).await;
        let phone = WebPushPhone::new("pixel", &self.push);
        self.app.sql(&phone.registration("vera")).await;
        phone
    }
}

// --- Low stock ---------------------------------------------------------------------------------

#[tokio::test]
async fn one_email_when_a_raised_threshold_makes_a_product_low() {
    let watch = Watch::new().await;
    watch.person("sam", "viewer", &["low_stock"]).await;
    watch.product(7, "Black PLA Basic", 2, 0).await;
    watch.started().await;

    watch.threshold(7, 2).await;
    watch.step().await;

    let link = "https://rollcall.example.com/?q=Black%20PLA%20Basic";
    let [email] = <[Sent; 1]>::try_from(watch.sent().await).unwrap();
    assert_eq!(
        (email.to.as_str(), email.subject.as_str()),
        ("sam@example.com", "Low stock: Black PLA Basic")
    );
    assert_eq!(
        email.text,
        format!(
            "Black PLA Basic is low: 2 Sealed spools left.\n\nOpen Inventory: {link}\n\n\
             {FOOTER}\n"
        )
    );
    let anchor = format!(r#"<a href="{link}">Open Inventory</a>"#);
    assert!(email.html.contains(&anchor), "{}", email.html);
}

#[tokio::test]
async fn once_for_each_change_into_low_stock() {
    let watch = Watch::new().await;
    watch.person("sam", "viewer", &["low_stock"]).await;
    watch.product(7, "Black PLA Basic", 3, 1).await;
    watch.started().await;

    watch.open_one(7).await;
    watch.step().await;
    // 2 Sealed left: not low yet.
    assert_eq!(watch.sent().await, []);

    watch.open_one(7).await;
    watch.step().await;
    let [email] = <[Sent; 1]>::try_from(watch.sent().await).unwrap();
    assert!(
        email
            .text
            .starts_with("Black PLA Basic is low: 1 Sealed spool left."),
        "{}",
        email.text
    );

    watch.open_one(7).await;
    watch.step().await;
    // Still low: not again.
    assert_eq!(watch.sent().await, []);

    watch.sealed(7, 2).await;
    watch.step().await;
    // No longer low.
    assert_eq!(watch.sent().await, []);
    watch.threshold(7, 2).await;
    watch.step().await;
    assert_eq!(watch.subjects().await, ["Low stock: Black PLA Basic"]);
}

#[rstest]
#[case::none(0, "Black PLA Basic is low: 1 Sealed spool left.")]
#[case::one(
    1,
    "Black PLA Basic is low: 1 Sealed spool left. 1 spool is on order but isn't in stock yet."
)]
#[case::two(
    2,
    "Black PLA Basic is low: 1 Sealed spool left. 2 spools are on order but aren't in stock yet."
)]
#[tokio::test]
async fn the_email_and_the_phone_say_how_many_spools_are_on_order(
    #[case] on_order: i64,
    #[case] sentence: &str,
) {
    let watch = Watch::start("").await;
    watch.person("sam", "viewer", &["low_stock"]).await;
    let phone = watch.veras_phone().await;
    watch.product(7, "Black PLA Basic", 1, 0).await;
    if on_order > 0 {
        watch
            .app
            .sql(&format!(
                "INSERT INTO shopping_list_item (product_id, on_order) VALUES (7, {on_order})"
            ))
            .await;
    }
    watch.started().await;
    assert_eq!(watch.pushed(&phone).await, Vec::<Value>::new());

    watch.threshold(7, 1).await;
    watch.step().await;

    // Sent however much is on order, even when it covers the need; the subject is unchanged.
    let [email] = <[Sent; 1]>::try_from(watch.sent().await).unwrap();
    assert_eq!(email.subject, "Low stock: Black PLA Basic");
    assert_eq!(email.text, format!("{sentence}\n\n{FOOTER}\n"));
    let [push] = <[Value; 1]>::try_from(watch.pushed(&phone).await).unwrap();
    assert_eq!(push["kind"], "low_stock");
    assert_eq!(push["title"], "Low stock: Black PLA Basic");
    assert_eq!(push["text"], sentence);
    assert_eq!(push["path"], "/?q=Black%20PLA%20Basic");
}

#[rstest]
#[case::none(0, "0 Sealed spools")]
#[case::one(1, "1 Sealed spool")]
#[case::two(2, "2 Sealed spools")]
#[tokio::test]
async fn the_sealed_spools_left_read_as_one_or_many(#[case] sealed: usize, #[case] left: &str) {
    let watch = Watch::start("").await;
    watch.person("sam", "viewer", &["low_stock"]).await;
    watch.product(7, "Black PLA Basic", sealed, 0).await;
    watch.started().await;

    watch.threshold(7, 2).await;
    watch.step().await;

    let [email] = <[Sent; 1]>::try_from(watch.sent().await).unwrap();
    assert_eq!(
        email.text,
        format!("Black PLA Basic is low: {left} left.\n\n{FOOTER}\n")
    );
}

#[tokio::test]
async fn nothing_when_a_threshold_is_lowered_or_turned_off() {
    let watch = Watch::new().await;
    watch.person("sam", "viewer", &["low_stock"]).await;
    watch.started().await;
    watch.product(7, "Black PLA Basic", 1, 3).await;
    watch.product(8, "White PLA Basic", 1, 3).await;
    watch.step().await;
    // Both went low after the server started.
    assert_eq!(watch.sent().await.len(), 2);

    watch.threshold(7, 0).await;
    watch.threshold(8, 1).await;
    watch.step().await;
    watch.threshold(8, 0).await;
    watch.step().await;

    assert_eq!(watch.sent().await, []);
}

#[tokio::test]
async fn no_low_stock_on_the_first_poll_after_a_restart() {
    let mut watch = Watch::new().await;
    watch.person("sam", "viewer", &["low_stock"]).await;
    watch.product(7, "Black PLA Basic", 2, 0).await;
    watch.started().await;
    // It goes low while the server is down: nobody is told.
    watch.threshold(7, 2).await;

    watch.restart();
    watch.step().await;
    watch.step().await;

    assert_eq!(watch.sent().await, []);
}

#[tokio::test]
async fn each_product_and_each_person_gets_their_own_email() {
    let watch = Watch::new().await;
    for (name, role) in [("sam", "viewer"), ("eve", "editor"), ("frank", "admin")] {
        watch.person(name, role, &["low_stock"]).await;
    }
    watch.product(7, "Black PLA Basic", 1, 0).await;
    watch.product(8, "White PLA Basic", 1, 0).await;
    watch.started().await;

    watch.threshold(7, 1).await;
    watch.threshold(8, 1).await;
    watch.step().await;

    let mut sent: Vec<(String, String)> = watch
        .sent()
        .await
        .into_iter()
        .map(|email| (email.to, email.subject))
        .collect();
    sent.sort();
    let mut expected = Vec::new();
    for name in ["eve", "frank", "sam"] {
        for product in ["Black PLA Basic", "White PLA Basic"] {
            expected.push((
                format!("{name}@example.com"),
                format!("Low stock: {product}"),
            ));
        }
    }
    assert_eq!(sent, expected);
}

#[tokio::test]
async fn only_those_who_chose_it_with_an_address_and_an_enabled_account() {
    let watch = Watch::new().await;
    watch.person("sam", "viewer", &["low_stock"]).await;
    // Left at the default: off.
    watch.person("mia", "viewer", &[]).await;
    watch.person("ann", "viewer", &[]).await;
    watch.choose("ann", &["low_stock"], false).await;
    watch.app.sql(&new_user("nobody", "viewer")).await;
    watch.choose("nobody", &["low_stock"], true).await;
    watch.person("gone", "viewer", &["low_stock"]).await;
    watch
        .app
        .sql("UPDATE user SET disabled_at = '2026-10-01 08:00:00' WHERE username = 'gone'")
        .await;
    watch.product(7, "Black PLA Basic", 1, 0).await;
    watch.started().await;

    watch.threshold(7, 1).await;
    watch.step().await;

    let sent = watch.sent().await;
    let to: Vec<&str> = sent.iter().map(|email| email.to.as_str()).collect();
    assert_eq!(to, ["sam@example.com"]);
}

#[tokio::test]
async fn no_link_without_a_public_url() {
    let watch = Watch::start("").await;
    watch
        .person("sam", "viewer", &["low_stock", "nearly_out"])
        .await;
    watch.product(9, "Green PLA Basic", 1, 0).await;
    watch.ams_spools().await;
    watch.ams(WHITE, 0, 50, 1).await;
    watch.started().await;

    watch.threshold(9, 1).await;
    watch.ams(WHITE, 0, 15, 1).await;
    watch.step().await;

    let sent = watch.sent().await;
    let texts: Vec<&str> = sent.iter().map(|email| email.text.as_str()).collect();
    assert_eq!(
        texts,
        [
            format!("Green PLA Basic is low: 1 Sealed spool left.\n\n{FOOTER}\n"),
            format!("White PLA Basic in AMS 1, slot 1 on P1S has about 15% left.\n\n{FOOTER}\n"),
        ]
    );
    for email in &sent {
        assert!(!email.html.contains("http"), "{}", email.html);
    }
}

#[tokio::test]
async fn nothing_while_email_is_off() {
    let watch = Watch::new().await;
    // Turned off in the app.
    watch
        .app
        .sql(
            "INSERT INTO setting (key, value, secret, updated_at)
             VALUES ('smtp_host', '', 0, '2026-10-01 08:00:00')",
        )
        .await;
    watch
        .person("sam", "viewer", &["low_stock", "nearly_out"])
        .await;
    watch.product(9, "Green PLA Basic", 1, 0).await;
    watch.ams_spools().await;
    watch.ams(WHITE, 0, 50, 1).await;
    // The first poll. Nothing can be seen while email is off.
    watch.step().await;

    watch.threshold(9, 1).await;
    watch.ams(WHITE, 0, 15, 1).await;
    watch.step().await;

    // So the check can see what was sent.
    watch
        .app
        .sql("DELETE FROM setting WHERE key = 'smtp_host'")
        .await;
    assert_eq!(watch.sent().await, []);
}

// --- Nearly out --------------------------------------------------------------------------------

#[tokio::test]
async fn nearly_out_once_however_the_reading_moves_across_the_cutoff() {
    let watch = Watch::new().await;
    watch.person("sam", "viewer", &["nearly_out"]).await;
    let phone = watch.veras_phone().await;
    watch.ams_spools().await;
    watch.ams(BLACK, 0, 20, 1).await;
    watch.started().await;
    assert_eq!(watch.pushed(&phone).await, Vec::<Value>::new());

    let mut sent = Vec::new();
    for pct in [16, 14, 17, 12, 16, 14] {
        watch.pass(Duration::minutes(20));
        watch.ams(BLACK, 0, pct, 1).await;
        watch.step().await;
        sent.extend(watch.sent().await);
    }

    let [email] = <[Sent; 1]>::try_from(sent).unwrap();
    assert!(
        email
            .text
            .starts_with("Black PLA Basic in AMS 1, slot 1 on P1S has about 14% left."),
        "{}",
        email.text
    );
    let [push] = <[Value; 1]>::try_from(watch.pushed(&phone).await).unwrap();
    assert_eq!(push["kind"], "nearly_out");
    assert_eq!(
        push["text"],
        "Black PLA Basic in AMS 1, slot 1 on P1S has about 14% left."
    );
    assert_eq!(push["path"], "/spools/4");
}

#[tokio::test]
async fn nearly_out_again_on_a_new_crossing_more_than_24_hours_after_the_last() {
    let watch = Watch::new().await;
    watch.person("sam", "viewer", &["nearly_out"]).await;
    watch.ams_spools().await;
    watch.ams(BLACK, 0, 40, 1).await;
    watch.started().await;
    watch.ams(BLACK, 0, 14, 1).await;
    watch.step().await;
    assert_eq!(watch.sent().await.len(), 1);
    watch.ams(BLACK, 0, 16, 1).await;
    watch.step().await;

    // 24 hours exactly: still quiet.
    watch.pass(DAY);
    watch.ams(BLACK, 0, 13, 1).await;
    watch.step().await;
    assert_eq!(watch.sent().await, []);
    watch.ams(BLACK, 0, 16, 1).await;
    watch.step().await;
    watch.pass(Duration::seconds(1));
    watch.ams(BLACK, 0, 12, 1).await;
    watch.step().await;

    let [email] = <[Sent; 1]>::try_from(watch.sent().await).unwrap();
    assert!(
        email
            .text
            .starts_with("Black PLA Basic in AMS 1, slot 1 on P1S has about 12% left."),
        "{}",
        email.text
    );
}

#[tokio::test]
async fn nothing_more_while_it_stays_nearly_out_past_24_hours() {
    let watch = Watch::new().await;
    watch.person("sam", "viewer", &["nearly_out"]).await;
    watch.ams_spools().await;
    watch.ams(BLACK, 0, 40, 1).await;
    watch.started().await;
    watch.ams(BLACK, 0, 12, 1).await;
    watch.step().await;
    assert_eq!(watch.sent().await.len(), 1);

    for pct in [10, 14, 8] {
        watch.pass(DAY);
        watch.ams(BLACK, 0, pct, 1).await;
        watch.step().await;
    }

    assert_eq!(watch.sent().await, []);
}

/// Taken out of the AMS and loaded again, in the same slot and then in others.
async fn loaded_again(watch: &Watch, pct: i64) {
    for (slot, printer) in [(0, 1), (2, 1), (1, 2)] {
        watch.pass(Duration::hours(7));
        watch.taken_out(0, 1).await;
        watch.taken_out(2, 1).await;
        watch.taken_out(1, 2).await;
        watch.step().await;
        watch.ams(BLACK, slot, pct, printer).await;
        watch.step().await;
    }
}

#[tokio::test]
async fn loading_it_again_within_24_hours_sends_nothing() {
    let watch = Watch::new().await;
    watch.person("sam", "viewer", &["nearly_out"]).await;
    watch.ams_spools().await;
    watch.ams(BLACK, 0, 40, 1).await;
    watch.started().await;
    watch.ams(BLACK, 0, 10, 1).await;
    watch.step().await;
    assert_eq!(watch.sent().await.len(), 1);

    loaded_again(&watch, 10).await;

    assert_eq!(watch.sent().await, []);
}

#[tokio::test]
async fn no_nearly_out_on_the_first_poll_after_a_restart() {
    let mut watch = Watch::new().await;
    watch.person("sam", "viewer", &["nearly_out"]).await;
    watch.ams_spools().await;
    watch.ams(BLACK, 0, 60, 1).await;
    watch.started().await;
    // Nearly out while the server is down.
    watch.ams(BLACK, 0, 10, 1).await;

    watch.restart();
    watch.step().await;
    watch.step().await;

    assert_eq!(watch.sent().await, []);
}

#[tokio::test]
async fn nothing_after_a_restart_within_24_hours_about_a_spool_already_told() {
    let mut watch = Watch::new().await;
    watch.person("sam", "viewer", &["nearly_out"]).await;
    watch.ams_spools().await;
    watch.ams(BLACK, 0, 40, 1).await;
    watch.started().await;
    watch.ams(BLACK, 0, 10, 1).await;
    watch.step().await;
    assert_eq!(watch.sent().await.len(), 1);
    // Back up while the server is down.
    watch.ams(BLACK, 0, 20, 1).await;

    watch.pass(Duration::hours(23));
    watch.restart();
    // The first poll only learns where things stand.
    watch.step().await;
    watch.ams(BLACK, 0, 11, 1).await;
    watch.step().await;

    assert_eq!(watch.sent().await, []);
}

#[tokio::test]
async fn a_change_to_the_product_s_cutoff_follows_the_same_rule() {
    let watch = Watch::new().await;
    watch.person("sam", "viewer", &["nearly_out"]).await;
    watch.ams_spools().await;
    watch.ams(BLACK, 0, 18, 1).await;
    watch.started().await;
    let cutoff = async |pct| {
        watch.product_pct("nearly_out_pct", pct).await;
        watch.step().await;
    };

    // 18% is now nearly out.
    cutoff(20).await;
    assert_eq!(watch.sent().await.len(), 1);
    cutoff(15).await;
    // Within 24 hours: nothing.
    cutoff(20).await;
    assert_eq!(watch.sent().await, []);

    cutoff(15).await;
    watch.pass(DAY + Duration::seconds(1));
    cutoff(20).await;

    let [email] = <[Sent; 1]>::try_from(watch.sent().await).unwrap();
    assert!(
        email
            .text
            .starts_with("Black PLA Basic in AMS 1, slot 1 on P1S has about 18% left."),
        "{}",
        email.text
    );
}

#[tokio::test]
async fn each_spool_and_each_person_gets_their_own_email() {
    let watch = Watch::new().await;
    for (name, role) in [("sam", "viewer"), ("eve", "editor")] {
        watch.person(name, role, &["nearly_out"]).await;
    }
    // Left at the default: off.
    watch.person("mia", "viewer", &[]).await;
    watch.ams_spools().await;
    watch.ams(BLACK, 0, 50, 1).await;
    watch.ams(WHITE, 3, 50, 2).await;
    watch.started().await;

    // Above its almost-gone % of 5.
    watch.ams(BLACK, 0, 8, 1).await;
    watch.ams(WHITE, 3, 15, 2).await;
    watch.step().await;

    let mut sent: Vec<(String, String)> = watch
        .sent()
        .await
        .into_iter()
        .map(|email| (email.to, email.subject))
        .collect();
    sent.sort();
    let mut expected = Vec::new();
    for name in ["eve", "sam"] {
        for subject in [
            NEARLY_OUT,
            "Nearly out: White PLA Basic in AMS 1, slot 4 on X1C",
        ] {
            expected.push((format!("{name}@example.com"), subject.to_owned()));
        }
    }
    assert_eq!(sent, expected);
}

// --- Almost gone -------------------------------------------------------------------------------

/// Sam chose both by email.
async fn sam_hears_both(watch: &Watch) {
    watch
        .person("sam", "viewer", &["nearly_out", "almost_gone"])
        .await;
}

#[tokio::test]
async fn one_almost_gone_email_when_a_nearly_out_spool_becomes_almost_gone() {
    let watch = Watch::new().await;
    watch.person("sam", "viewer", &["almost_gone"]).await;
    let phone = watch.veras_phone().await;
    watch.ams_spools().await;
    watch.ams(BLACK, 1, 9, 1).await;
    watch.started().await;
    assert_eq!(watch.pushed(&phone).await, Vec::<Value>::new());

    watch.ams(BLACK, 1, 5, 1).await;
    watch.step().await;

    let link = "https://rollcall.example.com/spools/4";
    let [email] = <[Sent; 1]>::try_from(watch.sent().await).unwrap();
    assert_eq!(
        (email.to.as_str(), email.subject.as_str()),
        (
            "sam@example.com",
            "Almost gone: Black PLA Basic in AMS 1, slot 2 on P1S"
        )
    );
    assert_eq!(
        email.text,
        format!(
            "Black PLA Basic in AMS 1, slot 2 on P1S has about 5% left and will soon run out.\
             \n\nOpen the spool: {link}\n\n{FOOTER}\n"
        )
    );
    let [push] = <[Value; 1]>::try_from(watch.pushed(&phone).await).unwrap();
    assert_eq!(push["kind"], "almost_gone");
}

#[tokio::test]
async fn one_almost_gone_however_the_reading_moves_across_its_pct() {
    let watch = Watch::new().await;
    sam_hears_both(&watch).await;
    // Already nearly out.
    watch.ams_spools().await;
    watch.ams(BLACK, 0, 8, 1).await;
    watch.started().await;

    let mut subjects = Vec::new();
    for pct in [6, 4, 7, 3, 6, 4] {
        watch.pass(Duration::minutes(20));
        watch.ams(BLACK, 0, pct, 1).await;
        watch.step().await;
        subjects.extend(watch.subjects().await);
    }

    assert_eq!(subjects, [ALMOST_GONE]);
}

#[tokio::test]
async fn almost_gone_again_on_a_new_crossing_more_than_24_hours_after_the_last() {
    let watch = Watch::new().await;
    sam_hears_both(&watch).await;
    watch.ams_spools().await;
    watch.ams(BLACK, 0, 8, 1).await;
    watch.started().await;
    watch.ams(BLACK, 0, 4, 1).await;
    watch.step().await;
    assert_eq!(watch.subjects().await, [ALMOST_GONE]);
    watch.ams(BLACK, 0, 7, 1).await;
    watch.step().await;

    // 24 hours exactly: still quiet.
    watch.pass(DAY);
    watch.ams(BLACK, 0, 4, 1).await;
    watch.step().await;
    assert_eq!(watch.sent().await, []);
    watch.ams(BLACK, 0, 7, 1).await;
    watch.step().await;
    watch.pass(Duration::seconds(1));
    watch.ams(BLACK, 0, 3, 1).await;
    watch.step().await;

    let [email] = <[Sent; 1]>::try_from(watch.sent().await).unwrap();
    assert_eq!(email.subject, ALMOST_GONE);
    assert!(
        email
            .text
            .starts_with("Black PLA Basic in AMS 1, slot 1 on P1S has about 3% left"),
        "{}",
        email.text
    );
}

#[tokio::test]
async fn nothing_more_while_it_stays_almost_gone_past_24_hours() {
    let watch = Watch::new().await;
    sam_hears_both(&watch).await;
    watch.ams_spools().await;
    watch.ams(BLACK, 0, 8, 1).await;
    watch.started().await;
    watch.ams(BLACK, 0, 5, 1).await;
    watch.step().await;
    assert_eq!(watch.subjects().await, [ALMOST_GONE]);

    for pct in [4, 2, 3] {
        watch.pass(DAY);
        watch.ams(BLACK, 0, pct, 1).await;
        watch.step().await;
    }

    assert_eq!(watch.sent().await, []);
}

#[tokio::test]
async fn dropping_past_both_levels_sends_only_almost_gone_and_no_late_nearly_out() {
    let watch = Watch::new().await;
    sam_hears_both(&watch).await;
    let phone = watch.veras_phone().await;
    watch.ams_spools().await;
    watch.ams(BLACK, 0, 40, 1).await;
    watch.started().await;
    assert_eq!(watch.pushed(&phone).await, Vec::<Value>::new());

    watch.ams(BLACK, 0, 4, 1).await;
    watch.step().await;
    assert_eq!(watch.subjects().await, [ALMOST_GONE]);
    let [push] = <[Value; 1]>::try_from(watch.pushed(&phone).await).unwrap();
    assert_eq!(push["kind"], "almost_gone");
    assert_eq!(push["title"], ALMOST_GONE);
    assert_eq!(
        push["text"],
        "Black PLA Basic in AMS 1, slot 1 on P1S has about 4% left and will soon run out."
    );
    assert_eq!(push["path"], "/spools/4");

    // Back up and down through 15.
    for pct in [16, 14, 17, 12] {
        watch.pass(Duration::hours(5));
        watch.ams(BLACK, 0, pct, 1).await;
        watch.step().await;
    }

    assert_eq!(watch.sent().await, []);
    assert_eq!(watch.pushed(&phone).await, Vec::<Value>::new());
}

#[tokio::test]
async fn loading_an_almost_gone_spool_again_within_24_hours_sends_nothing() {
    let watch = Watch::new().await;
    sam_hears_both(&watch).await;
    watch.ams_spools().await;
    watch.ams(BLACK, 0, 40, 1).await;
    watch.started().await;
    watch.ams(BLACK, 0, 4, 1).await;
    watch.step().await;
    assert_eq!(watch.subjects().await, [ALMOST_GONE]);

    loaded_again(&watch, 4).await;

    assert_eq!(watch.sent().await, []);
}

#[tokio::test]
async fn no_almost_gone_on_the_first_poll_after_a_restart() {
    let mut watch = Watch::new().await;
    sam_hears_both(&watch).await;
    // Already nearly out.
    watch.ams_spools().await;
    watch.ams(BLACK, 0, 8, 1).await;
    watch.started().await;
    // Almost gone while the server is down.
    watch.ams(BLACK, 0, 4, 1).await;

    watch.restart();
    watch.step().await;
    watch.step().await;

    assert_eq!(watch.sent().await, []);
}

#[tokio::test]
async fn nothing_after_a_restart_within_24_hours_about_a_spool_already_almost_gone() {
    let mut watch = Watch::new().await;
    sam_hears_both(&watch).await;
    watch.ams_spools().await;
    watch.ams(BLACK, 0, 40, 1).await;
    watch.started().await;
    watch.ams(BLACK, 0, 4, 1).await;
    watch.step().await;
    assert_eq!(watch.subjects().await, [ALMOST_GONE]);
    // Back up while the server is down.
    watch.ams(BLACK, 0, 20, 1).await;

    watch.pass(Duration::hours(23));
    watch.restart();
    // The first poll only learns where things stand.
    watch.step().await;
    watch.ams(BLACK, 0, 3, 1).await;
    watch.step().await;

    assert_eq!(watch.sent().await, []);
}

#[tokio::test]
async fn a_change_to_the_product_s_almost_gone_pct_follows_the_same_rule() {
    let watch = Watch::new().await;
    sam_hears_both(&watch).await;
    watch.ams_spools().await;
    watch.ams(BLACK, 0, 8, 1).await;
    watch.started().await;
    let almost_gone_pct = async |pct| {
        watch.product_pct("almost_gone_pct", pct).await;
        watch.step().await;
    };

    // 8% is now almost gone.
    almost_gone_pct(10).await;
    assert_eq!(watch.subjects().await, [ALMOST_GONE]);
    almost_gone_pct(5).await;
    // Within 24 hours: nothing.
    almost_gone_pct(10).await;
    assert_eq!(watch.sent().await, []);

    almost_gone_pct(5).await;
    watch.pass(DAY + Duration::seconds(1));
    almost_gone_pct(10).await;

    assert_eq!(watch.subjects().await, [ALMOST_GONE]);
}

#[tokio::test]
async fn an_almost_gone_pct_of_0_sends_no_almost_gone_and_nearly_out_still_works() {
    let watch = Watch::new().await;
    sam_hears_both(&watch).await;
    watch.ams_spools().await;
    watch.ams(BLACK, 0, 40, 1).await;
    watch.product_pct("almost_gone_pct", 0).await;
    watch.started().await;

    watch.ams(BLACK, 0, 0, 1).await;
    watch.step().await;

    assert_eq!(watch.subjects().await, [NEARLY_OUT]);
}

// --- The poll itself ---------------------------------------------------------------------------

/// The program's poll: every 5 seconds on the server's clock, and only while it runs.
#[tokio::test]
async fn the_poll_looks_every_5_seconds() {
    let watch = Watch::new().await;
    watch.person("sam", "viewer", &["low_stock"]).await;
    watch.product(7, "Black PLA Basic", 1, 0).await;
    // The hourly sweep of the phones that fail waits on the clock too, from when the server
    // starts: counting it before it does made this wait for one wait too few.
    let others = 1;
    let polling = watch.app.database_poll().start();
    wait_until("the first poll", || watch.app.clock.waiting() == others + 1).await;

    watch.threshold(7, 1).await;
    watch.pass(Duration::seconds(5) - Duration::milliseconds(1));
    tokio::time::sleep(std::time::Duration::from_millis(200)).await;
    assert_eq!(watch.sent().await, []);
    watch.pass(Duration::milliseconds(1));

    let mail = &watch.mail;
    wait_until("the email", || mail.emails().len() > 1).await;
    assert_eq!(watch.subjects().await, ["Low stock: Black PLA Basic"]);
    polling.stop().await;
    assert_eq!(watch.app.clock.waiting(), others);
}

/// A poll that can't read the database tells nobody, and the next poll knows nothing more than
/// the last one that could.
#[tokio::test]
async fn a_poll_that_can_t_read_the_database_is_skipped() {
    let watch = Watch::new().await;
    watch.person("sam", "viewer", &["low_stock"]).await;
    watch.product(7, "Black PLA Basic", 1, 0).await;
    watch.started().await;

    watch.threshold(7, 1).await;
    watch.app.sql("ALTER TABLE spool RENAME TO hidden").await;
    watch.step().await;
    assert_eq!(watch.sent().await, []);
    watch.app.sql("ALTER TABLE hidden RENAME TO spool").await;
    watch.step().await;

    assert_eq!(watch.subjects().await, ["Low stock: Black PLA Basic"]);
}
