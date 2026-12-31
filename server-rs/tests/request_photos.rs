//! The routes of photos: uploading one, saving it with a request that is Done, seeing it and
//! removing it, and what happens to those that nobody saves. What is kept of a picture is in
//! request_pictures.rs, who may use the routes in request_access.rs, and what the requester is
//! told in request_notifications.rs.

mod support;

use std::time::Duration;

use bytes::Bytes;
use http_body_util::{BodyExt, Full};
use insta::{assert_json_snapshot, assert_snapshot};
use reqwest::{Body, Method};
use serde_json::{Value, json};
use sqlx::AssertSqlSafe;
use support::answer::{Answer, send, send_together};
use support::callers::time_from_now;
use support::pictures::{
    Download, Picture, add, download, files, jpeg, png, remove, upload, uploaded,
};
use support::requests::{DONE, Desk, PICKED_UP, PRINTING, REQUESTS, STATUSES};
use support::shelf::{done, told};

const LARGEST: usize = 20 * 1024 * 1024;

/// A request of rita's that is Done, with nothing said about photos yet.
async fn done_request(desk: &Desk) -> i64 {
    let id = desk.submitted(json!({})).await;
    desk.put_in(id, DONE).await;
    id
}

/// The names of a request's photos.
fn names(request: &Value) -> Vec<&str> {
    let photos = request["photos"].as_array().unwrap();
    let names = photos.iter().map(|photo| photo["name"].as_str().unwrap());
    names.collect()
}

fn problem(answer: &Answer) -> String {
    assert_eq!(answer.status, 422, "{}", answer.text);
    let problems = &answer.json()["detail"]["problems"];
    problems["photos"].as_str().unwrap().to_owned()
}

// --- Uploading ---------------------------------------------------------------------------------

/// Without folders, or characters that a file's name can't have everywhere.
#[tokio::test]
async fn an_upload_gets_a_clean_name() {
    let desk = Desk::new().await;
    let mut said = String::new();
    for query in [
        "",
        "?name=",
        "?name=lamp.jpg",
        "?name=..%5C..%5CPictures/my%20%3Cprint%3E.jpg",
        "?name=C%3A%5Clamp.jpg",
        "?name=a%0Ab%09c%00d%7F%C2%A0e%E2%80%8Bf.jpg",
        // An e with an accent as two characters, which become one; and one that has no such form.
        "?name=Caf%65%CC%81%20q%CC%81.jpg",
        "?name=%E6%9D%B1%E4%BA%AC-%D9%A3-%C2%BD-%E2%85%A3_%F0%9F%93%B7.jpg",
        "?name=%20..lamp..%20",
        "?name=...",
        "?name=pictures/",
        "?name=(a)%2B,=@-%25%26'%22.jpg",
        "?name=%FF.jpg",
        "?name=one&name=two&other=three",
    ] {
        let answer = upload(&desk, &desk.admin, query, jpeg(1)).await;
        said += &told(query, &answer);
    }
    let as_png = upload(&desk, &desk.admin, "?name=.", png(1)).await;
    said += &told("a PNG without a name", &as_png);
    let longest = format!("?name={}", "é".repeat(255));
    assert_eq!(
        upload(&desk, &desk.admin, &longest, jpeg(1)).await.status,
        201
    );
    let too_long = format!("?name={}", "a".repeat(256));
    said += &told(
        "too long",
        &upload(&desk, &desk.admin, &too_long, jpeg(1)).await,
    );

    assert_snapshot!(said);
}

