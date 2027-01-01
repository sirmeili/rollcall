//! The links to Home Assistant over time: when events are fired, how one that fails is tried
//! again, and how long the entities' link waits before connecting again. They run in the test's
//! own process, with a clock that the test moves; what they send is in home_assistant.rs.

mod support;

use std::time::{Duration as Wait, Instant};

use rumqttc::mqttbytes::v4::ConnectReturnCode;
use serde_json::Value;
use support::fake_home_assistant::{FakeHaApi, FakeHaBroker, borrowed};
use support::in_process::InProcess;
use support::waiting::wait_until;
use time::Duration;

/// Long enough for a try that should not be made to show.
const A_MOMENT: Wait = Wait::from_millis(200);
const JUST_UNDER: Duration = Duration::milliseconds(1);
/// The link to Home Assistant that is tested, and the hourly sweep of the phones that fail.
const WAITING: usize = 2;

/// A server firing events at `api`, with a product that isn't low yet. It waits for its next look.
async fn firing_at(api: &FakeHaApi) -> InProcess {
    let settings = api.settings();
    let app = InProcess::start_with(&borrowed(&settings)).await;
    app.sql(
        "INSERT INTO product (id, filament_type, color_rgba, display_name, low_stock_threshold,
                              provisional, created_at)
         VALUES (7, 'PLA', '000000FF', 'Black PLA Basic', 0, 0, '2026-10-01 08:00:00'),
                (8, 'PLA', 'FFFFFFFF', 'White PLA Basic', 0, 0, '2026-10-01 08:00:00');
         INSERT INTO spool (product_id, state, created_at) VALUES
             (7, 'sealed', '2026-10-01 08:00:00'), (8, 'sealed', '2026-10-01 08:00:00')",
    )
    .await;
    app.start_home_assistant().await;
    wait_until("the first look", || app.clock.waiting() == WAITING).await;
    app
}

/// The database poll sees the product go low, which the events take next time they look.
async fn goes_low(app: &InProcess, product: i64) {
    let poll = app.database_poll();
    poll.step().await;
    app.sql(&format!(
        "UPDATE product SET low_stock_threshold = 1 WHERE id = {product}"
    ))
    .await;
    poll.step().await;
}

fn fired(api: &FakeHaApi) -> usize {
    let requests = api.requests();
    requests.iter().filter(|it| it.event().is_some()).count()
}

async fn tried(api: &FakeHaApi, times: usize) {
    wait_until("a try", || fired(api) >= times).await;
    tokio::time::sleep(A_MOMENT).await;
    assert_eq!(fired(api), times);
}

fn status(app: &InProcess) -> Value {
    serde_json::to_value(app.home_assistant().status()).unwrap()
}

#[tokio::test]
async fn events_are_fired_when_it_looks_every_5_seconds() {
    let api = FakeHaApi::start();
    let app = firing_at(&api).await;

    goes_low(&app, 7).await;
    app.clock.pass(Duration::seconds(5) - JUST_UNDER);
    tokio::time::sleep(A_MOMENT).await;
    assert_eq!(fired(&api), 0, "too soon");
    app.clock.pass(JUST_UNDER);

    tried(&api, 1).await;
    let event = &api.requests()[0];
    assert_eq!(event.event(), Some("rollcall_low_stock"));
    assert_eq!(event.json()["product"], "Black PLA Basic");
    assert_eq!(status(&app)["events"], "ready");
}

#[tokio::test]
async fn a_failed_event_is_tried_again_after_1_4_and_15_seconds_then_dropped() {
    let api = FakeHaApi::start();
    api.answer_events(&[500, 503, 500, 502]);
    let app = firing_at(&api).await;
    goes_low(&app, 7).await;
    app.clock.pass(Duration::seconds(5));
    tried(&api, 1).await;

    for (tries, seconds) in [(2, 1), (3, 4), (4, 15)] {
        app.clock.pass(Duration::seconds(seconds) - JUST_UNDER);
        tokio::time::sleep(A_MOMENT).await;
        assert_eq!(fired(&api), tries - 1, "too soon");
        app.clock.pass(JUST_UNDER);
        tried(&api, tries).await;
    }
    assert_eq!(status(&app)["events"], "failing");
    for _ in 0..12 {
        app.clock.pass(Duration::seconds(5));
        tokio::time::sleep(Wait::from_millis(20)).await;
    }
    tried(&api, 4).await;

    // The next one works.
    goes_low(&app, 8).await;
    app.clock.pass(Duration::seconds(5));
    tried(&api, 5).await;
    assert_eq!(api.requests()[4].json()["product"], "White PLA Basic");
    assert_eq!(status(&app)["events"], "ready");
}

