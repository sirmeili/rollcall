//! What the print jobs that a printer reports do to the request marked Next to print on it, over
//! MQTT from the fake printer: the captured prints of a P1S played back.
//!
//! - A job that starts on a marked printer belongs to that request's current attempt, and moves
//!   it to Printing. The requester is told the first time in an attempt.
//! - When a job of a Printing request ends, it is Done once its finished jobs reach the job count.
//!   Otherwise it stays Printing while another of its jobs runs, or goes back to Queued (or
//!   Waiting on Filament), still marked. A failed job never fails the request.
//! - Each finished job takes its share of the holds. What each job used is worked out at its end.

mod support;

use insta::assert_snapshot;
use reqwest::Method;
use serde_json::{Value, json};
use support::answer::send;
use support::fake_broker::FakeBroker;
use support::fake_mail::FakeMail;
use support::print_jobs::{PRINT_JOBS, state};
use support::printers::{
    CURRENT_JOBS, Watched, capture, eventually, failed_print, finished_print, first, hex_uid,
    without_ams,
};
use support::requests::{Desk, QUEUED, WAITING, request};
use support::server::Server;
use support::shelf::done;

/// Print requests and stock from seeds/requests.sql, with the Requester rita. Printer 1 is the
/// P1S and printer 2 the X1. Emails go to `mail`.
struct Shop {
    desk: Desk,
    mail: FakeMail,
    admin: String,
}