/// A photo larger than that is refused before it is read, or as soon as that is clear. Nothing
/// of it is kept, and the client is told, also if it is still sending.
#[tokio::test]
async fn a_photo_over_20_mb_is_refused() {
    let desk = Desk::new().await;
    // What comes after a JPEG's end doesn't count as a part of it.
    let of_size = |size| {
        let mut content = jpeg(1);
        content.resize(size, 0);
        content
    };

    let largest = upload(&desk, &desk.admin, "", of_size(LARGEST)).await;
    assert_eq!(largest.status, 201, "{}", largest.text);
    let kept = files(&desk).len();
    for size in [LARGEST + 1, LARGEST + 5_000_000] {
        let declared = upload(&desk, &desk.admin, "", of_size(size)).await;
        assert_snapshot!("too_large", declared.summary());
        // Without saying how much it is.
        let content = Full::new(Bytes::from(of_size(size)));
        let body = Body::wrap(content.map_frame(|frame| frame));
        let path = format!("{REQUESTS}/photo-uploads");
        let request = desk.shelf.server.write(Method::POST, &path, &desk.admin);
        let streamed = send(request.body(body)).await;
        assert_snapshot!("too_large", streamed.summary());
    }
    // Who may not isn't told of the size, unless they say it.
    let refused = upload(&desk, &desk.rita, "", of_size(LARGEST)).await;
    assert_eq!(refused.status, 403, "{}", refused.text);
    assert_eq!(files(&desk).len(), kept);
}

/// The other requests about photos are as small as any.
#[tokio::test]
async fn only_an_upload_may_be_large() {
    let desk = Desk::new().await;
    let id = done_request(&desk).await;
    let body = json!({"photo_ids": ["a".repeat(17_000)]});

    let path = format!("/{id}/photos");
    let adding = desk.ask(&desk.admin, Method::POST, &path, &body).await;
    let editing = desk
        .ask(&desk.admin, Method::PATCH, "/photo-uploads", &body)
        .await;

    assert_eq!((adding.status, editing.status), (413, 413));
}

/// Its path has the form of a request's.
#[tokio::test]
async fn other_methods_of_the_upload_s_path_are_a_request_s() {
    let desk = Desk::new().await;
    let mut said = String::new();
    for method in [Method::GET, Method::PATCH, Method::DELETE, Method::PUT] {
        let body = support::requests::request(json!({}));
        let answer = desk
            .ask(&desk.admin, method.clone(), "/photo-uploads", &body)
            .await;
        said += &format!("{method}\n{}\n\n", answer.summary());
    }
    assert_snapshot!(said);
}

/// More at once than the server reads at the same time.
#[tokio::test]
async fn photos_can_be_uploaded_together() {
    let desk = Desk::new().await;
    let path = format!("{REQUESTS}/photo-uploads");
    let uploads = (1..=8).map(|orientation| {
        let request = desk.shelf.server.write(Method::POST, &path, &desk.admin);
        request.body(jpeg(orientation))
    });

    assert_eq!(send_together(uploads).await, [201; 8]);

    assert_eq!(files(&desk).len(), 16);
}

// --- Saving with a request ---------------------------------------------------------------------

/// While it is Done or Picked Up.
#[tokio::test]
async fn a_photo_is_added_to_a_request_that_is_done() {
    let desk = Desk::new().await;
    let id = desk.submitted(json!({})).await;
    let mut said = String::new();
    for status in STATUSES {
        desk.put_in(id, status).await;
        let photo = uploaded(&desk, &desk.editor, &format!("{status}.jpg"), jpeg(1)).await;
        let answer = add(&desk, &desk.editor, id, &[&photo]).await;
        let seen = desk.seen(&desk.editor, id).await;
        let added = names(&seen).contains(&format!("{status}.jpg").as_str());
        assert_eq!(added, answer.status == 200, "{status}");
        assert_eq!(seen["can_change_photos"], added, "{status}");
        if added {
            said += &format!("{status}: 200\n");
        } else {
            said += &format!("{status}: {}\n", problem(&answer));
        }
    }
    assert_snapshot!(said);

    let seen = desk.seen(&desk.rita, id).await;
    assert_eq!(names(&seen), ["done.jpg", "picked_up.jpg"]);
    let fields = ["id", "uploaded_at", "created_at", "updated_at", "at"];
    let answer = desk.get(&desk.rita, &format!("/{id}")).await;
    let answer = answer.json_without(&fields);
    assert_json_snapshot!([&answer["photos"], &answer["history"]]);
}

