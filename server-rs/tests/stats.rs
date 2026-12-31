//! `GET /api/v1/stats`: grams used, their cost and spools emptied over a range, in the server's
//! time zone; use by product and person; and how long spools stay open.

mod support;

use insta::{assert_json_snapshot, assert_snapshot};
use reqwest::Method;
use rstest::rstest;
use serde_json::{Value, json};
use support::answer::{Answer, send};
use support::callers::cookie;
use support::server::Server;

const STATS: &str = "/api/v1/stats";
const HALF_YEAR: &str = "?from=2026-01-01&to=2026-06-30&group=month";

/// A server, and a token to read its stats with.
struct Stats {
    server: Server,
    viewer: String,
}

impl Stats {
    async fn new() -> Self {
        Self::with(&[]).await
    }

    async fn with(settings: &[(&str, &str)]) -> Self {
        let server = Server::start_with(settings);
        let viewer = server.machine_token("viewer").await;
        Self { server, viewer }
    }

    async fn ask(&self, query: &str) -> Answer {
        let path = format!("{STATS}{query}");
        send(self.server.get(&path).bearer_auth(&self.viewer)).await
    }

    async fn get(&self, query: &str) -> Value {
        let answer = self.ask(query).await;
        assert_eq!(answer.status, 200, "{query}: {}", answer.text);
        answer.json()
    }

    async fn sql(&self, statements: impl AsRef<str>) {
        self.server.sql(statements.as_ref()).await;
    }

    /// Delete the spools and jobs, for the next case.
    async fn clear(&self) {
        let tables = [
            "request_print_job",
            "print_request",
            "collection_print_job",
            "collection",
            "print_job_slot",
            "print_job",
            "event",
            "spool",
        ];
        self.sql(tables.map(|table| format!("DELETE FROM {table};")).concat())
            .await;
    }
}

// --- Spools and jobs, as SQL -------------------------------------------------------------------

/// Products 1 to 3: Black, White and Amber.
const PRODUCTS: &str = "
    INSERT INTO product (id, filament_type, color_rgba, display_name, low_stock_threshold,
                         provisional, created_at)
    VALUES (1, 'PLA', '000000FF', 'Black', 0, 1, '2026-01-01 08:00:00.000000'),
           (2, 'PLA', 'FFFFFFFF', 'White', 0, 1, '2026-01-01 08:00:00.000000'),
           (3, 'PETG', 'FFBF00FF', 'Amber', 0, 1, '2026-01-01 08:00:00.000000');";

/// Noon on a day.
fn noon(day: &str) -> String {
    format!("{day} 12:00:00.000000")
}

/// A spool of product 1, received when it was full, and opened on 1 February.
fn spool(id: u32, net_weight: u32) -> String {
    let opened = noon("2026-02-01");
    format!(
        "INSERT INTO spool (id, product_id, state, opened_at, net_weight_g, created_at)
         VALUES ({id}, 1, 'open', '{opened}', {net_weight}, '{opened}');"
    ) + &event(id, "received", "scanner", "2026-01-05")
}

/// A spool of product 1 that the AMS saw first.
fn seen_by_ams(id: u32) -> String {
    let opened = noon("2026-02-01");
    format!(
        "INSERT INTO spool (id, product_id, state, opened_at, net_weight_g, created_at)
         VALUES ({id}, 1, 'open', '{opened}', 1000, '{opened}');"
    ) + &event(id, "opened", "ams", "2026-02-01")
}

fn event(spool: u32, kind: &str, source: &str, day: &str) -> String {
    let at = noon(day);
    format!(
        "INSERT INTO event (id, spool_id, type, source, occurred_at, recorded_at, flagged)
         SELECT printf('%032d', count(*) + 1), {spool}, '{kind}', '{source}', '{at}', '{at}', 0
         FROM event;"
    )
}

fn empty(spool: u32, day: &str) -> String {
    let at = noon(day);
    format!("UPDATE spool SET state = 'empty', emptied_at = '{at}' WHERE id = {spool};")
}

/// A job that ended at a time, or is still running, and used one slot. `figures` are its start
/// %, and its grams by the AMS, by the estimate and by hand, as SQL.
fn job(id: u32, spool: u32, ended: Option<&str>, figures: &str) -> String {
    let started = ended.unwrap_or("2026-06-01 12:00:00.000000");
    let ended = ended.map_or("NULL".to_owned(), |ended| format!("'{ended}'"));
    format!(
        "INSERT INTO print_job (id, printer_name, task_id, started_at, ended_at)
         VALUES ({id}, 'P1S', '{id}', '{started}', {ended});
         INSERT INTO print_job_slot (print_job_id, ams_index, tray_index, spool_id, start_pct,
                                     ams_g, estimate_g, admin_g)
         VALUES ({id}, 0, 0, {spool}, {figures});"
    )
}

