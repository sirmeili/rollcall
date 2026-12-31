//! Uploading a model file: what is kept, under which name, and what is refused.

mod support;

use std::fmt::Write as _;
use std::fs;
use std::io::{Read, Write};
use std::net::TcpStream;
use std::time::Duration;

use insta::assert_snapshot;
use reqwest::Method;
use rstest::rstest;
use serde_json::json;
use sqlx::SqliteConnection;
use support::answer::{Answer, send};
use support::callers::{WRITES, cookie};
use support::model_files::{ASCII_STL, binary_stl, real, three_mf, zip};
use support::requests::{Desk, REQUESTS, request};
use support::server::Server;
use support::shelf::told;
use support::waiting::wait_until;
use tokio::task::JoinSet;
use tokio::time::sleep;

const MB: usize = 1024 * 1024;
const LARGEST: usize = 95 * MB;

fn small_3mf() -> Vec<u8> {
    three_mf("<model/>", &[])
}

// --- What is a model ---------------------------------------------------------------------------

/// A file is known by what is in it. What it is called says nothing.
#[tokio::test]
async fn a_3mf_and_both_kinds_of_stl_are_kept() {
    let desk = Desk::new().await;
    let files = [
        ("lamp.3mf", small_3mf()),
        // The letters of the entry's name don't matter.
        ("lamp.zip", zip(&[("3d/3DMODEL.MODEL", b"<model/>")])),
        (
            "with a comment.3mf",
            with_comment(small_3mf(), b"PK at home"),
        ),
        (
            "after a program.3mf",
            [b"#!/bin/sh\n", &small_3mf()[..]].concat(),
        ),
        ("cube.stl", ASCII_STL.to_vec()),
        ("CUBE.txt", b" \x0b\r\n\tSoLiD".to_vec()),
        ("cube.bin", binary_stl("exported", 2)),
        // Some programs write this word in the header of a binary STL.
        ("solid.stl", binary_stl("solid", 1)),
        ("nothing.stl", binary_stl("", 0)),
    ];
    let mut said = String::new();
    for (name, content) in files {
        let answer = desk.upload(&desk.rita, name, content.clone()).await;
        said += &told(name, &answer);
        assert_eq!(answer.json()["size"], content.len());

        let stored = desk
            .shelf
            .server
            .value("SELECT stored_name FROM request_upload ORDER BY rowid DESC LIMIT 1");
        let stored = stored.await.unwrap();
        assert!(stored.len() == 32 && stored.bytes().all(|c| c.is_ascii_hexdigit()));
        assert_eq!(fs::read(desk.files().join(stored)).unwrap(), content);
    }
    // They are other ones on every run.
    desk.sql("UPDATE request_upload SET stored_name = 'file ' || rowid")
        .await;
    assert_snapshot!(said + &desk.shelf.stored(&["request_upload"]).await);
}

fn with_comment(mut zip: Vec<u8>, comment: &[u8]) -> Vec<u8> {
    let length = zip.len() - 2;
    zip[length] = comment.len().try_into().unwrap();
    zip.extend(comment);
    zip
}

#[tokio::test]
async fn anything_else_is_refused_and_not_kept() {
    let desk = Desk::new().await;
    let mut cut_off = small_3mf();
    cut_off.truncate(cut_off.len() - 30);
    let mut bad_directory = small_3mf();
    let end = bad_directory.len() - 22;
    let start = u32::from_le_bytes(bad_directory[end + 16..end + 20].try_into().unwrap()) as usize;
    bad_directory[start] = b'X';
    let mut short_stl = binary_stl("exported", 2);
    short_stl.pop();
    let files = [
        ("nothing", Vec::new()),
        ("a text", b"just some text, renamed\n".to_vec()),
        (
            "a zip without a model",
            zip(&[("3D/other.model", b"<model/>")]),
        ),
        ("an empty zip", zip(&[])),
        ("a zip that ends early", cut_off),
        ("a zip whose directory is broken", bad_directory),
        ("a binary STL that ends early", short_stl),
        ("a short file", vec![0; 83]),
        ("a page", b"<html>solid</html>".to_vec()),
    ];
    let mut said = String::new();
    for (name, content) in files {
        said += &told(name, &desk.upload(&desk.rita, "lamp.3mf", content).await);
        assert_eq!(desk.number_of_files(), 0, "{name}");
    }
    assert_snapshot!(said);
    assert_eq!(uploads(&desk).await, 0);
}

async fn uploads(desk: &Desk) -> i64 {
    let count = "SELECT count(*) FROM request_upload";
    desk.shelf.server.count(count).await
}

// --- Its name ----------------------------------------------------------------------------------