/// At most four, and each only once.
#[tokio::test]
async fn a_request_has_up_to_four_photos() {
    let desk = Desk::new().await;
    let id = done_request(&desk).await;
    let mut photos = Vec::new();
    for number in 1..=6 {
        let name = format!("{number}.jpg");
        photos.push(uploaded(&desk, &desk.admin, &name, jpeg(1)).await);
    }
    let [a, b, c, d, e, f] = [0, 1, 2, 3, 4, 5].map(|number| photos[number].as_str());

    // The same one twice is one.
    let first = done(add(&desk, &desk.admin, id, &[a, b, a]).await);
    assert_eq!(names(&first), ["1.jpg", "2.jpg"]);
    let before = desk.stored().await;
    let too_many = add(&desk, &desk.admin, id, &[c, d, e]).await;
    assert_eq!(problem(&too_many), "A request can have up to 4 photos.");
    // Neither is added.
    let again = add(&desk, &desk.admin, id, &[c, a]).await;
    let gone = "That photo's upload wasn't found. Upload it again.";
    assert_eq!(problem(&again), gone);
    assert_eq!(desk.stored().await, before);
    done(add(&desk, &desk.admin, id, &[c, d]).await);
    let fifth = add(&desk, &desk.admin, id, &[f]).await;
    assert_eq!(problem(&fifth), "A request can have up to 4 photos.");
}

/// Somebody else's upload, one of another request, and one that isn't there.
#[tokio::test]
async fn only_one_s_own_upload_is_added() {
    let desk = Desk::new().await;
    let (first, second) = (done_request(&desk).await, done_request(&desk).await);
    let photo = uploaded(&desk, &desk.editor, "a.jpg", jpeg(1)).await;
    let gone = "That photo's upload wasn't found. Upload it again.";

    let by_other = add(&desk, &desk.admin, first, &[&photo]).await;
    assert_eq!(problem(&by_other), gone);
    done(add(&desk, &desk.editor, first, &[&photo]).await);
    let twice = add(&desk, &desk.editor, second, &[&photo]).await;
    assert_eq!(problem(&twice), gone);
    let none = "00000000-0000-4000-8000-000000000001";
    let missing = add(&desk, &desk.editor, second, &[none]).await;
    assert_eq!(problem(&missing), gone);
    let nowhere = add(&desk, &desk.editor, 99, &[none]).await;
    assert_eq!(nowhere.status, 404);
}

#[tokio::test]
async fn a_body_that_isn_t_right_is_told_as_fastapi_does() {
    let desk = Desk::new().await;
    let id = done_request(&desk).await;
    let five = vec!["00000000-0000-4000-8000-000000000001"; 5];
    let mut said = String::new();
    for body in [
        json!({}),
        json!([]),
        json!({"photo_ids": []}),
        json!({"photo_ids": null}),
        json!({"photo_ids": "x"}),
        json!({"photo_ids": five}),
        json!({"photo_ids": ["x", 1, null]}),
        json!({"photo_ids": [], "other": 1}),
    ] {
        let path = format!("/{id}/photos");
        let answer = desk.ask(&desk.admin, Method::POST, &path, &body).await;
        said += &told(body, &answer);
    }
    let body = json!({"photo_ids": ["x"]});
    let answer = desk
        .ask(&desk.admin, Method::POST, "/x/photos", &body)
        .await;
    said += &told("POST /x/photos", &answer);
    for path in ["/x/photos/y", "/1/photos/y"] {
        for method in [Method::GET, Method::DELETE] {
            let answer = desk
                .ask(&desk.admin, method.clone(), path, &json!({}))
                .await;
            said += &told(format!("{method} {path}"), &answer);
        }
    }
    assert_snapshot!(said);
}

// --- Removing ----------------------------------------------------------------------------------

/// Its files go too.
#[tokio::test]
async fn a_photo_is_removed() {
    let desk = Desk::new().await;
    let id = done_request(&desk).await;
    let kept = uploaded(&desk, &desk.admin, "kept.jpg", jpeg(1)).await;
    let gone = uploaded(&desk, &desk.admin, "gone.png", png(1)).await;
    done(add(&desk, &desk.admin, id, &[&kept, &gone]).await);
    assert_eq!(files(&desk).len(), 4);

    // Also by an Editor who didn't add it.
    let seen = done(remove(&desk, &desk.editor, id, &gone).await);

    assert_eq!(names(&seen), ["kept.jpg"]);
    let entry = &seen["history"][0];
    assert_eq!(entry["kind"], "photo_removed");
    assert_eq!(entry["username"], "editor");
    assert_eq!(entry["note"], "gone.png");
    assert!(seen["updated_at"].as_str() >= entry["at"].as_str());
    assert_eq!(files(&desk).len(), 2);
    let missing = download(&desk, &desk.rita, id, &gone, &[]).await;
    assert_eq!(missing.status, 404);
    assert_eq!(remove(&desk, &desk.admin, id, &gone).await.status, 404);
    let left = download(&desk, &desk.rita, id, &kept, &[]).await;
    assert_eq!(left.status, 200);
}

