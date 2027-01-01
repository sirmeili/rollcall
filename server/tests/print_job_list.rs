//! The print jobs that the printers recorded, for the Printer page, and whose use each was.

mod support;

use insta::{assert_json_snapshot, assert_snapshot};
use reqwest::Method;
use serde_json::{Value, json};
use support::answer::{Answer, send};
use support::callers::cookie;
use support::print_jobs::{
    PRINT_JOBS, RUNNING, about_job, correct, link, print_job, queued, queued_on, use_grams,
};
use support::requests::{DONE, Desk, FAILED, QUEUED};
use support::server::Server;
use support::shelf::{done, refused, told};

const FINISHED: &str = "finished";
const PEOPLE: &str = "/api/v1/print-jobs/people";
const ADMIN_TOKEN: &str = "an-admin-token";

async fn listed(desk: &Desk, session: &str, query: &str) -> Answer {
    let request = desk.shelf.server.get(&format!("{PRINT_JOBS}{query}"));
    send(request.header("Cookie", cookie(session))).await
}

/// The IDs of the jobs in the list.
fn ids(answer: &Answer) -> Vec<i64> {
    let jobs = answer.json();
    let jobs = jobs.as_array().unwrap();
    jobs.iter().map(|job| job["id"].as_i64().unwrap()).collect()
}

/// Jobs 2 and 3 are in collections. Job 2's owner has no account any more.
async fn collect(desk: &Desk) {
    desk.sql(
        "INSERT INTO collection (id, name, owner_id, created_at) VALUES
             (1, 'Gifts', 3, '2026-11-01 08:00:00.000000'),
             (2, 'Old', NULL, '2026-11-01 08:00:00.000000');
         INSERT INTO collection_print_job (print_job_id, collection_id, put_in_at) VALUES
             (3, 1, '2026-11-06 08:00:00.000000'), (2, 2, '2026-11-06 08:00:00.000000')",
    )
    .await;
}

async fn set_person(desk: &Desk, job: i64, person: Value) -> Answer {
    let body = json!({ "user_id": person });
    about_job(desk, &desk.editor, &format!("/{job}/person"), &body).await
}

// --- The list ----------------------------------------------------------------------------------

/// With all that is known of each: what it used, and whose request or collection it is for.
#[tokio::test]
async fn the_print_jobs_are_listed() {
    let desk = queued(2).await;
    print_job(&desk, 1, FINISHED, &[(1, Some(-3)), (2, Some(12))]).await;
    print_job(&desk, 2, FAILED, &[]).await;
    print_job(&desk, 3, "end_not_seen", &[(5, None)]).await;
    print_job(&desk, 4, RUNNING, &[(2, None)]).await;
    print_job(&desk, 5, FINISHED, &[(1, None)]).await;
    print_job(&desk, 6, FINISHED, &[(1, Some(-3)), (2, Some(12))]).await;
    // A spool that the AMS didn't know, and one in an AMS HT. The printer is gone, and never
    // said what it printed.
    desk.sql(
        "INSERT INTO print_job_slot (print_job_id, ams_index, tray_index) VALUES (3, 128, 0);
         UPDATE print_job_slot SET ams_index = 1 WHERE print_job_id = 1 AND spool_id = 1;
         UPDATE print_job SET printer_id = NULL, printer_name = 'Old', name = NULL WHERE id = 2",
    )
    .await;
    collect(&desk).await;
    done(use_grams(&desk, 5, 1, 44).await);
    done(correct(&desk, 5, FAILED).await);
    done(link(&desk, 1, QUEUED, 1).await);
    done(set_person(&desk, 5, json!(4)).await);

    let answer = listed(&desk, &desk.editor, "").await;

    let hidden = ["corrected_at", "set_at"];
    assert_json_snapshot!(answer.json_without(&hidden));
}