/// The periods with use in them: their first day, the grams, and whether those may change.
fn used(stats: &Value) -> Vec<(String, i64, bool)> {
    let periods = stats["periods"].as_array().unwrap().iter();
    let used = periods.map(|period| {
        let used = &period["grams_used"];
        (
            period["start"].as_str().unwrap().to_owned(),
            used["grams"].as_i64().unwrap(),
            used["provisional"].as_bool().unwrap(),
        )
    });
    used.filter(|(_, grams, _)| *grams != 0).collect()
}

fn starts(stats: &Value) -> Vec<&str> {
    let periods = stats["periods"].as_array().unwrap().iter();
    periods
        .map(|period| period["start"].as_str().unwrap())
        .collect()
}

fn cost(known: i64, unpriced: i64, provisional: bool) -> Value {
    json!({"known_minor": known, "unpriced_grams": unpriced, "provisional": provisional})
}

// --- The whole answer --------------------------------------------------------------------------

/// How long a spool has been open changes with the day, so it isn't compared here.
fn without_days_open(mut stats: Value) -> Value {
    for spool in stats["open_now"].as_array_mut().unwrap() {
        assert!(spool["days_open"].is_i64(), "{spool}");
        spool["days_open"] = Value::Null;
    }
    stats
}

#[rstest]
#[case::months("group=month")]
#[case::weeks("group=week")]
#[tokio::test]
async fn the_stats_show_use_cost_and_open_spools(#[case] group: &str) {
    let stats = Stats::new().await;
    stats.sql(include_str!("seeds/stats.sql")).await;

    let found = stats
        .get(&format!("?from=2026-01-01&to=2026-06-30&{group}"))
        .await;

    let name = group.replace('=', "_");
    assert_json_snapshot!(name, without_days_open(found));
}

#[tokio::test]
async fn the_stats_are_empty_without_spools() {
    let stats = Stats::new().await;

    let answer = stats
        .ask("?from=2026-01-15&to=2026-02-01&group=month")
        .await;

    assert_snapshot!(answer.summary());
}

// --- Grams used (ADR-0029) ---------------------------------------------------------------------

const MARCH: &str = "2026-03-10 12:00:00.000000";
const APRIL: &str = "2026-04-05 12:00:00.000000";