#[tokio::test]
async fn a_photo_is_not_removed_from_another_request_or_later() {
    let desk = Desk::new().await;
    let (id, other) = (done_request(&desk).await, done_request(&desk).await);
    let photo = uploaded(&desk, &desk.admin, "a.jpg", jpeg(1)).await;
    let waiting = uploaded(&desk, &desk.admin, "b.jpg", jpeg(1)).await;
    done(add(&desk, &desk.admin, id, &[&photo]).await);

    for (request, photo) in [(other, &photo), (id, &waiting), (99, &photo)] {
        let answer = remove(&desk, &desk.admin, request, photo).await;
        assert_eq!(answer.status, 404, "{request}");
        let seen = download(&desk, &desk.admin, request, photo, &[]).await;
        assert_eq!(seen.status, 404, "{request}");
    }
    desk.put_in(id, PRINTING).await;
    let answer = remove(&desk, &desk.admin, id, &photo).await;
    let why = "Photos can be added or removed only while the request is Done or Picked Up.";
    assert_eq!(problem(&answer), why);
    assert_eq!(files(&desk).len(), 4);
    desk.put_in(id, PICKED_UP).await;
    done(remove(&desk, &desk.admin, id, &photo).await);
    assert_eq!(files(&desk).len(), 2);
}

// --- Seeing one --------------------------------------------------------------------------------

/// The headers that say what it is, and may differ from one server to the next.
fn headers(answer: &Download) -> String {
    let mut lines = vec![answer.status.to_string()];
    let mut found: Vec<String> = (answer.headers.iter())
        .filter(|(name, _)| !["date", "server"].contains(&name.as_str()))
        .map(|(name, value)| {
            let value = match name.as_str() {
                "etag" => {
                    let tag = value.to_str().unwrap();
                    assert!(tag.len() == 34 && tag.starts_with('"') && tag.ends_with('"'));
                    "<tag>"
                }
                "last-modified" => {
                    httpdate::parse_http_date(value.to_str().unwrap()).unwrap();
                    "<time>"
                }
                "content-length" if answer.status == 200 => {
                    let length: usize = value.to_str().unwrap().parse().unwrap();
                    assert_eq!(length, answer.content.len());
                    "<length>"
                }
                "content-range" => {
                    let value = value.to_str().unwrap();
                    return format!("{name}: {}", value.split('/').next().unwrap());
                }
                _ => value.to_str().unwrap(),
            };
            format!("{name}: {value}")
        })
        .collect();
    found.sort();
    lines.append(&mut found);
    lines.join("\n") + "\n\n"
}

/// As a picture, which a browser never takes for anything else.
#[tokio::test]
async fn a_photo_is_shown_as_an_image() {
    let desk = Desk::new().await;
    let id = done_request(&desk).await;
    let mut said = String::new();
    for (name, content) in [("lamp.jpg", jpeg(1)), ("L%C3%A4mpchen%20(1).png", png(1))] {
        let photo = uploaded(&desk, &desk.admin, name, content).await;
        done(add(&desk, &desk.admin, id, &[&photo]).await);
        let answer = download(&desk, &desk.rita, id, &photo, &[]).await;
        said += &headers(&answer);
        Picture::read(&answer.content);
    }
    assert_snapshot!(said);
}

