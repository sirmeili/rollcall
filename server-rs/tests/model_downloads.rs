//! Downloading the model file of a request.

mod support;

use std::fmt::Write as _;
use std::fs::{self, File};
use std::time::{Duration, UNIX_EPOCH};

use insta::assert_snapshot;
use reqwest::Method;
use serde_json::json;
use support::answer::{Answer, send};
use support::callers::cookie;
use support::model_files::{ASCII_STL, binary_stl};
use support::requests::{Desk, REQUESTS};
use support::shelf::told;

/// Request 1, by rita, with an STL that has this name.
async fn with_stl(name: &str) -> Desk {
    let desk = Desk::new().await;
    let upload = desk.uploaded(name, ASCII_STL.to_vec()).await;
    desk.submitted_with(&upload).await;
    let file = File::options().write(true).open(only_file(&desk)).unwrap();
    // Late on 1 November 2026, between two seconds.
    let changed = UNIX_EPOCH + Duration::from_millis(1_793_577_599_750);
    file.set_modified(changed).unwrap();
    desk
}

fn only_file(desk: &Desk) -> std::path::PathBuf {
    let mut files = fs::read_dir(desk.files()).unwrap();
    files.next().unwrap().unwrap().path()
}

async fn download(desk: &Desk, headers: &[(&str, &str)]) -> Answer {
    let path = format!("{REQUESTS}/1/file");
    let request = desk.shelf.server.get(&path);
    let mut request = request.header("Cookie", cookie(&desk.rita));
    for (name, value) in headers {
        request = request.header(*name, *value);
    }
    send(request).await
}

/// Always a file to save, whatever is in it: a browser never shows it as a page.
#[tokio::test]
async fn a_download_is_saved_under_its_own_name() {
    let desk = with_stl("cube.stl").await;
    let mut said = download(&desk, &[]).await.summary();
    // Names of an older release could have more in them.
    for name in [
        "évil_script_.stl",
        "two words, (1)+a=b@c-d~e.stl",
        "\"quoted\" \\ 100% 'x'; *.stl",
        "灯具 😀.stl",
        "",
    ] {
        let name = name.replace('\'', "''");
        desk.sql(format!("UPDATE print_request SET file_name = '{name}'"))
            .await;
        let answer = download(&desk, &[]).await;
        let header = answer.header("content-disposition").unwrap();
        write!(said, "\n\n{name}\n{header}").unwrap();
    }
    desk.sql("UPDATE print_request SET file_name = NULL").await;
    let answer = download(&desk, &[]).await;
    let header = answer.header("content-disposition").unwrap();
    write!(said, "\n\nno name\n{header}").unwrap();
    assert_snapshot!(said);
}

/// For a download that goes on where it stopped.
#[tokio::test]
async fn parts_of_a_file_can_be_asked_for() {
    let desk = with_stl("cube.stl").await;
    let whole = download(&desk, &[]).await;
    let tag = whole.header("etag").unwrap();
    let date = whole.header("last-modified").unwrap();
    let mut said = String::new();
    for headers in [
        &[("Range", "bytes=0-4")][..],
        &[("Range", "bytes=6-")],
        &[("Range", "bytes=-6")],
        &[("Range", "bytes=-600")],
        &[("Range", "bytes=50-600")],
        &[("Range", " Bytes = 3 - 4 , x")],
        &[("Range", "bytes=0-4,5-9")],
        &[("Range", "bytes=57-")],
        &[("Range", "bytes=0-4,57-")],
        &[("Range", "bytes=4-0")],
        &[("Range", "bytes=")],
        &[("Range", "bytes")],
        &[("Range", "lines=0-4")],
        &[("Range", "bytes=0-4"), ("If-Range", tag)],
        &[("Range", "bytes=0-4"), ("If-Range", date)],
        &[("Range", "bytes=0-4"), ("If-Range", "\"another\"")],
        &[("Range", "bytes=0-4"), ("If-Range", &format!("W/{tag}"))],
        // The whole file every time, also to a client that has it.
        &[("If-None-Match", tag)],
        &[("If-None-Match", "*")],
        &[("If-Modified-Since", date)],
        &[("If-Match", "\"another\"")],
    ] {
        writeln!(said, "{headers:?}").unwrap();
        writeln!(said, "{}\n", download(&desk, headers).await.summary()).unwrap();
    }
    assert_snapshot!(said);
}