impl Shop {
    async fn open() -> Self {
        let mail = FakeMail::start();
        let settings = [
            &mail.settings()[..],
            &[("PUBLIC_URL", "https://rollcall.example.com")],
        ]
        .concat();
        let desk = Desk::on(Server::start_with(&settings)).await;
        // Only the moves that printers make are told here.
        desk.sql(
            "UPDATE user SET email = username || '@example.com';
             INSERT INTO notification_choice (user_id, kind, channel, \"on\")
             SELECT id, 'new_request', 'email', 0 FROM user",
        )
        .await;
        let admin = desk.shelf.server.machine_token("admin").await;
        Self { desk, mail, admin }
    }

    fn server(&self) -> &Server {
        &self.desk.shelf.server
    }

    /// Point a printer of the seeds at a fake broker of its own.
    async fn watch<'a>(&'a self, broker: &'a FakeBroker, printer: i64) -> Watched<'a> {
        let serial = format!("TEST000{printer}");
        Watched::moved_here(self.server(), &self.admin, broker, printer, &serial).await
    }

    /// A request of rita's for black, approved with these grams: Queued.
    async fn queued(&self, grams: i64) -> i64 {
        let id = self.desk.submitted(json!({})).await;
        let approved = self.desk.approved(id, &[grams]).await;
        assert_eq!(approved["status"], QUEUED, "{approved}");
        id
    }

    async fn mark(&self, id: i64, printer: i64, jobs: i64, seen: &str) -> Value {
        let body = json!({"from_status": seen, "printer_id": printer, "job_count": jobs});
        let path = format!("/{id}/next-to-print");
        done(
            self.desk
                .ask(&self.desk.editor, Method::POST, &path, &body)
                .await,
        )
    }

    async fn seen(&self, id: i64) -> Value {
        self.desk.seen(&self.desk.editor, id).await
    }

    /// The request once `ready` is content with it.
    async fn once(&self, id: i64, ready: impl Fn(&Value) -> bool) -> Value {
        eventually("the request", || async {
            let request = self.seen(id).await;
            ready(&request).then_some(request)
        })
        .await
    }

    /// The request once its current attempt has jobs with these results, newest first.
    async fn with_results(&self, id: i64, expected: &[Option<&str>]) -> Value {
        let expected = json!(expected);
        self.once(id, |request| {
            let results: Vec<Value> = jobs_of(request)
                .iter()
                .map(|job| job["result"].clone())
                .collect();
            json!(results) == expected
        })
        .await
    }

    /// The subjects of the emails since the last time, once they have had time to arrive.
    async fn told(&self, since: &mut usize) -> Vec<String> {
        tokio::time::sleep(std::time::Duration::from_millis(500)).await;
        let emails = self.mail.emails();
        let new: Vec<String> = emails[*since..]
            .iter()
            .map(|email| email.subject())
            .collect();
        *since = emails.len();
        new
    }

    /// The emails so far, once those of earlier moves have had time to arrive.
    async fn emails_so_far(&self) -> usize {
        tokio::time::sleep(std::time::Duration::from_millis(500)).await;
        self.mail.emails().len()
    }
}

/// The current attempt's print jobs, newest first.
fn jobs_of(request: &Value) -> Vec<Value> {
    request["print_jobs"][0]["jobs"]
        .as_array()
        .cloned()
        .unwrap_or_default()
}

/// Its jobs, newest first: the printer and result of each.
fn results(request: &Value) -> Value {
    let jobs = jobs_of(request);
    json!(
        jobs.iter()
            .map(|job| json!([job["printer_name"], job["result"]]))
            .collect::<Vec<_>>()
    )
}

/// `finished of job_count printed, failed`, or nothing.
fn progress(request: &Value) -> Value {
    let progress = &request["progress"];
    if progress.is_null() {
        return Value::Null;
    }
    json!([
        progress["finished"],
        progress["failed"],
        progress["job_count"]
    ])
}

/// Its status changes, oldest first: from, to, whether automatic, and the printer.
fn moves(request: &Value) -> Vec<Value> {
    let history = request["history"].as_array().unwrap().iter().rev();
    let changes = history.filter(|entry| entry["kind"] == "status_changed");
    changes
        .map(|entry| {
            json!([
                entry["from_value"],
                entry["to_value"],
                entry["automatic"],
                entry["printer_name"]
            ])
        })
        .collect()
}

fn marks(request: &Value) -> Vec<Value> {
    let marks = request["next_to_print"].as_array().unwrap();
    marks
        .iter()
        .map(|mark| mark["printer_name"].clone())
        .collect()
}

fn held(request: &Value) -> Vec<Value> {
    let holds = request["choices"][0]["holds"].as_array().unwrap();
    holds.iter().map(|hold| hold["grams"].clone()).collect()
}

fn whole(print: (Vec<String>, Vec<String>)) -> Vec<String> {
    [print.0, print.1].concat()
}

#[tokio::test]
async fn a_job_that_starts_on_a_marked_printer_moves_its_request_to_printing() {
    let shop = Shop::open().await;
    let broker = FakeBroker::start();
    let p1s = shop.watch(&broker, 1).await;
    let id = shop.queued(100).await;
    shop.mark(id, 1, 1, QUEUED).await;

    p1s.play(&finished_print("2000000001").0);

    let shown = shop.with_results(id, &[None]).await;
    assert_eq!(shown["status"], "printing");
    assert_eq!(
        moves(&shown).last().unwrap(),
        &json!(["queued", "printing", true, "P1S"])
    );
    assert_eq!(
        (results(&shown), progress(&shown)),
        (json!([["P1S", null]]), json!([0, 0, 1]))
    );
    // Still marked, so that a retry is linked by itself.
    assert_eq!(marks(&shown), [json!("P1S")]);
}

#[tokio::test]
async fn a_job_on_a_printer_that_isnt_marked_belongs_to_no_request() {
    let shop = Shop::open().await;
    let (broker, other) = (FakeBroker::start(), FakeBroker::start());
    let p1s = shop.watch(&broker, 1).await;
    let _x1 = shop.watch(&other, 2).await;
    let id = shop.queued(100).await;
    shop.mark(id, 2, 1, QUEUED).await;

    p1s.play(&whole(finished_print("2000000001")));

    let finished = "SELECT result FROM print_job";
    support::printers::until_stored(shop.server(), finished, "finished").await;
    let shown = shop.seen(id).await;
    assert_eq!(
        json!([shown["status"], results(&shown), progress(&shown)]),
        json!(["queued", [], null])
    );
}

#[tokio::test]
async fn the_request_is_done_once_as_many_jobs_as_its_count_have_finished() {
    let shop = Shop::open().await;
    let broker = FakeBroker::start();
    let p1s = shop.watch(&broker, 1).await;
    let id = shop.queued(300).await;
    shop.mark(id, 1, 2, QUEUED).await;
    let mut emails = shop.emails_so_far().await;
    let (first_start, first_end) = finished_print("2000000001");
    let (second_start, second_end) = finished_print("2000000002");

    p1s.play(&first_start);
    let printing = shop.with_results(id, &[None]).await;
    p1s.play(&first_end);
    let between = shop.with_results(id, &[Some("finished")]).await;
    p1s.play(&second_start);
    p1s.play(&second_end);
    let done = shop
        .with_results(id, &[Some("finished"), Some("finished")])
        .await;

    let statuses = [&printing, &between, &done].map(|request| request["status"].clone());
    assert_eq!(json!(statuses), json!(["printing", "queued", "done"]));
    assert_eq!(
        (progress(&between), marks(&between)),
        (json!([1, 0, 2]), vec![json!("P1S")])
    );
    assert_eq!(progress(&done), json!([2, 0, 2]));
    assert_eq!(
        moves(&done)[moves(&done).len() - 4..],
        [
            json!(["queued", "printing", true, "P1S"]),
            json!(["printing", "queued", true, "P1S"]),
            json!(["queued", "printing", true, "P1S"]),
            json!(["printing", "done", true, "P1S"]),
        ]
    );
    // Done let go of the holds, and of the mark.
    assert_eq!((held(&done), marks(&done)), (vec![], vec![]));
    // Told when it first printed, and when it was done.
    assert_eq!(
        shop.told(&mut emails).await,
        [
            "Your print request is printing: Lamp",
            "Your print is done: Lamp"
        ]
    );
    assert_snapshot!(state(&shop.desk, id).await);
}

#[tokio::test]
async fn a_failed_job_sends_the_request_back_to_queued_still_marked_and_tells_no_one() {
    let shop = Shop::open().await;
    let broker = FakeBroker::start();
    let p1s = shop.watch(&broker, 1).await;
    let id = shop.queued(300).await;
    shop.mark(id, 1, 1, QUEUED).await;
    let (start, end) = failed_print("3000000001");
    p1s.play(&start);
    shop.with_results(id, &[None]).await;
    let mut emails = shop.emails_so_far().await;
    shop.told(&mut emails).await;

    p1s.play(&end);

    let shown = shop.with_results(id, &[Some("failed")]).await;
    assert_eq!(shown["status"], "queued");
    assert_eq!(
        (progress(&shown), marks(&shown), held(&shown)),
        (json!([0, 1, 1]), vec![json!("P1S")], vec![json!(300)])
    );
    assert_eq!(shop.told(&mut emails).await, Vec::<String>::new());
}

#[tokio::test]
async fn the_retry_after_a_failed_job_is_linked_by_itself_and_only_done_is_told() {
    let shop = Shop::open().await;
    let broker = FakeBroker::start();
    let p1s = shop.watch(&broker, 1).await;
    let id = shop.queued(100).await;
    shop.mark(id, 1, 1, QUEUED).await;
    p1s.play(&whole(failed_print("3000000001")));
    shop.with_results(id, &[Some("failed")]).await;
    let mut emails = shop.emails_so_far().await;
    shop.told(&mut emails).await;
    let (start, end) = finished_print("2000000003");

    p1s.play(&start);
    let printing = shop.with_results(id, &[None, Some("failed")]).await;
    p1s.play(&end);

    let done = shop
        .with_results(id, &[Some("finished"), Some("failed")])
        .await;
    assert_eq!(
        (&printing["status"], &done["status"]),
        (&json!("printing"), &json!("done"))
    );
    assert_eq!(progress(&done), json!([1, 1, 1]));
    assert_eq!(shop.told(&mut emails).await, ["Your print is done: Lamp"]);
}

#[tokio::test]
async fn a_job_whose_end_was_never_heard_sends_the_request_back_to_queued() {
    let shop = Shop::open().await;
    let broker = FakeBroker::start();
    let p1s = shop.watch(&broker, 1).await;
    let id = shop.queued(100).await;
    shop.mark(id, 1, 2, QUEUED).await;
    p1s.play(&finished_print("2000000001").0);
    shop.with_results(id, &[None]).await;

    // The next job's reports from its PREPARE on: the first's end was never reported.
    p1s.play(&finished_print("2000000002").1);

    let shown = shop
        .with_results(id, &[Some("finished"), Some("end_not_seen")])
        .await;
    assert_eq!(
        json!([shown["status"], progress(&shown)]),
        json!(["queued", [1, 0, 2]])
    );
}

#[tokio::test]
async fn two_printers_work_through_one_request() {
    let shop = Shop::open().await;
    let (broker, other) = (FakeBroker::start(), FakeBroker::start());
    let p1s = shop.watch(&broker, 1).await;
    let x1 = shop.watch(&other, 2).await;
    let id = shop.queued(100).await;
    shop.mark(id, 1, 2, QUEUED).await;
    shop.mark(id, 2, 2, "queued").await;
    let (p1s_start, p1s_end) = finished_print("2000000001");
    let (x1_start, x1_end) = finished_print("3000000001");

    p1s.play(&p1s_start);
    shop.with_results(id, &[None]).await;
    x1.play(&x1_start);
    shop.with_results(id, &[None, None]).await;
    p1s.play(&p1s_end);
    let one_left = shop
        .once(id, |request| progress(request) == json!([1, 0, 2]))
        .await;
    x1.play(&x1_end);

    let done = shop.once(id, |request| request["status"] == "done").await;
    assert_eq!(one_left["status"], "printing");
    let mut seen: Vec<String> = jobs_of(&one_left)
        .iter()
        .map(|job| format!("{} {}", job["printer_name"], job["result"]))
        .collect();
    seen.sort();
    assert_eq!(seen, ["\"P1S\" \"finished\"", "\"X1\" null"]);
    assert_eq!(progress(&done), json!([2, 0, 2]));
    let automatic: Vec<Value> = moves(&done)
        .into_iter()
        .filter(|it| it[2] == true)
        .collect();
    assert_eq!(
        automatic[automatic.len() - 2..],
        [
            json!(["queued", "printing", true, "P1S"]),
            json!(["printing", "done", true, "X1"])
        ]
    );
}

#[tokio::test]
async fn a_failed_job_keeps_the_request_printing_while_another_of_its_jobs_runs() {
    let shop = Shop::open().await;
    let (broker, other) = (FakeBroker::start(), FakeBroker::start());
    let p1s = shop.watch(&broker, 1).await;
    let x1 = shop.watch(&other, 2).await;
    let id = shop.queued(100).await;
    shop.mark(id, 1, 2, QUEUED).await;
    shop.mark(id, 2, 2, QUEUED).await;
    let (start, end) = failed_print("3000000001");

    p1s.play(&start);
    shop.with_results(id, &[None]).await;
    x1.play(&finished_print("2000000001").0);
    shop.with_results(id, &[None, None]).await;
    p1s.play(&end);

    let shown = shop
        .once(id, |request| progress(request) == json!([0, 1, 2]))
        .await;
    assert_eq!(shown["status"], "printing");
}

#[tokio::test]
async fn a_started_request_waiting_on_filament_is_moved_to_printing_by_its_job() {
    let shop = Shop::open().await;
    let (broker, other) = (FakeBroker::start(), FakeBroker::start());
    let p1s = shop.watch(&broker, 1).await;
    let x1 = shop.watch(&other, 2).await;
    let id = shop.queued(100).await;
    shop.mark(id, 1, 1, QUEUED).await;
    p1s.play(&whole(failed_print("3000000001")));
    shop.with_results(id, &[Some("failed")]).await;
    shop.desk.put_in(id, WAITING).await;
    let mut emails = shop.emails_so_far().await;
    shop.told(&mut emails).await;

    shop.mark(id, 2, 1, WAITING).await;
    // Without the AMS, whose stock would let the request queue first.
    x1.play(&without_ams(&finished_print("2000000001").0));

    let shown = shop.with_results(id, &[None, Some("failed")]).await;
    assert_eq!(shown["status"], "printing");
    assert_eq!(
        moves(&shown).last().unwrap(),
        &json!(["waiting_on_filament", "printing", true, "X1"])
    );
    // It was Printing before in this attempt, so nobody is told.
    assert_eq!(shop.told(&mut emails).await, Vec::<String>::new());
}

#[tokio::test]
async fn the_job_count_can_be_lowered_to_more_than_the_jobs_finished() {
    let shop = Shop::open().await;
    let broker = FakeBroker::start();
    let p1s = shop.watch(&broker, 1).await;
    let id = shop.queued(100).await;
    shop.mark(id, 1, 3, QUEUED).await;
    p1s.play(&whole(finished_print("2000000001")));
    shop.with_results(id, &[Some("finished")]).await;

    let body = json!({"from_status": QUEUED, "job_count": 2});
    let path = format!("/{id}/job-count");
    let lowered = shop
        .desk
        .ask(&shop.desk.editor, Method::PUT, &path, &body)
        .await;

    let lowered = done(lowered);
    assert_eq!(
        json!([lowered["status"], progress(&lowered)]),
        json!(["queued", [1, 0, 2]])
    );
}

#[tokio::test]
async fn a_new_attempt_has_its_own_jobs() {
    let shop = Shop::open().await;
    let broker = FakeBroker::start();
    let p1s = shop.watch(&broker, 1).await;
    let id = shop.queued(100).await;
    shop.mark(id, 1, 1, QUEUED).await;
    let (start, end) = failed_print("3000000001");
    p1s.play(&start);
    shop.with_results(id, &[None]).await;
    shop.desk
        .moved(id, "printing", "failed", json!({"note": ""}))
        .await;
    p1s.play(&end);
    support::printers::until_stored(shop.server(), "SELECT result FROM print_job", "failed").await;
    let grams = shop.desk.grams(id, &[10]).await;

    shop.desk
        .moved(id, "failed", QUEUED, json!({"note": "", "grams": grams}))
        .await;

    let shown = shop.seen(id).await;
    let attempts: Vec<Value> = shown["print_jobs"]
        .as_array()
        .unwrap()
        .iter()
        .map(|attempt| {
            json!([
                attempt["attempt"],
                attempt["jobs"].as_array().unwrap().len()
            ])
        })
        .collect();
    assert_eq!(
        (&shown["attempt"], progress(&shown)),
        (&json!(2), Value::Null)
    );
    assert_eq!(attempts, [json!([2, 0]), json!([1, 1])]);
}

#[tokio::test]
async fn the_requester_sees_the_jobs_and_progress_of_their_request() {
    let shop = Shop::open().await;
    let broker = FakeBroker::start();
    let p1s = shop.watch(&broker, 1).await;
    let id = shop.queued(100).await;
    shop.mark(id, 1, 2, QUEUED).await;
    p1s.play(&whole(finished_print("2000000001")));
    shop.with_results(id, &[Some("finished")]).await;

    let shown = shop.desk.seen(&shop.desk.rita, id).await;
    let listed = done(shop.desk.get(&shop.desk.rita, "").await);

    assert_eq!(
        (results(&shown), progress(&shown)),
        (json!([["P1S", "finished"]]), json!([1, 0, 2]))
    );
    let row = &listed[0];
    assert_eq!((&row["id"], progress(row)), (&json!(id), json!([1, 0, 2])));
}

// --- Holds ---------------------------------------------------------------------------------------

#[tokio::test]
async fn each_finished_job_takes_its_share_of_the_holds() {
    let shop = Shop::open().await;
    let broker = FakeBroker::start();
    let p1s = shop.watch(&broker, 1).await;
    let id = shop.queued(100).await;
    shop.mark(id, 1, 3, QUEUED).await;

    p1s.play(&whole(finished_print("2000000001")));
    let first = shop.with_results(id, &[Some("finished")]).await;
    p1s.play(&whole(finished_print("2000000002")));
    let second = shop
        .with_results(id, &[Some("finished"), Some("finished")])
        .await;

    // 100 g over 3 jobs: 34 g a job, rounded up.
    let short = |request: &Value| request["choices"][0]["short_g"].clone();
    assert_eq!(
        json!([first["status"], held(&first), short(&first)]),
        json!(["queued", [66], 0])
    );
    assert_eq!(
        json!([second["status"], held(&second), short(&second)]),
        json!(["queued", [32], 0])
    );
}

/// Play a finished job of its own, and wait until the request has so many finished jobs.
async fn finish(shop: &Shop, printer: &Watched<'_>, id: i64, task: &str, count: usize) -> Value {
    printer.play(&whole(finished_print(task)));
    shop.with_results(id, &vec![Some("finished"); count]).await
}

#[tokio::test]
async fn a_new_job_count_sets_the_share_anew() {
    let shop = Shop::open().await;
    let broker = FakeBroker::start();
    let p1s = shop.watch(&broker, 1).await;
    let id = shop.queued(100).await;
    shop.mark(id, 1, 2, QUEUED).await;
    finish(&shop, &p1s, id, "2000000001", 1).await;

    let body = json!({"from_status": QUEUED, "job_count": 4});
    let path = format!("/{id}/job-count");
    let changed = done(
        shop.desk
            .ask(&shop.desk.editor, Method::PUT, &path, &body)
            .await,
    );
    let second = finish(&shop, &p1s, id, "2000000002", 2).await;
    let third = finish(&shop, &p1s, id, "2000000003", 3).await;
    let finished = finish(&shop, &p1s, id, "2000000004", 4).await;

    assert_eq!(held(&changed), [json!(50)]);
    // The 50 g left over the 3 jobs still to print: 17 g a job.
    assert_eq!(
        (held(&second), held(&third)),
        (vec![json!(33)], vec![json!(16)])
    );
    // Done lets go of the rest.
    assert_eq!(
        (&finished["status"], held(&finished)),
        (&json!("done"), vec![])
    );
}

#[tokio::test]
async fn a_hold_changed_by_hand_between_jobs_is_shared_by_the_jobs_left() {
    let shop = Shop::open().await;
    let broker = FakeBroker::start();
    let p1s = shop.watch(&broker, 1).await;
    let id = shop.queued(100).await;
    shop.mark(id, 1, 3, QUEUED).await;
    let between = finish(&shop, &p1s, id, "2000000001", 1).await;
    let hold = &between["choices"][0]["holds"][0];
    let body = json!({"from_status": QUEUED, "spool_id": hold["spool_id"], "grams": 70});
    let path = format!("/{id}/holds/{}", hold["id"]);
    done(
        shop.desk
            .ask(&shop.desk.admin, Method::PUT, &path, &body)
            .await,
    );

    let second = finish(&shop, &p1s, id, "2000000002", 2).await;

    // The new 70 g hold over the 2 jobs still to print: 35 g a job.
    assert_eq!(held(&second), [json!(35)]);
}

#[tokio::test]
async fn a_failed_job_or_one_whose_end_was_never_heard_leaves_the_holds() {
    let shop = Shop::open().await;
    let broker = FakeBroker::start();
    let p1s = shop.watch(&broker, 1).await;
    let id = shop.queued(100).await;
    shop.mark(id, 1, 2, QUEUED).await;

    p1s.play(&whole(failed_print("3000000001")));
    let failed = shop.with_results(id, &[Some("failed")]).await;
    p1s.play(&finished_print("2000000001").0);
    p1s.play(&finished_print("2000000002").1);
    let shown = shop
        .with_results(
            id,
            &[Some("finished"), Some("end_not_seen"), Some("failed")],
        )
        .await;

    assert_eq!(
        (&failed["status"], held(&failed)),
        (&json!("queued"), vec![json!(100)])
    );
    // Only the job that finished took its share, 50 g.
    assert_eq!(
        (&shown["status"], held(&shown)),
        (&json!("queued"), vec![json!(50)])
    );
}

async fn set_grams_left(shop: &Shop, spool: &Value, grams: i64) {
    let body = json!({"net_weight_g": 1000, "grams_left_g": grams});
    let path = format!("/api/v1/spools/{spool}");
    let request = shop
        .server()
        .request(Method::PATCH, &path)
        .bearer_auth(&shop.admin);
    done(send(request.json(&body)).await);
}

#[tokio::test]
async fn a_failed_job_that_used_the_filament_sends_the_request_to_wait_for_more() {
    let shop = Shop::open().await;
    let broker = FakeBroker::start();
    let p1s = shop.watch(&broker, 1).await;
    // Spool 1, with 300 g, is the only black.
    shop.desk.sql("DELETE FROM spool WHERE id = 2").await;
    let id = shop.queued(300).await;
    shop.mark(id, 1, 1, QUEUED).await;
    let spool = shop.seen(id).await["choices"][0]["holds"][0]["spool_id"].clone();
    let (start, end) = failed_print("3000000001");
    // Without the AMS, whose black trays would be more black to hold.
    p1s.play(&without_ams(&start));
    shop.with_results(id, &[None]).await;
    // The failed print used all but 250 g of the spool.
    set_grams_left(&shop, &spool, 250).await;

    p1s.play(&without_ams(&end));

    let waiting = shop.with_results(id, &[Some("failed")]).await;
    let short = waiting["choices"][0]["short_g"].clone();
    assert_eq!(
        json!([
            waiting["status"],
            held(&waiting),
            short,
            waiting["history"][0]["printer_name"]
        ]),
        json!(["waiting_on_filament", [300], 50, "P1S"])
    );
    assert_eq!(marks(&waiting), [json!("P1S")]);
    set_grams_left(&shop, &spool, 1000).await;
    assert_eq!(shop.seen(id).await["status"], "queued");
}

#[tokio::test]
async fn a_request_between_jobs_waits_for_filament_once_its_holds_cannot_be_covered() {
    let shop = Shop::open().await;
    let broker = FakeBroker::start();
    let p1s = shop.watch(&broker, 1).await;
    // Spool 1, with 300 g, is the only black.
    shop.desk.sql("DELETE FROM spool WHERE id = 2").await;
    let id = shop.queued(300).await;
    shop.mark(id, 1, 2, QUEUED).await;
    // Without the AMS, whose black trays would be more black to hold.
    p1s.play(&without_ams(&whole(finished_print("2000000001"))));
    let between = shop.with_results(id, &[Some("finished")]).await;
    let spool = between["choices"][0]["holds"][0]["spool_id"].clone();

    // The 150 g still held is no longer on the spool.
    set_grams_left(&shop, &spool, 100).await;
    let waiting = shop.seen(id).await;
    set_grams_left(&shop, &spool, 150).await;
    let again = shop.seen(id).await;

    let short = |request: &Value| request["choices"][0]["short_g"].clone();
    assert_eq!(
        json!([waiting["status"], held(&waiting), short(&waiting)]),
        json!(["waiting_on_filament", [150], 50])
    );
    assert_eq!(
        json!([again["status"], short(&again)]),
        json!(["queued", 0])
    );
}

// --- The Printer page ----------------------------------------------------------------------------

async fn printer_page(shop: &Shop) -> Vec<Value> {
    let request = shop.server().get(CURRENT_JOBS);
    let answer = send(request.header("Cookie", support::callers::cookie(&shop.desk.editor))).await;
    assert_eq!(answer.status, 200, "{}", answer.text);
    answer.json().as_array().unwrap().clone()
}

#[tokio::test]
async fn each_printer_shows_its_next_to_print_and_the_request_of_its_job() {
    let shop = Shop::open().await;
    let (broker, other) = (FakeBroker::start(), FakeBroker::start());
    let p1s = shop.watch(&broker, 1).await;
    let x1 = shop.watch(&other, 2).await;
    let id = shop.queued(100).await;
    shop.mark(id, 1, 2, QUEUED).await;
    let marked = printer_page(&shop).await;

    p1s.play(&whole(finished_print("2000000001")));
    p1s.play(&finished_print("2000000002").0);
    x1.play(&finished_print("3000000001").0);
    shop.with_results(id, &[None, Some("finished")]).await;
    let x1_job = "SELECT count(*) FROM print_job WHERE printer_id = 2";
    support::printers::until_stored(shop.server(), x1_job, "1").await;
    p1s.settled().await;
    x1.settled().await;
    let printing = printer_page(&shop).await;

    let name_and = |page: &[Value], field: &str| -> Vec<Value> {
        page.iter()
            .map(|printer| json!([printer["name"], printer[field]]))
            .collect()
    };
    assert_eq!(
        name_and(&marked, "next_to_print"),
        [
            json!(["P1S", {"id": id, "title": "Lamp", "status": "queued", "progress": null}]),
            json!(["X1", null]),
        ]
    );
    let requests: Vec<Value> = printing
        .iter()
        .map(|printer| json!([printer["name"], printer["current_job"]["request"]]))
        .collect();
    let badge = json!({"id": id, "title": "Lamp", "status": "printing",
                       "progress": {"finished": 1, "failed": 0, "job_count": 2}});
    assert_eq!(requests, [json!(["P1S", badge]), json!(["X1", null])]);
    assert_eq!(printing[0]["next_to_print"]["progress"], badge["progress"]);
}

#[tokio::test]
async fn the_current_job_gives_its_print_job_to_link_it() {
    let shop = Shop::open().await;
    let broker = FakeBroker::start();
    let x1 = shop.watch(&broker, 2).await;
    let id = shop.queued(100).await;
    x1.play(&finished_print("3000000001").0);
    let job = "SELECT count(*) FROM print_job";
    support::printers::until_stored(shop.server(), job, "1").await;
    x1.settled().await;
    let before = printer_page(&shop).await[1]["current_job"].clone();
    let running = shop.server().count("SELECT id FROM print_job").await;

    let body = json!({"from_status": QUEUED, "print_job_id": before["id"]});
    let path = format!("/{id}/print-jobs");
    done(
        shop.desk
            .ask(&shop.desk.editor, Method::POST, &path, &body)
            .await,
    );

    assert_eq!(
        (&before["id"], &before["request"]),
        (&json!(running), &Value::Null)
    );
    let after = printer_page(&shop).await[1]["current_job"].clone();
    assert_eq!(after["request"]["id"], id);
}

#[tokio::test]
async fn removing_a_printer_takes_its_mark_away() {
    let shop = Shop::open().await;
    let id = shop.queued(100).await;
    shop.mark(id, 1, 1, QUEUED).await;
    shop.mark(id, 2, 1, QUEUED).await;

    let request = shop.server().request(Method::DELETE, "/api/v1/printers/1");
    let removed = send(request.bearer_auth(&shop.admin)).await;

    assert_eq!(removed.status, 204, "{}", removed.text);
    assert_eq!(marks(&shop.seen(id).await), [json!("X1")]);
}

// --- What each job used ------------------------------------------------------------------------

/// Slot 1 in both captures: a gray PLA Basic roll at 78%.
const SLOT_1: &str = r#""id": "0", "state": 3, "remain": 78"#;
const SLOT_1_UID: &str = "redacted-29d0bfe171c7";
/// The same roll, as redacting named it in the stopped capture.
const STOPPED_SLOT_1_UID: &str = "redacted-014494ecc208";
/// Slot 3's roll, and a report that points the job at it.
const SLOT_3_UID: &str = "redacted-f50bfdbecda2";
const TO_SLOT_3: &str = r#"{"print": {"command": "push_status", "ams": {"tray_now": "3"}}}"#;

/// The reports with slot 1 at this percent. -1: the AMS doesn't know.
fn remain(lines: &[String], percent: i64) -> Vec<String> {
    let to = format!(r#""id": "0", "state": 3, "remain": {percent}"#);
    lines.iter().map(|line| line.replace(SLOT_1, &to)).collect()
}

/// The finished capture as a job of its own, with slot 1 at this percent from halfway on, long
/// after the job began to print from it.
fn dropping(task: &str, percent: i64) -> Vec<String> {
    let (start, end) = finished_print(task);
    let half = end.len() / 2;
    [start, end[..half].to_vec(), remain(&end[half..], percent)].concat()
}

/// The shop with Gray PLA, the product that the AMS matches slot 1's roll to, as product 10.
async fn gray_shop() -> Shop {
    let shop = Shop::open().await;
    shop.desk
        .sql(
            "INSERT INTO product (id, material_id, filament_type, color_rgba, display_name,
                                  low_stock_threshold, provisional, created_at)
             VALUES (10, 'GFA00', 'PLA', '8E9089FF', 'Gray PLA', 0, 0,
                     '2026-10-01 08:00:00.000000')",
        )
        .await;
    shop
}

/// An open 1 kg roll of a product, with so many grams left, and this tray UID.
async fn roll(shop: &Shop, id: i64, product: i64, left: Option<i64>, redacted_uid: &str) {
    let uid = if redacted_uid.is_empty() {
        "NULL".to_owned()
    } else {
        format!("'{}'", hex_uid(redacted_uid))
    };
    let left = left.map_or("NULL".to_owned(), |left| left.to_string());
    shop.desk
        .sql(format!(
            "INSERT INTO spool (id, tray_uid, product_id, state, received_at, opened_at,
                                net_weight_g, grams_left_g, created_at)
             VALUES ({id}, {uid}, {product}, 'open', '2026-11-01 08:00:00.000000',
                     '2026-11-01 08:00:00.000000', 1000, {left}, '2026-11-01 08:00:00.000000')"
        ))
        .await;
}