#[tokio::test]
async fn an_empty_spool_s_jobs_add_up_to_what_it_held() {
    let stats = Stats::new().await;
    stats.sql(PRODUCTS).await;
    let feb = "2026-02-10 12:00:00.000000";

    for (what, setup, expected) in [
        (
            "a spool still open keeps its jobs' figures, which may change",
            vec![
                spool(1, 1000),
                job(1, 1, Some(MARCH), "NULL, 300, NULL, NULL"),
                job(2, 1, Some(APRIL), "NULL, NULL, 500, NULL"),
            ],
            vec![("03", 300, true), ("04", 500, true)],
        ),
        (
            "a figure by hand counts before the estimate, and that before the AMS's",
            vec![
                spool(1, 1000),
                job(1, 1, Some(feb), "NULL, 1, 2, 3"),
                job(2, 1, Some(MARCH), "NULL, 10, 20, NULL"),
                job(3, 1, Some(APRIL), "NULL, -10, NULL, NULL"),
            ],
            vec![("02", 3, true), ("03", 20, true)],
        ),
        (
            "a running job doesn't count, and neither do jobs outside the range",
            vec![
                spool(1, 1000),
                job(1, 1, None, "NULL, 300, NULL, NULL"),
                job(
                    2,
                    1,
                    Some("2025-12-31 23:59:59.999999"),
                    "NULL, 1, NULL, NULL",
                ),
                job(
                    3,
                    1,
                    Some("2026-01-01 00:00:00.000000"),
                    "NULL, 2, NULL, NULL",
                ),
                job(
                    4,
                    1,
                    Some("2026-06-30 23:59:59.999999"),
                    "NULL, 4, NULL, NULL",
                ),
                job(
                    5,
                    1,
                    Some("2026-07-01 00:00:00.000000"),
                    "NULL, 8, NULL, NULL",
                ),
            ],
            vec![("01", 2, true), ("06", 4, true)],
        ),
        (
            "800 g measured of the 1000 g it held: each job is scaled",
            vec![
                spool(1, 1000),
                job(1, 1, Some(MARCH), "NULL, 300, NULL, NULL"),
                job(2, 1, Some(APRIL), "NULL, 500, NULL, NULL"),
                empty(1, "2026-04-20"),
            ],
            vec![("03", 375, false), ("04", 625, false)],
        ),
        (
            "a job before the range takes its share",
            vec![
                spool(1, 1000),
                job(
                    1,
                    1,
                    Some("2025-12-01 12:00:00.000000"),
                    "NULL, 300, NULL, NULL",
                ),
                job(2, 1, Some(APRIL), "NULL, 500, NULL, NULL"),
                empty(1, "2026-04-20"),
            ],
            vec![("04", 625, false)],
        ),
        (
            "a first Opened by a scan or by hand is of a full spool too",
            vec![
                seen_by_ams(1),
                event(1, "opened", "ui", "2026-01-31"),
                job(1, 1, Some(MARCH), "80, 500, NULL, NULL"),
                empty(1, "2026-04-20"),
            ],
            vec![("03", 1000, false)],
        ),
        (
            "one the AMS saw first held what it said when the earliest job started",
            vec![
                seen_by_ams(1),
                job(1, 1, Some(APRIL), "60, 300, NULL, NULL"),
                job(2, 1, Some(MARCH), "80, 200, NULL, NULL"),
                job(3, 1, Some(feb), "NULL, NULL, NULL, NULL"),
                empty(1, "2026-04-20"),
            ],
            vec![("03", 320, false), ("04", 480, false)],
        ),
        (
            "an undone event doesn't make it full",
            vec![
                seen_by_ams(1),
                event(1, "received", "ui", "2026-01-31"),
                "UPDATE event SET reverted_by = printf('%032d', 1) WHERE source = 'ui';".to_owned(),
                job(1, 1, Some(MARCH), "80, 200, NULL, NULL"),
                empty(1, "2026-04-20"),
            ],
            vec![("03", 800, false)],
        ),
        (
            "with nothing to say what it held, its jobs' figures stand",
            vec![
                seen_by_ams(1),
                job(1, 1, Some(MARCH), "NULL, NULL, 120, NULL"),
                job(2, 1, Some(APRIL), "NULL, NULL, 80, NULL"),
                empty(1, "2026-04-20"),
            ],
            vec![("03", 120, false), ("04", 80, false)],
        ),
        (
            "the same without a net weight",
            vec![
                spool(1, 1000),
                "UPDATE spool SET net_weight_g = NULL;".to_owned(),
                job(1, 1, Some(MARCH), "100, NULL, 120, NULL"),
                empty(1, "2026-04-20"),
            ],
            vec![("03", 120, false)],
        ),
        (
            "figures by hand stay, and the other jobs share the rest",
            vec![
                spool(1, 1000),
                job(1, 1, Some(feb), "NULL, 100, NULL, NULL"),
                job(2, 1, Some(MARCH), "NULL, 300, NULL, NULL"),
                job(3, 1, Some(APRIL), "NULL, 250, NULL, 400"),
                empty(1, "2026-04-20"),
            ],
            vec![("02", 150, false), ("03", 450, false), ("04", 400, false)],
        ),
        (
            "figures by hand beyond what it held leave the others none",
            vec![
                spool(1, 1000),
                job(1, 1, Some(feb), "NULL, 100, NULL, NULL"),
                job(2, 1, Some(APRIL), "NULL, 250, NULL, 1100"),
                empty(1, "2026-04-20"),
            ],
            vec![("04", 1100, false)],
        ),
        (
            "when the others used nothing, the rest counts on the day it went empty",
            vec![
                spool(1, 1000),
                job(1, 1, Some(feb), "NULL, -20, NULL, NULL"),
                job(2, 1, Some(MARCH), "NULL, 250, NULL, 400"),
                empty(1, "2026-05-03"),
            ],
            vec![("03", 400, false), ("05", 600, false)],
        ),
        (
            "all of it does when there are no jobs",
            vec![spool(1, 750), empty(1, "2026-05-03")],
            vec![("05", 750, false)],
        ),
        (
            "nothing of a spool that went empty outside the range",
            vec![spool(1, 750), empty(1, "2026-07-01")],
            vec![],
        ),
        (
            "a month may change when any of it is of a spool still open",
            vec![
                spool(1, 1000),
                job(1, 1, Some(MARCH), "NULL, 1000, NULL, NULL"),
                empty(1, "2026-03-20"),
                spool(2, 1000),
                job(2, 2, Some(MARCH), "NULL, 50, NULL, NULL"),
            ],
            vec![("03", 1050, true)],
        ),
    ] {
        stats.sql(setup.concat()).await;

        let found = stats.get(HALF_YEAR).await;

        let expected: Vec<_> = expected
            .into_iter()
            .map(|(month, grams, provisional)| (format!("2026-{month}-01"), grams, provisional))
            .collect();
        assert_eq!(used(&found), expected, "{what}");
        let total: i64 = expected.iter().map(|(_, grams, _)| grams).sum();
        let provisional = expected.iter().any(|(_, _, provisional)| *provisional);
        let total = json!({"grams": total, "provisional": provisional});
        // A job that used 0 g of an open spool makes the total provisional too, so only the
        // cases where every job used something can say so here.
        assert_eq!(found["grams_used"], total, "{what}");
        stats.clear().await;
    }
}

