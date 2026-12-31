//! Collections: groups of requests and print jobs that belong together (ADR-0031).

mod support;

use insta::{assert_json_snapshot, assert_snapshot};
use reqwest::Method;
use serde_json::{Value, json};
use support::answer::{Answer, send, send_together};
use support::callers::cookie;
use support::print_jobs::{RUNNING, link, print_job, queued, use_grams};
use support::requests::{Desk, QUEUED, REQUESTS};
use support::server::Server;
use support::shelf::{done, id_of, refused, told};

const COLLECTIONS: &str = "/api/v1/collections";
const ADMIN_TOKEN: &str = "an-admin-token";
const FINISHED: &str = "finished";
const FAILED: &str = "failed";
const NO_COLLECTION: i64 = 99;

/// `path` comes after `/api/v1/collections`.
async fn ask(desk: &Desk, session: &str, method: Method, path: &str, body: &Value) -> Answer {
    let path = format!("{COLLECTIONS}{path}");
    send(desk.shelf.server.write(method, &path, session).json(body)).await
}

async fn get(desk: &Desk, session: &str, path: &str) -> Answer {
    let request = desk.shelf.server.get(&format!("{COLLECTIONS}{path}"));
    send(request.header("Cookie", cookie(session))).await
}

async fn create(desk: &Desk, session: &str, name: &str) -> i64 {
    let body = json!({ "name": name });
    let answer = ask(desk, session, Method::POST, "", &body).await;
    assert_eq!(answer.status, 201, "{}", answer.text);
    id_of(&answer.json())
}

async fn label(desk: &Desk, session: &str, id: i64, labels: &[&str]) -> Answer {
    let body = json!({ "labels": labels });
    ask(desk, session, Method::PUT, &format!("/{id}/labels"), &body).await
}

/// The labels that a collection has then.
async fn labelled(desk: &Desk, session: &str, id: i64, labels: &[&str]) -> Value {
    done(label(desk, session, id, labels).await)["labels"].clone()
}

async fn put_job(desk: &Desk, id: i64, job: i64) -> Answer {
    let path = format!("/{id}/print-jobs/{job}");
    ask(desk, &desk.editor, Method::PUT, &path, &json!({})).await
}

async fn take_job(desk: &Desk, id: i64, job: i64) -> Answer {
    let path = format!("/{id}/print-jobs/{job}");
    ask(desk, &desk.editor, Method::DELETE, &path, &json!({})).await
}

/// Put a request in a collection, or with null take it out.
async fn place(desk: &Desk, session: &str, request: i64, collection: Value) -> Answer {
    let body = json!({ "collection_id": collection });
    let path = format!("/{request}/collection");
    desk.ask(session, Method::PUT, &path, &body).await
}

/// The names in the list, in its order.
fn names(answer: &Answer) -> String {
    assert_eq!(answer.status, 200, "{}", answer.text);
    let rows = answer.json();
    let names = rows.as_array().unwrap().iter();
    let names: Vec<&str> = names.map(|row| row["name"].as_str().unwrap()).collect();
    names.join(", ")
}

/// Make a collection as old as the first of November, so that what happens to it now is news.
async fn made_long_ago(desk: &Desk) {
    desk.sql("UPDATE collection SET created_at = '2026-11-0' || id || ' 08:00:00.000000'")
        .await;
}

async fn stored(desk: &Desk) -> String {
    let tables = [
        "collection",
        "collection_label",
        "collection_print_job",
        "request_history",
    ];
    desk.shelf.stored(&tables).await
}

// --- Making and changing one -------------------------------------------------------------------

#[tokio::test]
async fn a_collection_is_made_and_changed() {
    let desk = Desk::new().await;
    let mut said = String::new();
    for body in [
        json!({"name": "  Sensor \u{1f}holders\u{1f} ", "description": " v2 \n"}),
        json!({"name": "Gifts"}),
        json!({"name": "é".repeat(100), "description": "d".repeat(2000)}),
    ] {
        let answer = ask(&desk, &desk.rita, Method::POST, "", &body).await;
        said += &told(&body, &answer);
    }
    for (session, body) in [
        (
            &desk.rita,
            json!({"name": " Holders ", "description": " New "}),
        ),
        // Only the description, which is left out here, so it goes.
        (&desk.rita, json!({"name": "Holders"})),
        (
            &desk.editor,
            json!({"name": "HOLDERS", "description": "By an Editor"}),
        ),
    ] {
        let answer = ask(&desk, session, Method::PATCH, "/1", &body).await;
        said += &told(&body, &answer);
        said += &stored(&desk).await;
    }
    assert_snapshot!(said);
}