/// The badge counts the jobs of the request's current attempt, also beside an older one's job.
#[tokio::test]
async fn a_request_is_shown_with_how_far_it_is_now() {
    let desk = queued(1).await;
    print_job(&desk, 1, FINISHED, &[]).await;
    print_job(&desk, 2, FINISHED, &[]).await;
    done(link(&desk, 1, QUEUED, 1).await);
    let requests = async || {
        let answer = listed(&desk, &desk.admin, "").await.json();
        let jobs = answer.as_array().unwrap();
        let shown: Vec<Value> = jobs.iter().map(|job| job["request"].clone()).collect();
        format!("{}\n", json!(shown))
    };
    let mut said = requests().await;
    desk.put_in(1, FAILED).await;
    let grams = desk.grams(1, &[200]).await;
    desk.moved(1, FAILED, QUEUED, json!({ "grams": grams }))
        .await;
    said += &requests().await;
    let answer = link(&desk, 1, QUEUED, 2).await;
    assert_eq!(answer.json()["status"], DONE);
    said += &requests().await;
    assert_snapshot!(said);
}

#[tokio::test]
async fn the_newest_print_jobs_come_first() {
    let desk = Desk::new().await;
    for job in 1..=55 {
        print_job(&desk, job, FINISHED, &[]).await;
    }
    // Several started at the same time, and some on another printer.
    desk.sql(
        "UPDATE print_job SET started_at = '2026-11-05 ' || (10 + id % 7) || ':00:00.000000',
                              ended_at = '2026-11-05 20:00:00.000000',
                              printer_id = 1 + id % 2",
    )
    .await;
    let mut said = String::new();
    for query in [
        "",
        "?limit=3",
        "?limit=200&printer_id=2",
        "?limit=4&printer_id=1",
        "?printer_id=9",
    ] {
        said += &format!(
            "{query}: {:?}\n",
            ids(&listed(&desk, &desk.editor, query).await)
        );
    }
    for query in [
        "?limit=0",
        "?limit=201",
        "?limit=x&printer_id=y",
        "?limit=",
        "?printer_id=",
    ] {
        said += &told(query, &listed(&desk, &desk.editor, query).await);
    }
    assert_snapshot!(said);
}

// --- Whose use it was --------------------------------------------------------------------------

/// By name, without those who can't sign in any more.
#[tokio::test]
async fn the_people_to_choose_from_are_listed() {
    let desk = Desk::new().await;
    desk.sql(
        "UPDATE user SET disabled_at = '2026-11-01 08:00:00.000000' WHERE username = 'sam';
         UPDATE user SET username = 'Zed' WHERE username = 'vic'",
    )
    .await;
    let request = desk.shelf.server.get(PEOPLE);
    let answer = send(request.header("Cookie", cookie(&desk.editor))).await;
    assert_snapshot!(told("", &answer));
}

/// Who said so is kept, also when it is cleared.
#[tokio::test]
async fn a_print_job_gets_a_person() {
    let desk = Desk::new().await;
    print_job(&desk, 1, FINISHED, &[(1, Some(5))]).await;
    print_job(&desk, 2, RUNNING, &[]).await;
    let mut said = String::new();
    for person in [json!(4), json!(4), json!(null), json!("3")] {
        said += &told(&person, &set_person(&desk, 1, person.clone()).await);
        let kept = "SELECT coalesce(person_id, '-') || ' by ' || person_by_id || ' '
                    || (person_at > '2026-12') FROM print_job WHERE id = 1";
        said += &format!("{}\n\n", desk.shelf.server.value(kept).await.unwrap());
    }
    let body = json!({"user_id": 2});
    let answer = about_job(&desk, &desk.admin, "/2/person", &body).await;
    said += &told("a running one, by an Admin", &answer);
    // Whoever set it has no account any more.
    desk.sql("UPDATE print_job SET person_by_id = NULL").await;
    let answer = listed(&desk, &desk.editor, "").await.json();
    said += &format!(
        "{} {}\n",
        answer[0]["person"]["set_by"], answer[1]["person"]["username"]
    );
    assert_snapshot!(said);
}