#[tokio::test]
async fn a_name_has_no_folders_and_nothing_strange() {
    let desk = Desk::new().await;
    let mut said = String::new();
    for name in [
        "lamp.3mf",
        "..\\..\\Desktop/évil<\"name\">.3mf",
        "../../etc/passwd",
        "folder/",
        "",
        " . .. ",
        "...hidden.3mf ",
        "tab\tnew\nline\u{0}\u{7f}\u{200b}.3mf",
        "a  b (1)+c,d=e@f-g_h.3mf",
        "plate; rm -rf $HOME & 'x' `y` #1 %41.3mf",
        // Two characters that are one: e and its accent.
        "cafe\u{301}.3mf",
        "灯具 ランプ лампа 등.3mf",
        // A letter with a sign that is no letter itself, and numbers of every kind.
        "हिन्दी ²½Ⅳ٣①.3mf",
        "😀 lamp\u{a0}\u{2003}x\u{ad}\u{e000}.3mf",
    ] {
        let kept = desk.uploaded(name, small_3mf()).await["name"].clone();
        writeln!(said, "{name:?} -> {kept}").unwrap();
    }
    let stl = desk.uploaded("///", ASCII_STL.to_vec()).await;
    writeln!(said, "an STL without a name -> {}", stl["name"]).unwrap();
    assert_snapshot!(said);
}

#[tokio::test]
async fn a_name_has_at_most_255_characters() {
    let desk = Desk::new().await;
    let longest = "é".repeat(255);

    let kept = desk.uploaded(&longest, small_3mf()).await;
    let refused = desk
        .upload(&desk.rita, &format!("{longest}x"), small_3mf())
        .await;

    assert_eq!(kept["name"], longest);
    assert_snapshot!(told("one more", &refused));
}

/// Without a name in the address, and with two.
#[tokio::test]
async fn the_name_is_optional() {
    let desk = Desk::new().await;
    let mut said = String::new();
    for query in ["", "?name=a.3mf&name=b.3mf", "?name=%ff.3mf&other=1"] {
        let path = format!("{REQUESTS}/uploads{query}");
        let request = desk.shelf.server.write(Method::POST, &path, &desk.rita);
        said += &told(query, &send(request.body(small_3mf())).await);
    }
    assert_snapshot!(said);
}

// --- Who ---------------------------------------------------------------------------------------

/// A Requester who signed in. Not an Admin, unless they are one too.
#[tokio::test]
async fn only_a_requester_uploads() {
    let desk = Desk::on(Server::start()).await;
    let server = &desk.shelf.server;
    let path = format!("{REQUESTS}/uploads");
    let mut said = String::new();
    for session in [&desk.vic, &desk.editor, &desk.admin] {
        said += &told(session, &desk.upload(session, "a.3mf", small_3mf()).await);
    }
    for role in ["viewer", "editor", "admin"] {
        let token = server.machine_token(role).await;
        let request = server.request(Method::POST, &path).bearer_auth(token);
        said += &told(role, &send(request.body(small_3mf())).await);
    }
    for (who, token) in [
        ("a scanner", desk.shelf.scanner.as_str()),
        ("ADMIN_TOKEN", support::program::ADMIN_TOKEN),
    ] {
        let request = server.request(Method::POST, &path).bearer_auth(token);
        said += &told(who, &send(request.body(small_3mf())).await);
    }
    let nobody = server.request(Method::POST, &path).body(small_3mf());
    said += &told("nobody", &send(nobody).await);
    let from_elsewhere = server.request(Method::POST, &path);
    let from_elsewhere = from_elsewhere.header("Cookie", cookie(&desk.rita));
    said += &told(
        "another site",
        &send(from_elsewhere.body(small_3mf())).await,
    );
    // Who may is told before what is wrong with the name.
    let long = desk.upload(&desk.vic, &"x".repeat(300), small_3mf()).await;
    said += &told("a long name", &long);
    assert_snapshot!(said);
    assert_eq!(uploads(&desk).await, 0);
    assert_eq!(desk.number_of_files(), 0);
}

/// Only POST has it. For the others, this is the path of a request.
#[tokio::test]
async fn other_methods_have_the_small_limit() {
    let desk = Desk::new().await;
    let path = format!("{REQUESTS}/uploads");
    let mut said = String::new();
    for method in [Method::GET, Method::PATCH, Method::PUT, Method::DELETE] {
        let request = desk.shelf.server.write(method.clone(), &path, &desk.rita);
        let request = request.header("Content-Type", "application/json");
        said += &told(&method, &send(request.body("{}")).await);
        let request = desk.shelf.server.write(method, &path, &desk.rita);
        said += &told(
            "too large",
            &send(request.body(vec![b' '; 17 * 1024])).await,
        );
    }
    assert_snapshot!(said);
}