/// Recording a spool empty is the Python server's, and so is undoing it.
#[tokio::test]
async fn undoing_an_empty_undoes_what_it_did_to_the_stats() {
    let stats = Stats::new().await;
    let editor = stats.server.machine_token("editor").await;
    stats.sql(PRODUCTS).await;
    let jobs = [
        spool(1, 1000),
        event(1, "opened", "scanner", "2026-02-01"),
        job(1, 1, Some(MARCH), "NULL, 300, NULL, NULL"),
        job(2, 1, Some(APRIL), "NULL, 500, NULL, NULL"),
    ];
    stats.sql(jobs.concat()).await;
    let post = async |path: &str, body: Value| {
        let request = stats.server.request(Method::POST, path).json(&body);
        let answer = send(request.bearer_auth(&editor)).await;
        assert_eq!(answer.status, 200, "{path}: {}", answer.text);
        answer.json()
    };

    let empty = json!({"action": "empty", "occurred_at": "2026-04-20T12:00:00Z"});
    let emptied = post("/api/v1/spools/1/events", empty).await;
    let reconciled = stats.get(HALF_YEAR).await;
    let id = emptied["event"]["id"].as_str().unwrap();
    post(&format!("/api/v1/events/{id}/revert"), json!({})).await;
    let undone = stats.get(HALF_YEAR).await;

    let expected = json!({"grams": 1000, "provisional": false});
    assert_eq!(reconciled["grams_used"], expected);
    assert_eq!(reconciled["spools_emptied"], 1);
    assert_eq!(reconciled["periods"][3]["spools_emptied"], 1);
    let expected = json!({"grams": 800, "provisional": true});
    assert_eq!(undone["grams_used"], expected);
    assert_eq!(undone["spools_emptied"], 0);
}

// --- Filament cost -----------------------------------------------------------------------------

#[tokio::test]
async fn grams_cost_what_their_spool_s_price_makes_a_gram() {
    let stats = Stats::new().await;
    stats.sql(PRODUCTS).await;
    let used = [
        spool(1, 1000),
        job(1, 1, Some(MARCH), "NULL, 100, NULL, NULL"),
    ];
    stats.sql(used.concat()).await;

    // Each change comes on top of those before it.
    for (change, expected) in [
        ("SELECT 1", cost(0, 100, true)),
        (
            "UPDATE product SET default_price_minor = 3000",
            cost(300, 0, true),
        ),
        // The spool's own price wins, also when it is 0.
        (
            "UPDATE spool SET spool_price_minor = 2000",
            cost(200, 0, true),
        ),
        ("UPDATE spool SET spool_price_minor = 0", cost(0, 0, true)),
        // Halves go to the even number.
        ("UPDATE spool SET spool_price_minor = 25", cost(2, 0, true)),
        ("UPDATE spool SET spool_price_minor = 35", cost(4, 0, true)),
        // Without a net weight there is no price per gram.
        ("UPDATE spool SET net_weight_g = 0", cost(0, 100, true)),
        ("UPDATE spool SET net_weight_g = NULL", cost(0, 100, true)),
        // Reconciled to 500 g, which are all on the job.
        (
            "UPDATE spool SET net_weight_g = 500, spool_price_minor = 1000, state = 'empty',
                              emptied_at = '2026-05-03 12:00:00.000000'",
            cost(1000, 0, false),
        ),
        // Without the job, they are Unassigned, and cost as much.
        ("DELETE FROM print_job", cost(1000, 0, false)),
    ] {
        stats.sql(change).await;
        let found = stats.get(HALF_YEAR).await;
        assert_eq!(found["filament_cost"], expected, "{change}");
        assert_eq!(
            found["by_product"][0]["filament_cost"], expected,
            "{change}"
        );
        assert_eq!(found["by_person"][0]["filament_cost"], expected, "{change}");
    }
    let other = json!({
        "id": 1, "display_name": "Black", "color_rgba": "000000FF",
    });
    let found = stats.get(HALF_YEAR).await;
    assert_eq!(found["by_product"][0]["product"], other);
    assert_eq!(found["periods"][4]["filament_cost"], cost(1000, 0, false));
}