#[tokio::test]
async fn a_name_has_rules() {
    let desk = Desk::new().await;
    create(&desk, &desk.rita, "Gifts").await;
    create(&desk, &desk.rita, "Émile").await;
    create(&desk, &desk.rita, "Third").await;
    create(&desk, &desk.sam, "Gifts").await;
    let long = "x".repeat(101);
    let mut said = String::new();
    for body in [
        json!({"name": "gIFTS", "description": "d".repeat(2001)}),
        json!({"name": "gIFTS"}),
        json!({"name": "  Gifts "}),
        // Only plain letters are the same in the other case.
        json!({"name": "éMILE"}),
        json!({"name": " \u{1c} "}),
        json!({"name": long.clone()}),
        json!({"name": format!(" {} ", "x".repeat(99))}),
        json!({"name": "", "description": null}),
        json!({"name": null, "more": 1}),
        json!({}),
    ] {
        for (method, path) in [(Method::POST, ""), (Method::PATCH, "/3")] {
            let answer = ask(&desk, &desk.rita, method, path, &body).await;
            said += &told(&body, &answer);
        }
    }
    said += "By an Editor\n";
    let body = json!({"name": "gifts"});
    let answer = ask(&desk, &desk.editor, Method::PATCH, "/3", &body).await;
    said += &told(&body, &answer);
    // Those of nobody may have the same name.
    desk.sql("UPDATE collection SET owner_id = NULL WHERE id = 3")
        .await;
    let answer = ask(&desk, &desk.editor, Method::PATCH, "/3", &body).await;
    said += &told(&body, &answer);
    assert_snapshot!(said);
}

/// Two of the same name at the same moment: only one is made. The Python server answered some of
/// the others with an internal error.
#[tokio::test]
async fn a_name_is_taken_once() {
    let desk = Desk::new().await;
    let body = json!({"name": "Gifts"});
    let requests = (0..5).map(|_| {
        let request = desk
            .shelf
            .server
            .write(Method::POST, COLLECTIONS, &desk.rita);
        request.json(&body)
    });
    assert_eq!(send_together(requests).await, [201, 422, 422, 422, 422]);
}

/// Its requests stay, and say what they were in. Its print jobs stay too.
#[tokio::test]
async fn a_collection_is_deleted() {
    let desk = Desk::new().await;
    let gifts = create(&desk, &desk.rita, "Gifts").await;
    let other = create(&desk, &desk.rita, "Other").await;
    for title in ["First", "Second"] {
        let id = desk.submitted(json!({ "title": title })).await;
        done(place(&desk, &desk.rita, id, json!(gifts)).await);
    }
    done(label(&desk, &desk.rita, gifts, &["Winnie"]).await);
    print_job(&desk, 1, FINISHED, &[]).await;
    done(put_job(&desk, gifts, 1).await);

    let answer = ask(&desk, &desk.rita, Method::DELETE, "/1", &json!({})).await;

    let mut said = told("deleted", &answer);
    said += &stored(&desk).await;
    let request = "SELECT group_concat(coalesce(collection_id, '-')
                   || coalesce(collection_put_in_at, '-') || (updated_at = created_at))
                   FROM print_request";
    said += &desk.shelf.server.value(request).await.unwrap();
    assert_snapshot!(said);
    let again = ask(&desk, &desk.rita, Method::DELETE, "/1", &json!({})).await;
    assert_eq!(refused(&again), (404, "no such collection".to_owned()));
    for session in [&desk.editor, &desk.admin] {
        let id = create(&desk, &desk.rita, "Another").await;
        let answer = ask(
            &desk,
            session,
            Method::DELETE,
            &format!("/{id}"),
            &json!({}),
        )
        .await;
        assert_eq!(answer.status, 204);
    }
    assert_eq!(names(&get(&desk, &desk.rita, "").await), "Other");
    done(put_job(&desk, other, 1).await);
}

// --- Owners ------------------------------------------------------------------------------------