/// A request for Gray PLA holding 100 g of another roll, 30, marked on the P1S.
async fn linked(shop: &Shop, jobs: i64) -> i64 {
    roll(shop, 30, 10, Some(1000), "").await;
    let asked = request(json!({"choices": [{"product_id": 10}]}));
    let answer = shop
        .desk
        .ask(&shop.desk.rita, Method::POST, "", &asked)
        .await;
    let id = done(answer)["id"].as_i64().unwrap();
    let approved = shop.desk.approved(id, &[100]).await;
    assert_eq!(approved["status"], QUEUED, "{approved}");
    shop.mark(id, 1, jobs, QUEUED).await;
    id
}

/// What the job used of each spool, as the recent print jobs show it, once it has ended.
async fn usage(shop: &Shop) -> Vec<Value> {
    let editor = support::callers::cookie(&shop.desk.editor);
    eventually("the job's end", || async {
        let request = shop
            .server()
            .get(PRINT_JOBS)
            .header("Cookie", editor.clone());
        let jobs = send(request).await.json();
        let job = &jobs[0];
        if job["result"].is_null() {
            return None;
        }
        let slots = job["slots"].as_array().unwrap();
        let used = slots.iter().filter(|slot| !slot["usage"].is_null());
        let used = used.map(|slot| {
            let usage = &slot["usage"];
            json!([
                usage["spool_id"],
                usage["used_g"],
                usage["source"],
                usage["ams_g"],
                usage["estimate_g"]
            ])
        });
        Some(used.collect())
    })
    .await
}