/// Several parts come in one answer, with a line between them that is another one every time.
#[tokio::test]
async fn several_parts_come_together() {
    let desk = with_stl("cube.stl").await;

    let ranges = [("Range", "bytes=50-,0-4,3-9")];
    let answer = download(&desk, &ranges).await;

    let kind = answer.header("content-type").unwrap();
    let (_, line) = kind.split_once("boundary=").unwrap();
    assert!(line.len() == 26 && line.bytes().all(|c| c.is_ascii_hexdigit()));
    assert_eq!(
        answer.header("content-length").unwrap(),
        answer.text.len().to_string()
    );
    assert_snapshot!(answer.summary().replace(line, "<line>"));
}

/// The largest there is, whole and in part.
#[tokio::test]
async fn a_large_file_arrives_whole() {
    let desk = Desk::new().await;
    // 95 MB, and a little less.
    let mut content = binary_stl("big", 1_992_294);
    for (number, place) in content.chunks_mut(4096).enumerate() {
        place[0] = u8::try_from(number % 128).unwrap();
    }
    let upload = desk.uploaded("big.stl", content.clone()).await;
    desk.submitted_with(&upload).await;

    let whole = download(&desk, &[]).await;
    let range = format!("bytes=70000-{}", content.len() - 70_000);
    let part = download(&desk, &[("Range", &range)]).await;

    assert!(whole.text.as_bytes() == content);
    assert!(part.text.as_bytes() == &content[70_000..=content.len() - 70_000]);
}

async fn with_token(desk: &Desk, token: &str) -> Answer {
    desk.ask_with_token(token, Method::GET, "/1/file", &json!({}))
        .await
}

/// Its requester, also when they are no Requester any more, and Editors and Admins.
#[tokio::test]
async fn whoever_sees_the_request_downloads_its_file() {
    let desk = with_stl("cube.stl").await;
    let server = &desk.shelf.server;
    let mut said = String::new();
    let sessions = [&desk.rita, &desk.sam, &desk.vic, &desk.editor, &desk.admin];
    for session in sessions {
        said += &told(session, &desk.get(session, "/1/file").await);
    }
    for role in ["viewer", "editor", "admin"] {
        let token = server.machine_token(role).await;
        let answer = with_token(&desk, &token).await;
        said += &told(format!("{role}'s token"), &answer);
    }
    let tokens = [
        ("a scanner", desk.shelf.scanner.as_str()),
        ("ADMIN_TOKEN", support::program::ADMIN_TOKEN),
    ];
    for (who, token) in tokens {
        let answer = with_token(&desk, token).await;
        said += &told(who, &answer);
    }
    let nobody = send(server.get(&format!("{REQUESTS}/1/file"))).await;
    said += &told("nobody", &nobody);
    desk.sql("UPDATE user SET requester = 0 WHERE username = 'rita'")
        .await;
    said += &told("a former Requester", &desk.get(&desk.rita, "/1/file").await);
    // Who may is told before what is wrong with the path.
    said += &told("x, by vic", &desk.get(&desk.vic, "/x/file").await);
    said += &told("x", &desk.get(&desk.rita, "/x/file").await);
    said += &told(
        "another method",
        &desk
            .ask(&desk.rita, Method::POST, "/1/file", &json!({}))
            .await,
    );
    said += &told(
        "HEAD",
        &desk
            .ask(&desk.rita, Method::HEAD, "/1/file", &json!({}))
            .await,
    );
    assert_snapshot!(said);
}

#[tokio::test]
async fn there_may_be_nothing_to_download() {
    let desk = with_stl("cube.stl").await;
    desk.submitted(json!({})).await;
    fs::remove_file(only_file(&desk)).unwrap();
    let mut said = String::new();
    for (what, id) in [
        ("gone from the disk", 1),
        ("no file", 2),
        ("no request", 99),
    ] {
        said += &told(what, &desk.get(&desk.rita, &format!("/{id}/file")).await);
    }
    // A folder is no file.
    let stored = desk
        .shelf
        .server
        .value("SELECT file_stored_name FROM print_request WHERE id = 1");
    fs::create_dir(desk.files().join(stored.await.unwrap())).unwrap();
    said += &told("a folder", &desk.get(&desk.rita, "/1/file").await);
    assert_snapshot!(said);
}