#[tokio::test]
async fn a_collection_gets_another_owner() {
    let desk = Desk::new().await;
    desk.sql(
        "INSERT INTO user (id, username, password_hash, role, password_changed_at, created_at,
                           disabled_at)
         VALUES (6, 'gone', 'none', 'viewer', '2026-01-01 08:00:00.000000',
                 '2026-01-01 08:00:00.000000', '2026-01-01 08:00:00.000000')",
    )
    .await;
    let gifts = create(&desk, &desk.rita, "Gifts").await;
    create(&desk, &desk.sam, "GIFTS").await;
    create(&desk, &desk.editor, "gifts").await;
    let path = format!("/{gifts}/owner");
    let mut said = String::new();
    for owner in [
        json!(4),
        json!(1),
        json!(6),
        json!(99),
        json!(null),
        json!("x"),
        // Also someone who can't see it, or who has it already.
        json!(3),
        json!(5),
    ] {
        let body = json!({ "owner_id": owner });
        let answer = ask(&desk, &desk.editor, Method::PUT, &path, &body).await;
        said += &told(&body, &answer);
    }
    for (who, session, path) in [
        ("someone else", &desk.rita, "/1/owner"),
        ("the owner", &desk.sam, "/2/owner"),
        ("an Admin", &desk.admin, "/2/owner"),
        ("no collection", &desk.admin, "/99/owner"),
    ] {
        let body = json!({"owner_id": 5});
        let answer = ask(&desk, session, Method::PUT, path, &body).await;
        said += &told(who, &answer);
    }
    assert_snapshot!(said);
}

/// It stays when its owner's account goes.
#[tokio::test]
async fn a_collection_can_belong_to_nobody() {
    let desk = Desk::new().await;
    create(&desk, &desk.rita, "Gifts").await;
    done(label(&desk, &desk.rita, 1, &["Winnie"]).await);
    desk.sql("UPDATE collection SET owner_id = NULL").await;

    let listed = get(&desk, &desk.editor, "").await;
    let hers = get(&desk, &desk.rita, "").await;
    let page = get(&desk, &desk.rita, "/1").await;

    assert_eq!(listed.json()[0]["owner"], json!(null));
    assert_eq!(names(&hers), "");
    assert_eq!(page.status, 404);
    let body = json!({"owner_id": 4});
    let handed = ask(&desk, &desk.editor, Method::PUT, "/1/owner", &body).await;
    assert_eq!(done(handed)["owner"], json!({"id": 4, "username": "sam"}));
}

// --- Labels ------------------------------------------------------------------------------------

#[tokio::test]
async fn a_collection_gets_labels() {
    let desk = Desk::new().await;
    let id = create(&desk, &desk.rita, "Gifts").await;
    let mut said = String::new();
    let twenty: Vec<String> = (0..20).map(|number| format!("Label {number:02}")).collect();
    let mut twenty: Vec<&str> = twenty.iter().map(String::as_str).collect();
    let (forty, more) = ("é".repeat(40), "x".repeat(41));
    for labels in [
        &["Winnie", " Gifts\u{1f}"][..],
        // The ones it has keep how they were written.
        &["gifts", "Émile", "winnie", "WINNIE", "émile"],
        &["Winnie", "garden", "Zoo", "Émile"],
        &[&forty],
        &[],
        // The first mistake is told.
        &["fine", " ", "a,b"],
        &["a,b", &more],
        &[&more, "a,b"],
        &[&format!(" ,{more}")],
    ] {
        said += &format!("{labels:?}\n");
        let answer = label(&desk, &desk.rita, id, labels).await;
        said += &match answer.status {
            200 => format!("{}\n\n", answer.json()["labels"]),
            _ => told("", &answer),
        };
    }
    said += &desk.shelf.stored(&["collection_label"]).await;
    // The same label twice counts once.
    twenty.push("LABEL 00");
    said += &format!("{}\n", labelled(&desk, &desk.rita, id, &twenty).await);
    twenty.push("One more");
    said += &told("21", &label(&desk, &desk.rita, id, &twenty).await);
    for body in [
        json!({"labels": vec!["x"; 101]}),
        json!({"labels": ["y".repeat(200), "x".repeat(201), 5, null]}),
        json!({"labels": null}),
        json!({"more": 1}),
    ] {
        let answer = ask(&desk, &desk.rita, Method::PUT, "/1/labels", &body).await;
        said += &told(&body, &answer);
    }
    assert_snapshot!(said);
}

/// As it was first written on a collection that the caller sees.
#[tokio::test]
async fn a_label_is_written_as_on_the_other_collections() {
    let desk = Desk::new().await;
    let sams = create(&desk, &desk.sam, "Sam's").await;
    let first = create(&desk, &desk.rita, "First").await;
    let second = create(&desk, &desk.rita, "Second").await;
    let editors = create(&desk, &desk.editor, "Editor's").await;
    let mut said = String::new();
    for (who, session, collection, labels) in [
        ("sam", &desk.sam, sams, &["WINNIE", "secret"][..]),
        ("rita", &desk.rita, first, &["Winnie"]),
        ("rita", &desk.rita, second, &["winnie", "SECRET"]),
        ("the Editor", &desk.editor, editors, &["wInNiE", "SECREt"]),
        // Taken off and put on again in one change, it is still there.
        ("rita", &desk.rita, first, &["wINNIE"]),
        ("rita", &desk.rita, first, &[]),
        ("rita", &desk.rita, first, &["wINNIE"]),
    ] {
        let shown = labelled(&desk, session, collection, labels).await;
        said += &format!("{who}: {labels:?} on {collection} -> {shown}\n");
    }
    assert_snapshot!(said);
}