async fn grams_left(shop: &Shop, spool: i64) -> Option<String> {
    let query = format!("SELECT grams_left_g FROM spool WHERE id = {spool}");
    shop.server().value(&query).await
}

#[tokio::test]
async fn a_job_of_no_request_uses_what_the_ams_measured() {
    let shop = gray_shop().await;
    let broker = FakeBroker::start();
    let p1s = shop.watch(&broker, 1).await;
    roll(&shop, 20, 10, Some(780), SLOT_1_UID).await;

    p1s.play(&dropping("2000000001", 75));

    // 78% to 75% of a 1 kg roll.
    assert_eq!(usage(&shop).await, [json!([20, 30, "ams", 30, null])]);
    // The AMS set 75% of 1 kg; what the job used didn't lower it again.
    assert_eq!(grams_left(&shop, 20).await.as_deref(), Some("750"));
}

#[tokio::test]
async fn a_job_of_no_request_counts_less_than_nothing_measured_as_nothing() {
    let shop = gray_shop().await;
    let broker = FakeBroker::start();
    let p1s = shop.watch(&broker, 1).await;
    roll(&shop, 20, 10, Some(780), SLOT_1_UID).await;

    p1s.play(&dropping("2000000001", 80));

    assert_eq!(usage(&shop).await, [json!([20, 0, "ams", -20, null])]);
    assert_eq!(grams_left(&shop, 20).await.as_deref(), Some("800"));
}