// --- Whose use it is ---------------------------------------------------------------------------

#[tokio::test]
async fn a_job_is_its_requester_s_or_its_collection_s_owner_s_or_the_person_s_set_by_hand() {
    let stats = Stats::new().await;
    stats.sql(PRODUCTS).await;
    let setup = "
        INSERT INTO user (id, username, password_hash, role, password_changed_at, created_at)
        VALUES (1, 'sam', '', 'viewer', '2026-01-01 08:00:00.000000', '2026-01-01 08:00:00.000000'),
               (2, 'ann', '', 'viewer', '2026-01-01 08:00:00.000000', '2026-01-01 08:00:00.000000');
        INSERT INTO print_request (id, requester_id, title, notes, quantity, priority, status,
                                   created_at, updated_at)
        VALUES (1, 1, 'Lamp', '', 1, 'normal', 'done', '2026-02-01 09:00:00.000000',
                '2026-02-01 09:00:00.000000');
        INSERT INTO collection (id, name, owner_id, created_at)
        VALUES (1, 'Gifts', 2, '2026-02-01 09:00:00.000000');";
    let jobs = [
        spool(1, 1000),
        job(1, 1, Some(MARCH), "NULL, 30, NULL, NULL"),
        job(2, 1, Some(APRIL), "NULL, 20, NULL, NULL"),
    ];
    stats.sql(format!("{setup}{}", jobs.concat())).await;
    let of = |people: &Value| -> Vec<(String, i64)> {
        let people = people.as_array().unwrap().iter();
        people
            .map(|person| {
                let name = person["person"]["username"].as_str().unwrap_or("nobody");
                (
                    name.to_owned(),
                    person["grams_used"]["grams"].as_i64().unwrap(),
                )
            })
            .collect()
    };

    // Each change comes on top of those before it.
    for (change, expected) in [
        ("SELECT 1", vec![("nobody", 50)]),
        // Unassigned comes last, however much it is.
        (
            "UPDATE print_job SET person_id = 2 WHERE id = 2",
            vec![("ann", 20), ("nobody", 30)],
        ),
        (
            "UPDATE print_job SET person_id = 1 WHERE id = 1",
            vec![("sam", 30), ("ann", 20)],
        ),
        // Those with as much go by name.
        (
            "UPDATE print_job_slot SET ams_g = 25",
            vec![("ann", 25), ("sam", 25)],
        ),
        // The request counts before the person set by hand.
        (
            "INSERT INTO request_print_job (print_job_id, request_id, attempt) VALUES (2, 1, 1)",
            vec![("sam", 50)],
        ),
        // So does the collection.
        (
            "INSERT INTO collection_print_job (print_job_id, collection_id, put_in_at)
             VALUES (1, 1, '2026-03-11 09:00:00.000000')",
            vec![("ann", 25), ("sam", 25)],
        ),
        // Even one that belongs to nobody.
        (
            "UPDATE collection SET owner_id = NULL",
            vec![("sam", 25), ("nobody", 25)],
        ),
        // Someone whose jobs used nothing isn't listed.
        (
            "UPDATE print_job_slot SET ams_g = 0 WHERE print_job_id = 2",
            vec![("nobody", 25)],
        ),
        ("DELETE FROM print_job", vec![]),
    ] {
        stats.sql(change).await;
        let found = stats.get(HALF_YEAR).await;
        let expected: Vec<_> = expected
            .into_iter()
            .map(|(name, grams)| (name.to_owned(), grams))
            .collect();
        assert_eq!(of(&found["by_person"]), expected, "{change}");
    }
}

// --- How long spools stay open -----------------------------------------------------------------