#[tokio::test]
async fn labels_are_offered_while_typing() {
    let desk = Desk::new().await;
    let sams = create(&desk, &desk.sam, "Sam's").await;
    let first = create(&desk, &desk.rita, "First").await;
    let second = create(&desk, &desk.rita, "Second").await;
    let labels = ["Secret", "WINNIE", "Émile"];
    done(label(&desk, &desk.sam, sams, &labels).await);
    let labels = [
        "Winnie",
        "Gifts",
        "Wine rack",
        "100% done",
        "1000",
        "a_b",
        "a\\b",
    ];
    done(label(&desk, &desk.rita, first, &labels).await);
    done(label(&desk, &desk.rita, second, &["winnie", "Garden", "/x"]).await);
    let mut said = String::new();
    for prefix in [
        "", "wi", " G ", "nnie", "100%25", "%25", "a_", "a%5C", "/", "%C3%A9", "%C3%89",
    ] {
        for (who, session) in [("rita", &desk.rita), ("the Editor", &desk.editor)] {
            let answer = get(&desk, session, &format!("/labels?prefix={prefix}")).await;
            said += &format!("{who}, {prefix}: {}\n", answer.text);
        }
    }
    let many: Vec<String> = (0..20).map(|number| format!("Label {number:02}")).collect();
    let many: Vec<&str> = many.iter().map(String::as_str).collect();
    done(label(&desk, &desk.sam, sams, &many).await);
    said += &format!("all: {}\n", get(&desk, &desk.editor, "/labels").await.text);
    let long = format!("/labels?prefix={}", "x".repeat(200));
    said += &told("200", &get(&desk, &desk.rita, &long).await);
    said += &told("201", &get(&desk, &desk.rita, &format!("{long}x")).await);
    assert_snapshot!(said);
}

// --- The list ----------------------------------------------------------------------------------

#[tokio::test]
async fn collections_are_listed_and_filtered() {
    let desk = Desk::new().await;
    for (session, name, labels) in [
        (&desk.rita, "Rita's", &["Winnie", "Gifts"][..]),
        (&desk.rita, "Rita's other", &["Gifts"]),
        (&desk.sam, "Sam's", &["winnie"]),
        (&desk.editor, "The Editor's", &["Émile"]),
        (&desk.sam, "Nobody's", &[]),
    ] {
        let id = create(&desk, session, name).await;
        done(label(&desk, session, id, labels).await);
    }
    made_long_ago(&desk).await;
    desk.sql(
        "UPDATE collection SET owner_id = NULL WHERE id = 5;
         -- Two at the same time.
         UPDATE collection SET created_at = '2026-11-02 08:00:00.000000' WHERE id = 3",
    )
    .await;
    let mut said = String::new();
    for query in [
        "",
        "?owner=me",
        "?owner=everyone",
        "?owner=4",
        "?owner=77",
        "?owner=1&owner=3",
        "?label=gifts",
        "?label=%20GIFTS%1F&label=winnie",
        "?label=winnie&owner=4",
        "?label=",
        "?label=%C3%A9mile",
        "?label=%C3%89MILE",
        "?label=none",
    ] {
        for (who, session) in [("rita", &desk.rita), ("the Editor", &desk.editor)] {
            let answer = get(&desk, session, query).await;
            said += &format!("{query} {who}: {}\n", names(&answer));
        }
    }
    let listed = get(&desk, &desk.editor, "").await;
    said += &told("whole", &listed);
    for query in [
        "?owner=".to_owned(),
        "?owner=0&label=x".to_owned(),
        "?owner=01".to_owned(),
        "?owner=me%0A".to_owned(),
        format!("?owner=Me&{}", ["label=x"; 21].join("&")),
        format!("?{}", ["label=x"; 20].join("&")),
        format!("?label=a&label={}", "x".repeat(201)),
    ] {
        for path in ["", "/totals"] {
            let answer = get(&desk, &desk.rita, &format!("{path}{query}")).await;
            if answer.status != 200 {
                said += &told(format!("{path}{query}"), &answer);
            }
        }
    }
    assert_snapshot!(said);
}