#[tokio::test]
async fn a_job_of_no_request_on_a_spool_the_ams_doesnt_measure_used_nobody_knows_what() {
    let shop = gray_shop().await;
    let broker = FakeBroker::start();
    let p1s = shop.watch(&broker, 1).await;
    roll(&shop, 20, 10, Some(500), SLOT_1_UID).await;

    p1s.play(&remain(&whole(finished_print("2000000001")), -1));

    assert_eq!(
        usage(&shop).await,
        [json!([20, null, "unknown", null, null])]
    );
    assert_eq!(grams_left(&shop, 20).await.as_deref(), Some("500"));
}

#[tokio::test]
async fn a_job_of_a_request_uses_its_estimate_beside_what_the_ams_measured() {
    let shop = gray_shop().await;
    let broker = FakeBroker::start();
    let p1s = shop.watch(&broker, 1).await;
    let id = linked(&shop, 2).await;
    // It prints from another roll of the product than the one held.
    roll(&shop, 20, 10, Some(780), SLOT_1_UID).await;

    p1s.play(&dropping("2000000001", 75));

    // 100 g held over 2 jobs: 50 g this job.
    assert_eq!(usage(&shop).await, [json!([20, 50, "estimate", 30, 50])]);
    // The AMS sets the used roll's grams left; the held roll's stay.
    let left = (grams_left(&shop, 20).await, grams_left(&shop, 30).await);
    assert_eq!(left, (Some("750".to_owned()), Some("1000".to_owned())));
    let shown = shop.seen(id).await;
    let usage = &jobs_of(&shown)[0]["usage"][0];
    assert_eq!(
        json!([usage["used_g"], usage["source"], usage["ams_g"]]),
        json!([50, "estimate", 30])
    );
}