/// A job for a request is its requester's use, and one in a collection its owner's.
#[tokio::test]
async fn a_person_can_be_refused() {
    let desk = queued(5).await;
    desk.sql("UPDATE user SET disabled_at = '2026-11-01 08:00:00.000000' WHERE username = 'sam'")
        .await;
    for job in 1..=3 {
        print_job(&desk, job, FINISHED, &[]).await;
    }
    collect(&desk).await;
    done(link(&desk, 1, QUEUED, 1).await);
    let mut said = String::new();
    for (what, job, person) in [
        ("no job", 99, json!(99)),
        ("of a request", 1, json!(99)),
        ("of a request, cleared", 1, json!(null)),
        ("in a collection", 3, json!(99)),
        ("in nobody's collection", 2, json!(3)),
    ] {
        said += &told(what, &set_person(&desk, job, person).await);
    }
    print_job(&desk, 4, FINISHED, &[]).await;
    said += &told("nobody", &set_person(&desk, 4, json!(99)).await);
    said += &told("disabled", &set_person(&desk, 4, json!(4)).await);
    for body in [json!({}), json!({"user_id": "x", "more": 1})] {
        let answer = about_job(&desk, &desk.editor, "/x/person", &body).await;
        said += &told(&body, &answer);
    }
    assert_snapshot!(said);
}

// --- Who may -----------------------------------------------------------------------------------

/// Tokens may read, but they see no collection, and they can't be named as who set a person.
#[tokio::test]
async fn print_jobs_are_for_editors() {
    let desk = queued_on(Server::start_with(&[("ADMIN_TOKEN", ADMIN_TOKEN)]), 1).await;
    let server = &desk.shelf.server;
    print_job(&desk, 2, FINISHED, &[]).await;
    print_job(&desk, 3, FINISHED, &[]).await;
    collect(&desk).await;
    let tokens = [
        ("a scanner", desk.shelf.scanner.clone()),
        ("a Viewer's token", server.machine_token("viewer").await),
        ("an Editor's token", server.machine_token("editor").await),
        ("an Admin's token", server.machine_token("admin").await),
        ("ADMIN_TOKEN", ADMIN_TOKEN.to_owned()),
    ];
    let mut said = String::new();
    let person = format!("{PRINT_JOBS}/2/person");
    for (method, path) in [
        (Method::GET, PRINT_JOBS),
        (Method::GET, PEOPLE),
        (Method::PUT, &person),
    ] {
        said += &format!("{method} {path}\n");
        let mut tell = |name: &str, answer: &Answer| {
            said += &format!("  {name}: {}\n", collections_or_why(answer));
        };
        let body = json!({});
        let request = server.request(method.clone(), path).json(&body);
        tell("nobody", &send(request).await);
        for (name, session) in [
            ("a Viewer", &desk.vic),
            ("a Requester", &desk.rita),
            ("an Editor", &desk.editor),
            ("an Admin", &desk.admin),
        ] {
            let request = server.write(method.clone(), path, session).json(&body);
            tell(name, &send(request).await);
        }
        for (name, token) in &tokens {
            let request = server.request(method.clone(), path).bearer_auth(token);
            tell(name, &send(request.json(&body)).await);
        }
    }
    assert_snapshot!(said);
}

/// A page on another site can't set a print job's person: a session's write needs the header.
#[tokio::test]
async fn setting_a_person_needs_the_header() {
    let desk = queued(1).await;
    let server = &desk.shelf.server;
    print_job(&desk, 2, FINISHED, &[]).await;
    let person = format!("{PRINT_JOBS}/2/person");
    let request = server.request(Method::PUT, &person);
    let request = request.header("Cookie", cookie(&desk.editor));
    let answer = send(request.json(&json!({"user_id": null}))).await;
    assert_eq!(answer.status, 403);
    assert_eq!(
        answer.text,
        r#"{"detail":"missing x-requested-with header"}"#
    );
}

fn collections_or_why(answer: &Answer) -> String {
    match answer.status {
        200 => {
            let answer = answer.json();
            let jobs = answer.as_array().unwrap().iter();
            let names = jobs.map(|job| job["collection"]["name"].as_str().unwrap_or("-"));
            format!("200 {}", names.collect::<Vec<_>>().join(" "))
        }
        // They got past who may.
        422 => "422".to_owned(),
        _ => {
            let (status, why) = refused(answer);
            format!("{status} {why}")
        }
    }
}