/// An owner too large for any number the database holds has nothing. Python answered 500 (the
/// owner approved the change, on #457).
#[tokio::test]
async fn an_owner_too_large_for_the_database_has_nothing() {
    let desk = Desk::new().await;
    create(&desk, &desk.rita, "Gifts").await;
    for path in ["", "/totals"] {
        let answer = get(
            &desk,
            &desk.rita,
            &format!("{path}?owner=99999999999999999999"),
        )
        .await;
        assert_eq!(answer.status, 200, "{}", answer.text);
        let everyone = get(&desk, &desk.rita, &format!("{path}?owner=99")).await;
        assert_eq!(answer.text, everyone.text, "{path}");
    }
}

/// Too many labels is the only problem told, even when one of them is too long as well.
#[tokio::test]
async fn too_many_labels_is_all_that_is_told() {
    let desk = queued(1).await;
    let long = "x".repeat(201);
    for path in ["", "/totals"] {
        for at in [0, 20] {
            let mut labels = vec!["x".to_owned(); 21];
            labels[at] = long.clone();
            let query: Vec<String> = labels
                .iter()
                .map(|label| format!("label={label}"))
                .collect();
            let answer = get(&desk, &desk.rita, &format!("{path}?{}", query.join("&"))).await;
            assert_eq!(answer.status, 422, "{}", answer.text);
            let body: Value = serde_json::from_str(&answer.text).unwrap();
            let told: Vec<(Value, Value)> = body["detail"]
                .as_array()
                .unwrap()
                .iter()
                .map(|problem| (problem["type"].clone(), problem["loc"].clone()))
                .collect();
            assert_eq!(
                told,
                [(json!("too_long"), json!(["query", "label"]))],
                "{path} {at}"
            );
        }
    }
}

/// Made, renamed, something put in, or a print job in it ended. The newest is first.
#[tokio::test]
async fn a_collection_with_news_comes_first() {
    let desk = queued(9).await;
    for name in ["One", "Two", "Three"] {
        create(&desk, &desk.rita, name).await;
    }
    print_job(&desk, 1, FINISHED, &[]).await;
    print_job(&desk, 2, FINISHED, &[]).await;
    done(link(&desk, 1, QUEUED, 2).await);
    let old = "UPDATE collection SET renamed_at = NULL;
               UPDATE collection_print_job SET put_in_at = '2026-10-01 08:00:00.000000';
               UPDATE print_request SET collection_put_in_at = '2026-10-01 08:00:00.000000'
               WHERE collection_id IS NOT NULL";
    let mut said = String::new();
    let mut tell = async |what: &str| {
        said += &format!("{what}: {}\n", names(&get(&desk, &desk.rita, "").await));
        desk.sql(old).await;
        said += &format!("  later: {}\n", names(&get(&desk, &desk.rita, "").await));
    };
    made_long_ago(&desk).await;
    tell("made").await;
    let body = json!({"name": "One", "description": "New"});
    done(ask(&desk, &desk.rita, Method::PATCH, "/1", &body).await);
    done(label(&desk, &desk.rita, 1, &["Winnie"]).await);
    let body = json!({"owner_id": 3});
    done(ask(&desk, &desk.editor, Method::PUT, "/1/owner", &body).await);
    tell("another description, a label and the same owner").await;
    let body = json!({"name": "ONE"});
    done(ask(&desk, &desk.rita, Method::PATCH, "/1", &body).await);
    tell("renamed").await;
    // Its end was on the 5th of November, after all of them.
    done(put_job(&desk, 2, 1).await);
    tell("a print job put in").await;
    done(put_job(&desk, 2, 1).await);
    tell("the same again").await;
    done(put_job(&desk, 1, 1).await);
    tell("moved").await;
    done(take_job(&desk, 1, 1).await);
    tell("taken out").await;
    done(place(&desk, &desk.rita, 1, json!(2)).await);
    tell("a request put in").await;
    done(place(&desk, &desk.rita, 1, json!(1)).await);
    tell("a request moved").await;
    desk.moved(1, QUEUED, "printing", json!({})).await;
    tell("its status").await;
    desk.sql("UPDATE print_job SET ended_at = '2026-11-01 07:00:00.000000' WHERE id = 2")
        .await;
    tell("its print job ended earlier").await;
    let answer = get(&desk, &desk.rita, "/1").await;
    said += &format!("{}\n", answer.json()["last_activity"]);
    assert_snapshot!(said);
}

// --- What is in one ----------------------------------------------------------------------------