/// A client can ask for a part. A client that has it already gets it again.
#[tokio::test]
async fn a_part_of_a_photo_can_be_asked_for() {
    let desk = Desk::new().await;
    let id = done_request(&desk).await;
    let photo = uploaded(&desk, &desk.admin, "a.jpg", jpeg(1)).await;
    done(add(&desk, &desk.admin, id, &[&photo]).await);
    let whole = download(&desk, &desk.rita, id, &photo, &[]).await;
    let of = |name: &str| whole.headers[name].to_str().unwrap().to_owned();
    let (tag, time) = (of("etag"), of("last-modified"));
    let weak = format!("W/{tag}");
    let all = &whole.content[..];
    let size = all.len();

    for (asked, expected) in [
        (vec![("Range", "bytes=0-9")], &all[..10]),
        (vec![("Range", "bytes=10-")], &all[10..]),
        (vec![("Range", "bytes=-7")], &all[size - 7..]),
        (vec![("Range", "bytes=5-99999999")], &all[5..]),
        // The same photo as the client has a part of.
        (vec![("Range", "bytes=0-9"), ("If-Range", &tag)], &all[..10]),
        (
            vec![("Range", "bytes=0-9"), ("If-Range", &time)],
            &all[..10],
        ),
    ] {
        let part = download(&desk, &desk.rita, id, &photo, &asked).await;
        assert_eq!(
            (part.status, &part.content[..]),
            (206, expected),
            "{asked:?}"
        );
    }
    for asked in [
        vec![("Range", "bytes=0-9"), ("If-Range", "\"another\"")],
        vec![("Range", "bytes=0-9"), ("If-Range", &weak)],
        vec![("If-None-Match", tag.as_str())],
        vec![("If-None-Match", "*")],
        vec![("If-Modified-Since", time.as_str())],
    ] {
        let answer = download(&desk, &desk.rita, id, &photo, &asked).await;
        assert_eq!(
            (answer.status, &answer.content[..]),
            (200, all),
            "{asked:?}"
        );
    }

    let mut said = String::new();
    for range in [
        "bytes=0-9",
        "bytes=99999999-",
        "bytes=9-3",
        "lines=1-2",
        "x",
    ] {
        let asked = [("Range", range)];
        let answer = download(&desk, &desk.rita, id, &photo, &asked).await;
        let text = if answer.status == 206 {
            "(a part)".into()
        } else {
            String::from_utf8_lossy(&answer.content)
        };
        said += &format!("{range}: {text}\n{}", headers(&answer));
    }
    assert_snapshot!(said);

    // Two parts in one answer.
    let asked = [("Range", "bytes=0-1,5-6")];
    let parts = download(&desk, &desk.rita, id, &photo, &asked).await;
    assert_eq!(parts.status, 206);
    let kind = parts.headers["content-type"].to_str().unwrap();
    let boundary = kind
        .strip_prefix("multipart/byteranges; boundary=")
        .unwrap();
    let part = |range, content: &[u8]| {
        let head = format!(
            "--{boundary}\r\nContent-Type: image/jpeg\r\nContent-Range: bytes {range}/{size}\r\n\r\n"
        );
        [head.as_bytes(), content, b"\r\n"].concat()
    };
    let end = format!("--{boundary}--").into_bytes();
    let expected = [part("0-1", &all[..2]), part("5-6", &all[5..7]), end].concat();
    assert_eq!(parts.content, expected);
}