#[tokio::test]
async fn each_product_has_the_median_days_its_spools_were_open() {
    let stats = Stats::new().await;
    stats.sql(PRODUCTS).await;
    let was_open = |id: u32, product: u32, opened: &str, emptied: &str| {
        format!(
            "INSERT INTO spool (id, product_id, state, opened_at, emptied_at, created_at)
             VALUES ({id}, {product}, 'empty', '{}', '{}', '2026-01-01 08:00:00.000000');",
            noon(opened),
            noon(emptied)
        )
    };
    let spools = [
        // 3, 20 and 5 days, and one outside the range.
        was_open(1, 1, "2026-02-01", "2026-02-04"),
        was_open(2, 1, "2026-02-01", "2026-02-21"),
        was_open(3, 1, "2026-02-01", "2026-02-06"),
        was_open(4, 1, "2026-02-01", "2026-07-01"),
        // 7 and 10 days, the first since before the range.
        was_open(5, 3, "2025-12-28", "2026-01-04"),
        was_open(6, 3, "2026-02-01", "2026-02-11"),
        // Opened and emptied on one day.
        was_open(7, 2, "2026-02-01", "2026-02-01"),
    ];
    stats.sql(spools.concat()).await;

    let found = stats.get(HALF_YEAR).await;

    let shown = found["open_durations"].as_array().unwrap().iter();
    let shown: Vec<_> = shown
        .map(|item| {
            json!([
                item["product"]["display_name"],
                item["median_days"],
                item["spools"]
            ])
        })
        .collect();
    let expected = json!([["Amber", 8.5, 2], ["Black", 5.0, 3], ["White", 0.0, 1]]);
    assert_eq!(json!(shown), expected);
    assert_eq!(found["spools_emptied"], 6);
}

#[tokio::test]
async fn the_spools_open_now_are_listed_oldest_first_whatever_the_range() {
    let stats = Stats::new().await;
    stats.sql(PRODUCTS).await;
    // Days, so that midnight passing during the test changes nothing much.
    let open = "INSERT INTO spool (id, product_id, state, opened_at, location, created_at)
                VALUES (1, 2, 'open', strftime('%Y-%m-%d 00:00:00.000000', 'now', '-3 days'),
                        'Shelf', '2026-01-01 08:00:00.000000'),
                       (2, 1, 'open', strftime('%Y-%m-%d 23:59:59.999999', 'now', '-10 days'),
                        NULL, '2026-01-01 08:00:00.000000'),
                       (3, 1, 'open', strftime('%Y-%m-%d 00:00:00.000000', 'now', '-3 days'),
                        NULL, '2026-01-01 08:00:00.000000'),
                       (4, 1, 'sealed', NULL, NULL, '2026-01-01 08:00:00.000000')";
    let today = "SELECT date('now')";
    // Again if midnight passed meanwhile.
    let found = loop {
        stats.clear().await;
        let before = stats.server.value(today).await;
        stats.sql(open).await;
        let found = stats.get("?from=2020-01-01&to=2020-01-02&group=day").await;
        if stats.server.value(today).await == before {
            break found;
        }
    };

    let shown = found["open_now"].as_array().unwrap().iter();
    let shown: Vec<_> = shown
        .map(|item| json!([item["spool_id"], item["days_open"], item["location"]]))
        .collect();
    let expected = json!([[2, 10, null], [1, 3, "Shelf"], [3, 3, null]]);
    assert_eq!(json!(shown), expected);
}

// --- The time zone -----------------------------------------------------------------------------

const NEW_YORK: &str = "America/New_York";

/// Days are those of TZ, unless a time zone is saved in the app.
#[rstest]
#[case::the_default(&[], None, false)]
#[case::the_setting(&[("TZ", " America/New_York ")], None, true)]
#[case::empty(&[("TZ", " ")], None, false)]
#[case::saved_in_the_app(&[("TZ", "Asia/Tokyo")], Some(NEW_YORK), true)]
#[case::cleared_in_the_app(&[("TZ", NEW_YORK)], Some(""), false)]
#[tokio::test]
async fn days_are_those_of_the_time_zone(
    #[case] settings: &[(&str, &str)],
    #[case] saved: Option<&str>,
    #[case] new_york: bool,
) {
    let stats = Stats::with(settings).await;
    if let Some(value) = saved {
        stats
            .sql(format!(
                "INSERT INTO setting (key, value, secret, updated_at)
                 VALUES ('tz', '{value}', 0, '2026-11-01 08:00:00.000000')"
            ))
            .await;
    }
    stats.sql(PRODUCTS).await;
    let spools = [
        spool(1, 1000),
        // Saturday 28 February and Sunday 1 March, both at 22:00 in New York.
        job(
            1,
            1,
            Some("2026-03-01 03:00:00.000000"),
            "NULL, 10, NULL, NULL",
        ),
        job(
            2,
            1,
            Some("2026-03-02 03:00:00.000000"),
            "NULL, 20, NULL, NULL",
        ),
        // In New York, open from 23:00 on 1 February to 01:00 on 3 February.
        spool(2, 1000),
        "UPDATE spool SET state = 'empty', opened_at = '2026-02-02 04:00:00.000000',
                          emptied_at = '2026-02-03 06:00:00.000000', net_weight_g = NULL
         WHERE id = 2;"
            .to_owned(),
    ];
    stats.sql(spools.concat()).await;
    let used = async |query: &str| {
        let found = stats.get(query).await;
        let used = used(&found).into_iter();
        used.map(|(start, grams, _)| (start, grams))
            .collect::<Vec<_>>()
    };
    let expected = |utc: &[(&str, i64)], york: &[(&str, i64)]| {
        let days = if new_york { york } else { utc }.iter();
        days.map(|(start, grams)| ((*start).to_owned(), *grams))
            .collect::<Vec<_>>()
    };

    assert_eq!(
        used("?from=2026-02-27&to=2026-03-02&group=day").await,
        expected(
            &[("2026-03-01", 10), ("2026-03-02", 20)],
            &[("2026-02-28", 10), ("2026-03-01", 20)]
        )
    );
    // Weeks start on Monday.
    assert_eq!(
        used("?from=2026-02-16&to=2026-03-08&group=week").await,
        expected(
            &[("2026-02-23", 10), ("2026-03-02", 20)],
            &[("2026-02-23", 30)]
        )
    );
    assert_eq!(
        used("?from=2026-02-01&to=2026-03-31&group=month").await,
        expected(
            &[("2026-03-01", 30)],
            &[("2026-02-01", 10), ("2026-03-01", 20)]
        )
    );
    let found = stats.get("?from=2026-02-01&to=2026-03-31").await;
    let days = if new_york { 2.0 } else { 1.0 };
    assert_eq!(found["open_durations"][0]["median_days"], days);
}