/// Collections 1 (rita's) and 2 (sam's), with requests and print jobs.
async fn filled() -> Desk {
    let desk = queued(9).await;
    create(&desk, &desk.rita, "Rita's").await;
    create(&desk, &desk.sam, "Sam's").await;
    let sams = desk
        .submitted_by(&desk.sam, json!({"title": "Sam's lamp"}))
        .await;
    desk.submitted(json!({"title": "Empty"})).await;
    // 1 costs 2 a gram. 5 has no price, and 3 neither.
    for (job, result, spools) in [
        (1, FAILED, &[(1, None)][..]),
        (2, FINISHED, &[(1, None), (5, None)]),
        (3, RUNNING, &[(1, None)]),
        (4, FINISHED, &[(1, None)]),
        (5, FAILED, &[(3, None), (5, None)]),
        (6, FINISHED, &[]),
        (7, FINISHED, &[(2, None)]),
    ] {
        print_job(&desk, job, result, spools).await;
    }
    for (job, spool, grams) in [
        (1, 1, 15),
        (2, 1, 40),
        (2, 5, 10),
        (4, 1, 7),
        (5, 5, 3),
        (7, 2, 110),
    ] {
        done(use_grams(&desk, job, spool, grams).await);
    }
    for job in [1, 5, 6] {
        done(put_job(&desk, 1, job).await);
    }
    done(put_job(&desk, 2, 4).await);
    done(link(&desk, 1, QUEUED, 2).await);
    done(link(&desk, 1, QUEUED, 3).await);
    // One of an earlier attempt.
    desk.sql("INSERT INTO request_print_job (print_job_id, request_id, attempt) VALUES (7, 1, 2)")
        .await;
    for request in [1, sams, 3] {
        done(place(&desk, &desk.editor, request, json!(1)).await);
    }
    desk
}

#[tokio::test]
async fn a_collection_shows_what_is_in_it() {
    let desk = filled().await;
    let hidden = ["created_at", "last_activity"];
    let hers = get(&desk, &desk.rita, "/1").await.json_without(&hidden);
    let editors = get(&desk, &desk.editor, "/1").await.json_without(&hidden);
    // Rita can't open sam's request.
    let open = |page: &Value| {
        let requests = page["requests"].as_array().unwrap().iter();
        requests
            .map(|it| it["can_open"] == true)
            .collect::<Vec<_>>()
    };
    assert_eq!(open(&hers), [true, false, true]);
    assert_eq!(open(&editors), [true, true, true]);
    assert_json_snapshot!(hers);
    let nothing = create(&desk, &desk.rita, "Empty").await;
    let page = get(&desk, &desk.rita, &format!("/{nothing}")).await;
    assert_json_snapshot!("an_empty_collection", page.json_without(&hidden));
}

/// Of those that match, and for everyone also by owner.
#[tokio::test]
async fn collections_have_totals() {
    let desk = filled().await;
    // The names in the order of the letters, whatever their case, and nobody last.
    desk.sql("UPDATE user SET username = 'Tim' WHERE username = 'sam'")
        .await;
    create(&desk, &desk.admin, "Admin's").await;
    create(&desk, &desk.rita, "Nobody's").await;
    desk.sql("UPDATE collection SET owner_id = NULL WHERE name = 'Nobody''s'")
        .await;
    done(label(&desk, &desk.editor, 2, &["Winnie"]).await);
    let mut said = String::new();
    for query in [
        "",
        "?owner=everyone&label=winnie",
        "?owner=me",
        "?owner=4",
        "?label=no",
    ] {
        for (who, session) in [("rita", &desk.rita), ("the Editor", &desk.editor)] {
            let answer = get(&desk, session, &format!("/totals{query}")).await;
            said += &told(format!("{query} {who}"), &answer);
        }
    }
    // Once their spools are empty, the figures are final.
    desk.sql(
        "UPDATE spool SET state = 'empty', emptied_at = '2026-11-20 08:00:00.000000',
                grams_left_g = 0 WHERE id IN (1, 2)",
    )
    .await;
    said += &told("empty", &get(&desk, &desk.rita, "/totals").await);
    assert_snapshot!(said);
}

// --- Print jobs --------------------------------------------------------------------------------

#[tokio::test]
async fn a_print_job_is_put_in_and_taken_out() {
    let desk = Desk::new().await;
    create(&desk, &desk.rita, "Gifts").await;
    create(&desk, &desk.sam, "Other").await;
    print_job(&desk, 1, FINISHED, &[(1, Some(42))]).await;
    desk.sql(
        "UPDATE print_job SET person_id = 4, person_by_id = 2,
                person_at = '2026-11-06 08:00:00.000000'",
    )
    .await;
    let kept = async || {
        let person = "SELECT coalesce(person_id, '-') || ' by ' || person_by_id || ' '
                      || (person_at > '2026-12') FROM print_job";
        let person = desk.shelf.server.value(person).await.unwrap();
        let links = desk.shelf.stored(&["collection_print_job"]).await;
        format!("person {person}\n{links}\n")
    };
    let mut said = kept().await;
    said += &told("in 1", &put_job(&desk, 1, 1).await);
    said += &kept().await;
    desk.sql(
        "UPDATE collection_print_job SET put_in_at = '2026-11-06 08:00:00.000000';
         UPDATE print_job SET person_at = '2026-11-06 08:00:00.000000'",
    )
    .await;
    done(put_job(&desk, 1, 1).await);
    said += &format!("in 1 again\n{}", kept().await);
    done(put_job(&desk, 2, 1).await);
    said += &format!("in 2\n{}", kept().await);
    said += &told("not in 1", &take_job(&desk, 1, 1).await);
    said += &told("out of 2", &take_job(&desk, 2, 1).await);
    said += &told("not in 2", &take_job(&desk, 2, 1).await);
    said += &kept().await;
    assert_snapshot!(said);
}