#[tokio::test]
async fn a_job_of_a_request_uses_its_estimate_when_the_ams_saw_no_drop() {
    let shop = gray_shop().await;
    let broker = FakeBroker::start();
    let p1s = shop.watch(&broker, 1).await;
    linked(&shop, 2).await;
    roll(&shop, 20, 10, Some(780), SLOT_1_UID).await;

    p1s.play(&whole(finished_print("2000000001")));

    assert_eq!(usage(&shop).await, [json!([20, 50, "estimate", 0, 50])]);
    assert_eq!(grams_left(&shop, 20).await.as_deref(), Some("780"));
}

#[tokio::test]
async fn a_job_of_a_request_lowers_the_grams_left_of_a_spool_the_ams_doesnt_measure() {
    let shop = gray_shop().await;
    let broker = FakeBroker::start();
    let p1s = shop.watch(&broker, 1).await;
    linked(&shop, 2).await;
    roll(&shop, 20, 10, Some(500), SLOT_1_UID).await;

    p1s.play(&remain(&whole(finished_print("2000000001")), -1));

    assert_eq!(usage(&shop).await, [json!([20, 50, "estimate", null, 50])]);
    assert_eq!(grams_left(&shop, 20).await.as_deref(), Some("450"));
}

#[tokio::test]
async fn a_failed_jobs_estimate_is_as_much_as_it_printed() {
    let shop = gray_shop().await;
    let broker = FakeBroker::start();
    let p1s = shop.watch(&broker, 1).await;
    linked(&shop, 2).await;
    roll(&shop, 20, 10, Some(500), STOPPED_SLOT_1_UID).await;

    p1s.play(&remain(&whole(failed_print("3000000001")), -1));

    // Stopped at 80%: 80% of the job's 50 g.
    assert_eq!(usage(&shop).await, [json!([20, 40, "estimate", null, 40])]);
    assert_eq!(grams_left(&shop, 20).await.as_deref(), Some("460"));
}