/// A backup of the database has no files, so one can be missing after it is restored.
#[tokio::test]
async fn a_photo_whose_file_has_gone_is_not_found() {
    let desk = Desk::new().await;
    let id = done_request(&desk).await;
    let photo = uploaded(&desk, &desk.admin, "a.jpg", jpeg(1)).await;
    done(add(&desk, &desk.admin, id, &[&photo]).await);
    let folder = desk.shelf.server.program.folder.path();
    std::fs::remove_dir_all(folder.join("request-files")).unwrap();

    let answer = download(&desk, &desk.rita, id, &photo, &[]).await;
    let text = String::from_utf8(answer.content).unwrap();
    assert_eq!(
        (answer.status, text.as_str()),
        (404, r#"{"detail":"no such photo"}"#)
    );
    // It can still be removed.
    done(remove(&desk, &desk.admin, id, &photo).await);
}

// --- Uploads that nobody saves -----------------------------------------------------------------

/// Make every upload this old.
async fn age(desk: &Desk, offset: &str) {
    let then = time_from_now(offset);
    desk.sql(format!("UPDATE request_photo SET uploaded_at = {then}"))
        .await;
}

/// After a day, when the next is uploaded.
#[tokio::test]
async fn an_upload_that_nobody_saves_goes_after_a_day() {
    let desk = Desk::new().await;
    let id = done_request(&desk).await;
    let saved = uploaded(&desk, &desk.admin, "saved.jpg", jpeg(1)).await;
    done(add(&desk, &desk.admin, id, &[&saved]).await);
    let waiting = uploaded(&desk, &desk.admin, "waiting.jpg", jpeg(1)).await;

    age(&desk, "-23 hours").await;
    uploaded(&desk, &desk.editor, "next.jpg", jpeg(1)).await;
    assert_eq!(files(&desk).len(), 6);
    age(&desk, "-25 hours").await;
    uploaded(&desk, &desk.editor, "last.jpg", jpeg(1)).await;

    // What is saved with a request stays.
    assert_eq!(files(&desk).len(), 4);
    let rows =
        "SELECT group_concat(file_name) FROM (SELECT * FROM request_photo ORDER BY file_name)";
    let rows = desk.shelf.server.value(rows).await.unwrap();
    assert_eq!(rows, "last.jpg,saved.jpg");
    let answer = add(&desk, &desk.admin, id, &[&waiting]).await;
    assert_eq!(answer.status, 422);
    let answer = download(&desk, &desk.rita, id, &saved, &[]).await;
    assert_eq!(answer.status, 200);
}

/// The clean-up waits for its turn to write before it looks. So a photo that is being saved with
/// a request at that moment keeps its files.
#[tokio::test]
async fn an_upload_that_is_saved_during_the_clean_up_keeps_its_files() {
    let desk = Desk::new().await;
    let id = done_request(&desk).await;
    let photo = uploaded(&desk, &desk.admin, "a.jpg", jpeg(1)).await;
    age(&desk, "-25 hours").await;
    let mut other = desk.shelf.server.database().await;
    sqlx::query("BEGIN IMMEDIATE")
        .execute(&mut other)
        .await
        .unwrap();
    let save = format!("UPDATE request_photo SET request_id = {id}");
    sqlx::query(AssertSqlSafe(save))
        .execute(&mut other)
        .await
        .unwrap();

    let next = upload(&desk, &desk.editor, "", jpeg(1));
    let commit = async {
        // By then, the upload waits.
        tokio::time::sleep(Duration::from_secs(2)).await;
        sqlx::query("COMMIT").execute(&mut other).await.unwrap();
    };
    let (next, ()) = tokio::join!(next, commit);

    assert_eq!(next.status, 201, "{}", next.text);
    assert_eq!(files(&desk).len(), 4);
    let answer = download(&desk, &desk.rita, id, &photo, &[]).await;
    assert_eq!(answer.status, 200);
}

/// Many old uploads, each saved while others are uploaded. Each is saved with its files, or gone.
#[tokio::test]
async fn an_upload_is_saved_or_cleaned_up_never_both() {
    let desk = Desk::new().await;
    let mut old = Vec::new();
    for _ in 0..8 {
        let id = done_request(&desk).await;
        old.push((id, uploaded(&desk, &desk.admin, "a.jpg", jpeg(1)).await));
    }
    age(&desk, "-25 hours").await;

    let saves = old.iter().map(|(id, photo)| {
        let path = format!("{REQUESTS}/{id}/photos");
        let request = desk.shelf.server.write(Method::POST, &path, &desk.admin);
        request.json(&json!({"photo_ids": [photo]}))
    });
    let path = format!("{REQUESTS}/photo-uploads");
    let uploads = (0..4).map(|_| {
        let request = desk.shelf.server.write(Method::POST, &path, &desk.editor);
        request.body(jpeg(1))
    });
    let statuses = send_together(saves.chain(uploads).collect::<Vec<_>>()).await;

    let saved = statuses.iter().filter(|status| **status == 200).count();
    let gone = statuses.iter().filter(|status| **status == 422).count();
    assert_eq!((saved + gone, statuses.len()), (8, 12), "{statuses:?}");
    assert_eq!(files(&desk).len(), 2 * (saved + 4));
    for (id, photo) in &old {
        let has_it = !names(&desk.seen(&desk.rita, *id).await).is_empty();
        let answer = download(&desk, &desk.rita, *id, photo, &[]).await;
        assert_eq!(answer.status == 200, has_it);
    }
}