#[tokio::test]
async fn a_print_job_can_be_refused() {
    let desk = queued(5).await;
    create(&desk, &desk.rita, "Gifts").await;
    print_job(&desk, 1, FINISHED, &[]).await;
    print_job(&desk, 2, RUNNING, &[]).await;
    print_job(&desk, 3, FAILED, &[]).await;
    done(link(&desk, 1, QUEUED, 1).await);
    let mut said = String::new();
    said += &told("nothing there", &put_job(&desk, 99, 99).await);
    said += &told("no job", &put_job(&desk, 1, 99).await);
    said += &told("of a request", &put_job(&desk, 1, 1).await);
    said += &told("running", &put_job(&desk, 1, 2).await);
    done(put_job(&desk, 1, 3).await);
    said += &told("nothing to take", &take_job(&desk, 99, 99).await);
    said += &told("no job to take", &take_job(&desk, 1, 99).await);
    said += &told("not in one", &take_job(&desk, 1, 1).await);
    for method in [Method::PUT, Method::DELETE] {
        // The owner, about their own and about nothing.
        for path in ["/1/print-jobs/3", "/99/print-jobs/3"] {
            let answer = ask(&desk, &desk.rita, method.clone(), path, &json!({})).await;
            said += &told(format!("the owner, {method} {path}"), &answer);
        }
        let answer = ask(&desk, &desk.editor, method, "/x/print-jobs/y", &json!({})).await;
        said += &told("no numbers", &answer);
    }
    assert_snapshot!(said);
}

// --- Requests ----------------------------------------------------------------------------------

/// By its own route, in any status.
#[tokio::test]
async fn a_request_is_put_in_moved_and_taken_out() {
    let desk = queued(1).await;
    for (session, name) in [
        (&desk.rita, "Rita's"),
        (&desk.rita, "Hers too"),
        (&desk.sam, "Sam's"),
    ] {
        create(&desk, session, name).await;
    }
    let sams = desk.submitted_by(&desk.sam, json!({})).await;
    let mut said = String::new();
    for (who, session, request, collection) in [
        ("rita", &desk.rita, 1, json!(1)),
        ("rita", &desk.rita, 1, json!(1)),
        ("rita", &desk.rita, 1, json!(2)),
        ("rita", &desk.rita, 1, json!(3)),
        ("rita", &desk.rita, 1, json!(NO_COLLECTION)),
        ("rita", &desk.rita, 1, json!(null)),
        ("rita", &desk.rita, 1, json!(null)),
        ("rita", &desk.rita, sams, json!(1)),
        ("the Editor", &desk.editor, 1, json!(3)),
        ("the Admin", &desk.admin, sams, json!(1)),
        ("the Admin", &desk.admin, sams, json!(NO_COLLECTION)),
        ("the Admin", &desk.admin, 99, json!(1)),
    ] {
        let answer = place(&desk, session, request, collection.clone()).await;
        let what = format!("{who}: {request} in {collection}");
        said += &match answer.status {
            200 => format!("{what}\n{}\n\n", answer.json()["collection"]),
            _ => told(what, &answer),
        };
    }
    for body in [json!({}), json!({"collection_id": "x", "more": 1})] {
        let answer = desk.ask(&desk.rita, Method::PUT, "/x/collection", &body);
        said += &told(&body, &answer.await);
    }
    said += &desk
        .shelf
        .stored(&["print_request", "request_history"])
        .await;
    // Her own, but she is no Requester any more.
    desk.sql("UPDATE user SET requester = 0 WHERE username = 'rita'")
        .await;
    said += &told(
        "not a Requester",
        &place(&desk, &desk.rita, 1, json!(null)).await,
    );
    assert_snapshot!(said);
}

// --- Who may -----------------------------------------------------------------------------------