#[tokio::test]
async fn an_estimate_is_shared_evenly_by_the_spools_of_the_product_that_the_job_used() {
    let shop = gray_shop().await;
    let broker = FakeBroker::start();
    let p1s = shop.watch(&broker, 1).await;
    linked(&shop, 2).await;
    roll(&shop, 20, 10, Some(500), SLOT_1_UID).await;
    // Slot 3's roll, known as another roll of Gray PLA.
    roll(&shop, 21, 10, Some(600), SLOT_3_UID).await;
    let (start, end) = finished_print("2000000001");
    let half = end.len() / 2;

    let reports = [
        start,
        end[..half].to_vec(),
        vec![TO_SLOT_3.to_owned()],
        end[half..].to_vec(),
    ];
    p1s.play(&remain(&reports.concat(), -1));

    let used = usage(&shop).await;
    let short: Vec<Value> = used.iter().map(|it| json!([it[0], it[1], it[2]])).collect();
    assert_eq!(
        short,
        [json!([20, 25, "estimate"]), json!([21, 25, "estimate"])]
    );
    // The AMS measures slot 3's roll, at 74% in the captures, so it sets its grams left.
    let left = (grams_left(&shop, 20).await, grams_left(&shop, 21).await);
    assert_eq!(left, (Some("475".to_owned()), Some("740".to_owned())));
}