/// On the day the clocks change, a day is 23 or 25 hours long. In Santiago they change at
/// midnight, so one day starts at 01:00, and another has its last hour twice.
#[rstest]
#[case::new_york(NEW_YORK, &[
    ("2026-03-08 04:59:59.999999", "2026-03-07"),
    ("2026-03-08 05:00:00.000000", "2026-03-08"),
    ("2026-03-09 03:59:59.999999", "2026-03-08"),
    ("2026-03-09 04:00:00.000000", "2026-03-09"),
    ("2026-11-01 04:00:00.000000", "2026-11-01"),
    ("2026-11-02 04:59:59.999999", "2026-11-01"),
])]
#[case::santiago("America/Santiago", &[
    ("2026-09-06 03:59:59.999999", "2026-09-05"),
    ("2026-09-06 04:00:00.000000", "2026-09-06"),
    ("2026-04-05 02:59:59.999999", "2026-04-04"),
    ("2026-04-05 03:30:00.000000", "2026-04-04"),
    ("2026-04-05 04:00:00.000000", "2026-04-05"),
])]
#[case::kathmandu("Asia/Kathmandu", &[
    ("2026-03-08 18:14:59.999999", "2026-03-08"),
    ("2026-03-08 18:15:00.000000", "2026-03-09"),
])]
#[tokio::test]
async fn a_day_starts_at_midnight_there(#[case] zone: &str, #[case] times: &[(&str, &str)]) {
    let stats = Stats::with(&[("TZ", zone)]).await;
    stats.sql(PRODUCTS).await;
    stats.sql(spool(1, 1000)).await;

    for (ended, day) in times {
        stats.sql("DELETE FROM print_job").await;
        stats
            .sql(job(1, 1, Some(ended), "NULL, 5, NULL, NULL"))
            .await;
        // Alone, and in the middle of a range.
        let alone = stats.get(&format!("?from={day}&to={day}&group=day")).await;
        assert_eq!(used(&alone), [((*day).to_owned(), 5, true)], "{ended}");
        let within = stats.get("?from=2026-03-01&to=2026-11-30&group=day").await;
        assert_eq!(used(&within), [((*day).to_owned(), 5, true)], "{ended}");
    }
}

// --- The range ---------------------------------------------------------------------------------

#[tokio::test]
async fn the_range_is_12_months_up_to_today_unless_it_is_given() {
    let stats = Stats::new().await;
    let this_month = "SELECT date('now', 'start of month')";
    let first = "SELECT date('now', 'start of month', '-11 months')";
    let today = "SELECT date('now')";

    let (found, day) = loop {
        let before = stats.server.value(today).await.unwrap();
        let found = stats.get("").await;
        if stats.server.value(today).await.unwrap() == before {
            break (found, before);
        }
    };

    let first = stats.server.value(first).await.unwrap();
    assert_eq!(found["from"], first);
    assert_eq!(found["to"], day);
    assert_eq!(found["group"], "month");
    assert_eq!(starts(&found).len(), 12);
    assert_eq!(starts(&found)[0], first);
    let last = stats.server.value(this_month).await.unwrap();
    assert_eq!(starts(&found)[11], last);
}