/// Collections are for people: no token has any, nor does a Viewer who asks for nothing.
#[tokio::test]
async fn collections_are_for_people() {
    let desk = Desk::on(Server::start_with(&[("ADMIN_TOKEN", ADMIN_TOKEN)])).await;
    create(&desk, &desk.rita, "Gifts").await;
    desk.submitted(json!({})).await;
    let server = &desk.shelf.server;
    let tokens = [
        ("a scanner", desk.shelf.scanner.clone()),
        ("a Viewer's token", server.machine_token("viewer").await),
        ("an Editor's token", server.machine_token("editor").await),
        ("an Admin's token", server.machine_token("admin").await),
        ("ADMIN_TOKEN", ADMIN_TOKEN.to_owned()),
    ];
    let mut said = String::new();
    for (method, path) in [
        (Method::GET, COLLECTIONS.to_owned()),
        (Method::POST, COLLECTIONS.to_owned()),
        (Method::GET, format!("{COLLECTIONS}/totals")),
        (Method::GET, format!("{COLLECTIONS}/labels")),
        (Method::GET, format!("{COLLECTIONS}/1")),
        (Method::PATCH, format!("{COLLECTIONS}/1")),
        (Method::PUT, format!("{COLLECTIONS}/1/owner")),
        (Method::PUT, format!("{COLLECTIONS}/1/labels")),
        (Method::PUT, format!("{COLLECTIONS}/1/print-jobs/1")),
        (Method::DELETE, format!("{COLLECTIONS}/1/print-jobs/1")),
        (Method::PUT, format!("{REQUESTS}/1/collection")),
        (Method::DELETE, format!("{COLLECTIONS}/99")),
    ] {
        said += &format!("{method} {path}\n");
        let body = json!({});
        let request = server.request(method.clone(), &path).json(&body);
        said += &format!("  nobody: {}\n", short(&send(request).await));
        for (name, session) in [
            ("a Viewer", &desk.vic),
            ("the owner", &desk.rita),
            ("another Requester", &desk.sam),
            ("an Editor", &desk.editor),
            ("an Admin", &desk.admin),
        ] {
            let request = server.write(method.clone(), &path, session).json(&body);
            said += &format!("  {name}: {}\n", short(&send(request).await));
        }
        for (name, token) in &tokens {
            let request = server.request(method.clone(), &path).bearer_auth(token);
            said += &format!("  {name}: {}\n", short(&send(request.json(&body)).await));
        }
        if method != Method::GET {
            let request = server.request(method, &path);
            let request = request.header("Cookie", cookie(&desk.admin));
            let answer = send(request.json(&body)).await;
            said += &format!("  without the header: {}\n", short(&answer));
        }
    }
    assert_snapshot!(said);
}

/// The status, and why not. A list of fields only says that the caller got that far.
fn short(answer: &Answer) -> String {
    match answer.status {
        200..300 | 422 => answer.status.to_string(),
        _ => {
            let (status, why) = refused(answer);
            format!("{status} {why}")
        }
    }
}

/// `totals` and `labels` are read as a collection's number when changed or deleted.
#[tokio::test]
async fn totals_and_labels_are_not_collections_to_change() {
    let desk = Desk::new().await;
    create(&desk, &desk.rita, "Gifts").await;
    let mut said = String::new();
    for path in ["/totals", "/labels"] {
        for (method, body) in [
            (Method::PATCH, json!({"name": "Renamed"})),
            (Method::DELETE, json!({})),
        ] {
            let answer = ask(&desk, &desk.rita, method.clone(), path, &body).await;
            said += &told(format!("{method} {path}"), &answer);
        }
    }
    said += &told("still", &get(&desk, &desk.rita, "").await);
    assert_snapshot!(said);
}

/// Another's reads as one that isn't there, in every route.
#[tokio::test]
async fn nobody_learns_of_a_collection_they_may_not_see() {
    let desk = Desk::new().await;
    create(&desk, &desk.sam, "Sam's").await;
    let mut said = String::new();
    for (method, path, body) in [
        (Method::GET, "", json!({})),
        (Method::PATCH, "", json!({"name": ""})),
        (Method::PUT, "/owner", json!({"owner_id": 99})),
        (Method::PUT, "/labels", json!({"labels": [""]})),
        (Method::DELETE, "", json!({})),
    ] {
        let mut answers = Vec::new();
        for id in [1, NO_COLLECTION] {
            let path = format!("/{id}{path}");
            let answer = ask(&desk, &desk.rita, method.clone(), &path, &body).await;
            answers.push(short(&answer));
        }
        assert_eq!(answers[0], answers[1]);
        said += &format!("{method} {path}: {}\n", answers[0]);
    }
    assert_snapshot!(said);
    assert_eq!(names(&get(&desk, &desk.sam, "").await), "Sam's");
}