#[tokio::test]
async fn a_requester_sees_the_jobs_of_their_request_without_grams() {
    let shop = gray_shop().await;
    let broker = FakeBroker::start();
    let p1s = shop.watch(&broker, 1).await;
    let id = linked(&shop, 2).await;
    roll(&shop, 20, 10, Some(780), SLOT_1_UID).await;

    p1s.play(&dropping("2000000001", 75));
    usage(&shop).await;

    let mine = &jobs_of(&shop.desk.seen(&shop.desk.rita, id).await)[0];
    assert_eq!(
        json!([mine["result"], mine["printer_name"], mine["usage"]]),
        json!(["finished", "P1S", null])
    );
    assert!(!mine["ended_at"].is_null());
    let staff = &jobs_of(&shop.seen(id).await)[0];
    assert_eq!(staff["usage"][0]["used_g"], 50);
    assert_eq!(shop.seen(id).await["can_correct_usage"], true);
    assert_eq!(
        shop.desk.seen(&shop.desk.rita, id).await["can_correct_usage"],
        false
    );
}

#[tokio::test]
async fn a_job_of_a_request_on_a_product_that_it_doesnt_hold_has_no_estimate() {
    let shop = gray_shop().await;
    let broker = FakeBroker::start();
    let p1s = shop.watch(&broker, 1).await;
    linked(&shop, 2).await;
    shop.desk
        .sql(
            "INSERT INTO product (id, material_id, filament_type, color_rgba, display_name,
                                  low_stock_threshold, provisional, created_at)
             VALUES (11, 'GFA00', 'PLA', 'FFFFFFFF', 'White', 0, 0, '2026-10-01 08:00:00.000000')",
        )
        .await;
    roll(&shop, 20, 11, Some(780), SLOT_1_UID).await;

    p1s.play(&dropping("2000000001", 75));

    assert_eq!(usage(&shop).await, [json!([20, 30, "ams", 30, null])]);
}

#[tokio::test]
async fn a_failed_job_whose_progress_was_never_heard_has_no_estimate() {
    let shop = gray_shop().await;
    let broker = FakeBroker::start();
    let p1s = shop.watch(&broker, 1).await;
    linked(&shop, 2).await;
    roll(&shop, 20, 10, Some(500), STOPPED_SLOT_1_UID).await;
    let (start, end) = failed_print("3000000001");
    let failed = first(&end, 0, "FAILED");
    p1s.play(&remain(&[start, end[..failed - 5].to_vec()].concat(), -1));
    support::printers::until_stored(shop.server(), "SELECT count(*) FROM print_job", "1").await;
    p1s.settled().await;

    // The link goes down mid-print: saving the printer again starts a new one.
    // It asks for a full report once it listens.
    let asked = || broker.on("device/TEST0001/request").len();
    let before = asked();
    let again = shop.watch(&broker, 1).await;
    eventually("the new link", || async {
        (asked() > before).then_some(())
    })
    .await;
    again.play(&remain(&end[failed..], -1));

    assert_eq!(
        usage(&shop).await,
        [json!([20, null, "unknown", null, null])]
    );
    assert_eq!(grams_left(&shop, 20).await.as_deref(), Some("500"));
}

#[tokio::test]
async fn a_job_on_a_spool_whose_grams_left_nobody_knows_leaves_them_unknown() {
    let shop = gray_shop().await;
    let broker = FakeBroker::start();
    let p1s = shop.watch(&broker, 1).await;
    linked(&shop, 2).await;
    roll(&shop, 20, 10, None, SLOT_1_UID).await;

    p1s.play(&remain(&whole(finished_print("2000000001")), -1));

    let used = usage(&shop).await;
    assert_eq!(json!([used[0][1], used[0][2]]), json!([50, "estimate"]));
    assert_eq!(grams_left(&shop, 20).await, None);
}

#[test]
fn the_captures_begin_with_the_job_before() {
    let paused = capture("p1s-print-paused");
    assert_eq!(first(&paused, 0, "FINISH"), 0);
}