// --- Large, slow and unfinished ----------------------------------------------------------------

/// The start of an upload by rita, written by hand. `length` is a header.
fn begin(desk: &Desk, length: &str) -> TcpStream {
    let mut stream = TcpStream::connect(desk.shelf.server.program.address()).unwrap();
    stream
        .set_read_timeout(Some(Duration::from_secs(30)))
        .unwrap();
    let head = format!(
        "POST {REQUESTS}/uploads?name=big.stl HTTP/1.1\r\nHost: a\r\nCookie: {}\r\n{}: {}\r\n\
         {length}\r\n\r\n",
        cookie(&desk.rita),
        WRITES.0,
        WRITES.1
    );
    stream.write_all(head.as_bytes()).unwrap();
    stream
}

fn status(mut stream: TcpStream) -> String {
    let mut start = [0; 12];
    stream.read_exact(&mut start).unwrap();
    String::from_utf8(start.to_vec()).unwrap()
}

/// The length that a client declares is enough to refuse it.
#[tokio::test]
async fn more_than_95_mb_is_refused_before_it_is_sent() {
    let desk = Desk::new().await;

    let stream = begin(&desk, &format!("Content-Length: {}", LARGEST + 1));

    assert_eq!(status(stream), "HTTP/1.1 413");
    assert_eq!(desk.number_of_files(), 0);
}

/// Upload an ASCII STL of this size without saying how large it is. The whole answer.
fn upload_in_pieces(desk: &Desk, size: usize) -> String {
    let mut stream = begin(desk, "Transfer-Encoding: chunked\r\nConnection: close");
    let mut left = size;
    let mut piece = vec![b' '; MB];
    piece[..5].copy_from_slice(b"solid");
    while left > 0 {
        let length = left.min(MB);
        write!(stream, "{length:x}\r\n").unwrap();
        stream.write_all(&piece[..length]).unwrap();
        stream.write_all(b"\r\n").unwrap();
        left -= length;
    }
    stream.write_all(b"0\r\n\r\n").unwrap();
    let mut answer = String::new();
    stream.read_to_string(&mut answer).unwrap();
    answer
}

/// A client can also say nothing about the length. It gets its answer although it sent too much.
#[tokio::test]
async fn an_upload_is_counted_as_it_arrives() {
    let desk = Desk::new().await;

    let largest = upload_in_pieces(&desk, LARGEST);
    let files = desk.number_of_files();
    let too_large = upload_in_pieces(&desk, LARGEST + 1);

    assert!(largest.starts_with("HTTP/1.1 201"), "{largest}");
    assert!(
        largest.contains(&format!("\"size\":{LARGEST},")),
        "{largest}"
    );
    assert!(too_large.starts_with("HTTP/1.1 413"), "{too_large}");
    assert!(too_large.ends_with("{\"detail\":\"Request body too large\"}"));
    assert_eq!(
        (files, desk.number_of_files(), uploads(&desk).await),
        (1, 1, 1)
    );
}

/// Nothing stays of a file whose client goes away, however far it was.
#[rstest]
#[case::with_a_length("Content-Length: 5000000", "solid")]
#[case::in_pieces("Transfer-Encoding: chunked", "5\r\nsolid\r\n")]
#[tokio::test]
async fn an_upload_that_is_cut_off_leaves_nothing(#[case] length: &str, #[case] piece: &str) {
    let desk = Desk::new().await;
    let mut stream = begin(&desk, length);
    stream.write_all(piece.as_bytes()).unwrap();
    wait_until("the file", || desk.number_of_files() == 1).await;

    drop(stream);

    wait_until("the file", || desk.number_of_files() == 0).await;
    assert_eq!(uploads(&desk).await, 0);
}

/// A slow client keeps nobody waiting, and gets its answer in the end.
#[tokio::test]
async fn a_slow_upload_holds_nothing_up() {
    let desk = Desk::new().await;
    let mut slow = begin(&desk, "Content-Length: 10");
    slow.write_all(b"solid").unwrap();
    wait_until("the file", || desk.number_of_files() == 1).await;

    // The database isn't kept either: this writes.
    let other = desk.upload(&desk.sam, "cube.stl", ASCII_STL.to_vec()).await;
    slow.write_all(b" cube").unwrap();

    assert_eq!(other.status, 201);
    assert_eq!(status(slow), "HTTP/1.1 201");
}

// --- Until a request has it --------------------------------------------------------------------