#[tokio::test]
async fn an_event_with_a_refused_token_is_not_tried_again() {
    let api = FakeHaApi::start();
    api.answer_events(&[401]);
    let app = firing_at(&api).await;
    goes_low(&app, 7).await;
    app.clock.pass(Duration::seconds(5));
    tried(&api, 1).await;

    for seconds in [1, 4, 15] {
        app.clock.pass(Duration::seconds(seconds));
        tokio::time::sleep(A_MOMENT).await;
    }

    assert_eq!(fired(&api), 1);
    assert_eq!(status(&app)["events"], "failing");
}

#[tokio::test]
async fn stopping_ends_the_tries_at_once() {
    let api = FakeHaApi::start();
    api.answer_events(&[500, 500, 500, 500]);
    let app = firing_at(&api).await;
    goes_low(&app, 7).await;
    app.clock.pass(Duration::seconds(5));
    tried(&api, 1).await;

    let asked = Instant::now();
    app.home_assistant().stop().await;
    assert!(
        asked.elapsed() < Wait::from_secs(1),
        "{:?}",
        asked.elapsed()
    );
    app.clock.pass(Duration::seconds(60));
    tokio::time::sleep(A_MOMENT).await;

    assert_eq!(fired(&api), 1);
    assert_eq!(status(&app)["events"], "off");
}

/// The wait before the next try doubles, up to a minute. As before, it never starts again from
/// 1 second.
#[tokio::test]
async fn a_broker_that_refuses_is_tried_again_after_longer_and_longer() {
    let broker = FakeHaBroker::start();
    broker.answer_logins(&[ConnectReturnCode::NotAuthorized; 9]);
    let settings = broker.settings();
    let app = InProcess::start_with(&borrowed(&settings)).await;
    app.start_home_assistant().await;
    let logins = || broker.clients().len();
    let waiting = || app.clock.waiting() == WAITING;

    wait_until("the first login", || logins() == 1 && waiting()).await;
    assert_eq!(status(&app)["mqtt"], "disconnected");
    for (tries, seconds) in [
        (2, 1),
        (3, 2),
        (4, 4),
        (5, 8),
        (6, 16),
        (7, 32),
        (8, 60),
        (9, 60),
    ] {
        app.clock.pass(Duration::seconds(seconds) - JUST_UNDER);
        tokio::time::sleep(A_MOMENT).await;
        assert_eq!(logins(), tries - 1, "too soon");
        app.clock.pass(JUST_UNDER);
        wait_until("a login", || logins() == tries && waiting()).await;
    }

    // The tenth is let in.
    app.clock.pass(Duration::seconds(60));
    wait_until("connected", || status(&app)["mqtt"] == "connected").await;
    app.home_assistant().stop().await;
    assert_eq!(status(&app)["mqtt"], "off");
}

/// Retained messages are cleared only after a look that read the database: one that could not
/// read it knows nothing of what is still published, and clearing would remove every entity from
/// Home Assistant.
#[tokio::test]
async fn a_look_that_can_t_read_the_database_clears_nothing() {
    let broker = FakeHaBroker::start();
    let current = ["rollcall/status", "rollcall/totals"];
    let old = "homeassistant/sensor/rollcall/product_1_sealed/config";
    for topic in current.into_iter().chain([old]) {
        broker.publish(topic, "{}", true);
    }
    let settings = broker.settings();
    let app = InProcess::start_with(&borrowed(&settings)).await;
    app.sql("ALTER TABLE spool RENAME TO hidden").await;
    app.start_home_assistant().await;
    let cleared = || {
        let sent = broker.sent();
        let empty = sent.iter().filter(|it| it.payload.is_empty());
        empty.map(|it| it.topic.clone()).collect::<Vec<_>>()
    };

    wait_until("the first look", || {
        broker.connected() == 1 && app.clock.waiting() == WAITING
    })
    .await;
    for _ in 0..2 {
        tokio::time::sleep(A_MOMENT).await;
        app.clock.pass(Duration::seconds(5));
        tokio::time::sleep(A_MOMENT).await;
        wait_until("the next look", || app.clock.waiting() == WAITING).await;
    }
    assert_eq!(cleared(), Vec::<String>::new());

    app.sql("ALTER TABLE hidden RENAME TO spool").await;
    app.clock.pass(Duration::seconds(5));
    wait_until("the old entity cleared", || {
        !broker.retained().contains_key(old)
    })
    .await;
    assert_eq!(cleared(), [old]);
    for topic in current {
        assert_ne!(broker.retained()[topic], "", "{topic}");
    }
    app.home_assistant().stop().await;
}