#[tokio::test]
async fn every_period_that_the_range_touches_is_listed() {
    let stats = Stats::new().await;

    for (query, expected) in [
        (
            "?from=2026-01-31&to=2026-03-01",
            vec!["2026-01-01", "2026-02-01", "2026-03-01"],
        ),
        // Without a first day, it is the first of the month 11 months before.
        (
            "?to=2024-02-29&group=month",
            vec![
                "2023-03-01",
                "2023-04-01",
                "2023-05-01",
                "2023-06-01",
                "2023-07-01",
                "2023-08-01",
                "2023-09-01",
                "2023-10-01",
                "2023-11-01",
                "2023-12-01",
                "2024-01-01",
                "2024-02-01",
            ],
        ),
        (
            "?from=2026-01-01&to=2026-01-12&group=week",
            vec!["2025-12-29", "2026-01-05", "2026-01-12"],
        ),
        (
            "?from=2024-02-28&to=2024-03-01&group=day",
            vec!["2024-02-28", "2024-02-29", "2024-03-01"],
        ),
        (
            "?from=2026-01-01&to=2026-01-01&group=day",
            vec!["2026-01-01"],
        ),
        // The last one counts.
        (
            "?group=year&from=x&from=2026-01-01&to=2026-01-01&group=month",
            vec!["2026-01-01"],
        ),
        // The other ways to write a day: a time at midnight, and seconds or milliseconds
        // since 1970.
        (
            "?from=2026-01-01T00:00&to=2026-01-01%2000:00:00Z&group=day",
            vec!["2026-01-01"],
        ),
        (
            "?from=1767225600&to=1767225600000&group=day",
            vec!["2026-01-01"],
        ),
    ] {
        assert_eq!(starts(&stats.get(query).await), expected, "{query}");
    }
    // As long as is allowed.
    let longest = stats.get("?from=2016-01-01&to=2026-01-08&group=day").await;
    assert_eq!(starts(&longest).len(), 3661);
}

#[tokio::test]
async fn it_says_what_is_wrong_with_the_range() {
    let stats = Stats::new().await;
    let mut answers = Vec::new();

    for query in [
        "?from=2026-03-01&to=2026-02-28",
        "?from=2016-01-01&to=2026-01-09",
        "?from=9999-12-31",
        "?group=year",
        "?group=",
        "?from=",
        "?from=yesterday",
        "?from=2026-02-30",
        "?from=2026-13-01",
        "?from=2026-1-1",
        "?from=01/02/2026",
        "?from=2026-01-01T12:00",
        "?from=2026-01-01T25:00",
        "?from=2026-01-01x",
        "?from=1767225601",
        "?group=Day&to=tomorrow&from=yesterday",
    ] {
        let answer = stats.ask(query).await;
        assert_eq!(answer.status, 422, "{query}: {}", answer.text);
        answers.push(json!({ "query": query, "answer": answer.json() }));
    }

    assert_json_snapshot!(answers);
}

// --- Who may read them -------------------------------------------------------------------------

#[tokio::test]
async fn everyone_but_a_scanner_reads_the_stats() {
    let stats = Stats::with(&[("ADMIN_TOKEN", "an-admin-token")]).await;
    let server = &stats.server;
    server.store_device_token("rcd_scanner").await;

    for role in ["editor", "admin"] {
        server.machine_token(role).await;
    }
    for token in [
        "rcm_viewer-token",
        "rcm_editor-token",
        "rcm_admin-token",
        "an-admin-token",
    ] {
        let answer = send(server.get(STATS).bearer_auth(token)).await;
        assert_eq!(answer.status, 200, "{token}");
    }
    for role in ["viewer", "editor", "admin"] {
        let session = server.session(role).await;
        let answer = send(server.get(STATS).header("Cookie", cookie(&session))).await;
        assert_eq!(answer.status, 200, "{role}");
    }
    let scanner = send(server.get(STATS).bearer_auth("rcd_scanner")).await;
    assert_eq!(scanner.status, 403);
    // Nobody is told what is wrong with the range before they may read.
    let nobody = send(server.get(&format!("{STATS}?from=x"))).await;
    assert_eq!(nobody.status, 401);
    let head = server.request(Method::HEAD, STATS);
    let head = send(head.bearer_auth(&stats.viewer)).await;
    assert_eq!((head.status, head.header("allow")), (405, Some("GET")));
}