/// The request gets the file and what was read from it, and the upload is gone.
#[tokio::test]
async fn an_upload_becomes_the_file_of_a_request() {
    let desk = Desk::new().await;
    let upload = desk
        .uploaded("plates.3mf", real("sliced-all-plates.gcode.3mf"))
        .await;

    let request = desk.submitted_with(&upload).await;

    assert_eq!(
        request["file"],
        json!({"name": "plates.3mf", "size": upload["size"], "kind": "3mf", "missing": false})
    );
    assert_eq!(request["model_details"], upload["details"]);
    assert_eq!((uploads(&desk).await, desk.number_of_files()), (0, 1));
    let list = desk.get(&desk.rita, "").await.json();
    assert_eq!(list[0]["model"], "file");
}

/// Two uploads that nobody has claimed: one is a day and a minute old, the other not quite a day.
async fn two_old_uploads(desk: &Desk) {
    fs::create_dir_all(desk.files()).unwrap();
    for (number, minutes) in [(1, 24 * 60 + 1), (2, 24 * 60 - 5)] {
        let id = format!("{number}").repeat(32);
        desk.sql(format!(
            "INSERT INTO request_upload (id, user_id, stored_name, file_name, size, sha256, kind,
                                         model_details, created_at)
             VALUES ('{id}', 4, 'old-{number}', 'Lamp.stl', 12, 'a hash', 'stl', 'null',
                     strftime('%Y-%m-%d %H:%M:%f000', 'now', '-{minutes} minutes'))"
        ))
        .await;
        fs::write(desk.files().join(format!("old-{number}")), "a model").unwrap();
    }
}

fn is_kept(desk: &Desk, stored_name: &str) -> bool {
    desk.files().join(stored_name).exists()
}

#[tokio::test]
async fn an_upload_that_nobody_claims_is_deleted_after_a_day() {
    let desk = Desk::new().await;
    two_old_uploads(&desk).await;

    desk.uploaded("cube.stl", ASCII_STL.to_vec()).await;

    assert_eq!(
        (is_kept(&desk, "old-1"), is_kept(&desk, "old-2")),
        (false, true)
    );
    assert_eq!((uploads(&desk).await, desk.number_of_files()), (2, 2));
}

/// Cleaning up waits for its turn to write, so a request that is being saved with the upload keeps
/// its file.
#[tokio::test]
async fn an_upload_is_claimed_or_deleted_but_never_both() {
    let desk = Desk::new().await;
    two_old_uploads(&desk).await;
    let mut saving = desk.shelf.server.database().await;
    let run = async |saving: &mut SqliteConnection, sql: &'static str| {
        sqlx::raw_sql(sql).execute(saving).await.unwrap();
    };
    run(&mut saving, "BEGIN IMMEDIATE").await;

    let mut other = begin(&desk, &format!("Content-Length: {}", ASCII_STL.len()));
    other.write_all(ASCII_STL).unwrap();
    sleep(Duration::from_secs(1)).await;
    let while_saving = is_kept(&desk, "old-1");
    run(
        &mut saving,
        "DELETE FROM request_upload WHERE stored_name = 'old-1'; COMMIT",
    )
    .await;

    assert_eq!(status(other), "HTTP/1.1 201");
    assert!(while_saving);
    assert!(is_kept(&desk, "old-1"));
}

/// Many at once, each with an upload that is just being cleaned up.
#[tokio::test]
async fn no_request_is_saved_without_its_file() {
    const UPLOADS: usize = 12;
    let desk = Desk::new().await;
    let stl = || ASCII_STL.to_vec();
    let mut ids = Vec::new();
    for _ in 0..UPLOADS {
        ids.push(desk.uploaded("cube.stl", stl()).await["id"].clone());
    }
    desk.sql("UPDATE request_upload SET created_at = '2026-11-01 08:00:00.000000'")
        .await;

    let saving = ids.iter().map(|id| {
        let new = desk.shelf.server.write(Method::POST, REQUESTS, &desk.rita);
        send(new.json(&request(json!({"upload_id": id}))))
    });
    let saving: JoinSet<Answer> = saving.collect();
    let (saved, cleaned) =
        tokio::join!(saving.join_all(), desk.upload(&desk.sam, "cube.stl", stl()),);

    assert_eq!(cleaned.status, 201);
    for answer in &saved {
        let body = answer.json();
        match answer.status {
            201 => assert_eq!(body["file"]["missing"], false),
            _ => assert_eq!(answer.status, 422, "{body}"),
        }
    }
    let claimed = saved.iter().filter(|answer| answer.status == 201).count();
    assert_eq!(
        (uploads(&desk).await, desk.number_of_files()),
        (1, claimed + 1)
    );
}
