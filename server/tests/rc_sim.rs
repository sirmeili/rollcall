//! `rc-sim`, run as a process: what it sends, prints and exits with.

mod support;

use std::fs::{self, File};
use std::io::Write;
use std::net::TcpListener;
use std::path::Path;
use std::sync::{Arc, Mutex};
use std::thread;

use axum::Router;
use axum::http::{HeaderMap, Method, Uri};
use axum::response::{IntoResponse, Response};
use insta::{assert_json_snapshot, assert_snapshot};
use rollcall::decoder::{SyntheticTag, decode, to_hex};
use rstest::rstest;
use serde_json::{Value, json};
use support::callers::hash;
use support::saved::SavedDatabase;
use support::server::Server;
use support::tool::{Ran, Tool};
use tempfile::TempDir;
use zip::ZipWriter;
use zip::write::SimpleFileOptions;

const TOKEN: &str = "rcd_shelf-token";
const EVENT_ID: &str = "0f8fad5b-d9cb-469f-a165-70867728950e";
/// Made up: the real one is never in the repository.
const SALT: [u8; 16] = [0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15];

fn new_folder() -> TempDir {
    tempfile::tempdir().unwrap()
}

fn write_tag(file: &Path, tag: &SyntheticTag) {
    fs::write(file, tag.image(None).unwrap()).unwrap();
}

/// Run it in `folder` without a server.
fn run(folder: &TempDir, arguments: &[&str]) -> Ran {
    Tool::new("rc-sim", folder.path())
        .arguments(arguments)
        .run()
}

/// A server, and a folder with tag dumps that `rc-sim scan` sends to it.
struct Shelf {
    server: Server,
    dumps: TempDir,
}

impl Shelf {
    async fn new() -> Self {
        let server = Server::start();
        // The device that rc-sim says it is, if it isn't told otherwise.
        let hash = hash(TOKEN);
        server
            .sql(&format!(
                "INSERT INTO device (id, name, token_hash, created_at)
                 VALUES ('simulator', 'Simulator', '{hash}', '2026-11-01 08:00:00.000000')"
            ))
            .await;
        Self {
            server,
            dumps: new_folder(),
        }
    }

    fn tag(&self, name: &str) -> SyntheticTag {
        let tag = SyntheticTag::default();
        write_tag(&self.dumps.path().join(name), &tag);
        tag
    }

    /// `rc-sim scan`, with the server and token from the environment.
    fn scan(&self, arguments: &[&str]) -> Ran {
        Tool::new("rc-sim", self.dumps.path())
            .arguments(&[&["scan"], arguments].concat())
            .set("RC_SERVER", &self.address())
            .set("RC_TOKEN", TOKEN)
            .run()
    }

    fn address(&self) -> String {
        format!("http://{}", self.server.program.address())
    }
}

fn answer(ran: &Ran) -> Value {
    assert_eq!(ran.code, 0, "{ran:?}");
    serde_json::from_str(&ran.stdout).unwrap()
}

/// The values at `pointers` differ each time, so a snapshot can't hold them.
fn with_placeholders(mut value: Value, pointers: &[&str]) -> Value {
    for pointer in pointers {
        *value.pointer_mut(pointer).unwrap() = json!("[new each time]");
    }
    value
}

// --- scan ---------------------------------------------------------------------------------------

#[tokio::test]
async fn a_spool_goes_through_its_life() {
    let shelf = Shelf::new().await;
    shelf.tag("black.bin");

    let mut output = String::new();
    for action in ["lookup", "received", "opened", "empty"] {
        let ran = shelf.scan(&["black.bin", "--action", action]);
        assert_eq!((ran.code, ran.stderr.as_str()), (0, ""));
        output += &ran.stdout;
    }

    assert_snapshot!(output);
}

#[tokio::test]
async fn several_dumps_are_sent_in_order() {
    let shelf = Shelf::new().await;
    for name in ["roll1.bin", "roll2.bin", "roll3.bin"] {
        shelf.tag(name);
    }

    let ran = shelf.scan(&["roll2.bin", "roll1.bin", "roll3.bin", "--action=received"]);

    assert_snapshot!(ran.summary());
}

/// PowerShell passes wildcards on as they are.
#[tokio::test]
async fn wildcards_are_expanded_in_order_of_name() {
    let shelf = Shelf::new().await;
    for name in ["b.bin", "a.bin", "c.bin", "d.zip", ".e.bin", "[x].bin"] {
        shelf.tag(name);
    }

    let ran = shelf.scan(&["?.bin", "[x].bin", "[cd].*", "*.rar", "--action", "lookup"]);

    assert_snapshot!(ran.summary());
}

#[tokio::test]
async fn a_scan_can_be_sent_again() {
    let shelf = Shelf::new().await;
    shelf.tag("t.bin");
    let arguments = [
        "t.bin",
        "--action",
        "opened",
        "--event-id",
        EVENT_ID,
        "--json",
    ];

    let first = shelf.scan(&arguments);
    let second = shelf.scan(&arguments);

    assert_eq!(answer(&first)["feedback"], "ok_created");
    assert_eq!(first, second);
    let events = shelf.server.value("SELECT count(*) FROM event").await;
    assert_eq!(events.as_deref(), Some("1"));
}

#[tokio::test]
async fn the_whole_answer_can_be_shown() {
    let shelf = Shelf::new().await;
    shelf.tag("t.bin");
    let at = "2026-10-01T09:00:00+02:00";

    let ran = shelf.scan(&["t.bin", "--action", "received", "--at", at, "--json"]);

    let answer = answer(&ran);
    assert_eq!(answer["spool"]["received_at"], at);
    // Two spaces for each level, as Python's json.dumps.
    assert!(ran.stdout.starts_with("{\n  \""), "{}", ran.stdout);
    let new_each_time = ["/event_id"];
    assert_json_snapshot!(with_placeholders(answer, &new_each_time));
}

/// Files that can't be sent don't stop the others, and no UID is printed.
#[tokio::test]
async fn unusable_files_are_reported_without_their_uid() {
    let shelf = Shelf::new().await;
    let tag = shelf.tag("good.bin");
    let uid = to_hex(&tag.tag_uid);
    write_tag(
        &shelf
            .dumps
            .path()
            .join(format!("{uid}-PLA_Basic-Black.bin")),
        &tag,
    );
    let broken = format!("{uid}-broken.bin");
    fs::write(shelf.dumps.path().join(&broken), "short").unwrap();
    let missing = format!("{}_missing.bin", uid.to_lowercase());

    let ran = shelf.scan(&[
        &broken,
        &missing,
        ".",
        &format!("{uid}-PLA_Basic-Black.bin"),
        "good.bin",
        &format!("{uid}.*"),
    ]);

    let output = ran.summary();
    assert!(!output.to_uppercase().contains(&uid), "{output}");
    assert_snapshot!(output);
}

#[tokio::test]
async fn a_refusal_is_reported() {
    let shelf = Shelf::new().await;
    shelf.tag("t.bin");

    let ran = shelf.scan(&["t.bin", "--token", "rcd_wrong"]);
    assert_snapshot!(ran.summary(), @r"
    exit code 1
    --- stdout
    --- stderr
    t.bin: HTTP 401 Not signed in or invalid token
    ");

    // The server's list of what is wrong, as Python shows it.
    let ran = shelf.scan(&["t.bin", "--device-id", ""]);
    assert_snapshot!(ran.summary());
}

#[test]
fn nothing_is_sent_without_what_is_needed() {
    let folder = new_folder();
    let mut output = String::new();
    for arguments in [
        &["scan", "a.bin"] as &[&str],
        &["scan", "a.bin", "--token", ""],
        &[
            "scan",
            "a.bin",
            "--token",
            "t",
            "--at",
            "2026-10-01T09:00:00",
        ],
        &["scan", "a.bin", "--token", "t", "--at", "2026-10-01"],
        &[
            "scan",
            "a.bin",
            "b.bin",
            "--token",
            "t",
            "--event-id",
            EVENT_ID,
        ],
        &["scan", "missing.bin", "--token", "t"],
    ] {
        output += &format!(
            "$ {}\n{}\n",
            arguments.join(" "),
            run(&folder, arguments).summary()
        );
    }
    assert_snapshot!(output);
}

#[test]
fn a_server_that_cannot_be_reached_ends_the_run() {
    let folder = new_folder();
    for name in ["a.bin", "b.bin"] {
        write_tag(&folder.path().join(name), &SyntheticTag::default());
    }
    // A port that was free a moment ago.
    let port = TcpListener::bind("127.0.0.1:0").unwrap().local_addr();
    let nothing = format!("http://{}", port.unwrap());
    let mut output = String::new();
    for server in [
        nothing.as_str(),
        "http://nowhere.invalid",
        "file:///etc/passwd",
        "ftp://example.com/x",
        "localhost:8000",
    ] {
        let ran = run(
            &folder,
            &["scan", "a.bin", "b.bin", "--token", "t", "--server", server],
        );
        let shown = if server == nothing {
            "http://nothing"
        } else {
            server
        };
        output += &format!("$ --server {shown}\n{}\n", ran.summary());
    }
    assert_snapshot!(output);
}

// --- What is sent -------------------------------------------------------------------------------

#[derive(Debug)]
struct Request {
    line: String,
    headers: HeaderMap,
    body: Value,
}

/// A server that records each request, and gives the same answer to all.
struct FakeServer {
    address: String,
    requests: Arc<Mutex<Vec<Request>>>,
}

impl FakeServer {
    fn start(status: u16, headers: &'static [(&str, &str)], body: &'static str) -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        listener.set_nonblocking(true).unwrap();
        let address = format!("http://{}", listener.local_addr().unwrap());
        let requests = Arc::<Mutex<Vec<Request>>>::default();
        let recorded = requests.clone();
        let routes = Router::new().fallback(
            async move |method: Method,
                        uri: Uri,
                        headers_sent: HeaderMap,
                        sent: String|
                        -> Response {
                recorded.lock().unwrap().push(Request {
                    line: format!("{method} {uri}"),
                    headers: headers_sent,
                    body: serde_json::from_str(&sent).unwrap_or_default(),
                });
                let mut answer = body.into_response();
                *answer.status_mut() = status.try_into().unwrap();
                for (name, value) in headers {
                    answer.headers_mut().insert(*name, value.parse().unwrap());
                }
                answer
            },
        );
        thread::spawn(|| {
            let runtime = tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()
                .unwrap();
            runtime.block_on(async {
                let listener = tokio::net::TcpListener::from_std(listener).unwrap();
                axum::serve(listener, routes).await.unwrap();
            });
        });
        Self { address, requests }
    }

    fn scan(&self, file: &Path, more: &[&str]) -> Ran {
        let arguments = ["scan", file.to_str().unwrap(), "--server", &self.address];
        Tool::new("rc-sim", file.parent().unwrap())
            .arguments(&[&arguments, more].concat())
            .set("RC_TOKEN", "from-env")
            .run()
    }

    fn requests(&self) -> Vec<Request> {
        std::mem::take(&mut self.requests.lock().unwrap())
    }
}

const LOOKED_UP: &str = r#"{"feedback": "ok", "state": "unknown", "spool": null,
    "product": null, "actions": [null, "received"], "suggested": null, "placeholder": true}"#;

fn one_tag(folder: &TempDir) -> (std::path::PathBuf, SyntheticTag) {
    let tag = SyntheticTag::default();
    let file = folder.path().join("t.bin");
    write_tag(&file, &tag);
    (file, tag)
}

#[test]
fn a_scan_has_the_tag_without_its_keys() {
    let folder = new_folder();
    let (file, tag) = one_tag(&folder);
    let server = FakeServer::start(200, &[], LOOKED_UP);

    let ran = server.scan(&file, &[]);

    assert_snapshot!(ran.summary(), @r"
    exit code 0
    --- stdout
    t.bin: ok | unknown product | new spool | unknown (manual placeholder) | keys: - / received | suggested: -
    --- stderr
    ");
    let [request] = &server.requests()[..] else {
        panic!("not one request")
    };
    assert_eq!(request.line, "POST /api/v1/scans");
    assert_eq!(request.headers["Authorization"], "Bearer from-env");
    assert_eq!(request.headers["Content-Type"], "application/json");
    let mut body = request.body.clone();
    let event_id = body["event_id"].take();
    let version = event_id.as_str().unwrap().as_bytes()[14];
    assert_eq!(version, b'4', "{event_id} is not random");
    assert_eq!(
        body,
        json!({
            "event_id": null,
            "device_id": "simulator",
            "action": "lookup",
            "tag_uid": to_hex(&tag.tag_uid),
            "blocks": tag.data_blocks().unwrap(),
            "read_ok": true,
            "fw_version": "simulator",
        })
    );
}

#[test]
fn a_scan_has_the_options_that_were_given() {
    let folder = new_folder();
    let (file, _) = one_tag(&folder);
    let server = FakeServer::start(200, &[], LOOKED_UP);
    let braces = "{0F8FAD5B-D9CB469F-A165-70867728950E}";

    // A slash at the end of the server's address is left out, and options can be shortened.
    let with_slash = format!("{}//", server.address);
    let ran = server.scan(
        &file,
        &[
            "--dev",
            "shelf",
            "--event-id",
            braces,
            "--act=empty",
            "--tok",
            "given",
            "--se",
            &with_slash,
        ],
    );
    assert_eq!(ran.code, 0, "{ran:?}");

    let [request] = &server.requests()[..] else {
        panic!("not one request")
    };
    assert_eq!(request.line, "POST /api/v1/scans");
    assert_eq!(request.headers["Authorization"], "Bearer given");
    assert_eq!(request.body["device_id"], "shelf");
    assert_eq!(request.body["event_id"], EVENT_ID);
    assert_eq!(request.body["action"], "empty");
}

/// Each form that Python's `datetime.fromisoformat` reads, and how it is sent.
#[test]
fn the_time_is_sent_with_its_zone() {
    let folder = new_folder();
    let (file, _) = one_tag(&folder);
    let server = FakeServer::start(200, &[], LOOKED_UP);
    let mut output = String::new();
    for at in [
        "2026-11-01T09:00:00+00:00",
        "2026-11-01T09:00:00Z",
        "2026-11-01 09:00-05:00",
        "20261101T0900+0530",
        "2026-11-01T09Z",
        "2026-W44-7T09:00:30.5Z",
        "2026W447T090030,1234567Z",
        "2026-W44T09:00Z",
        "2026-11-01T09:00:00.000+00:00:30",
        "2026-11-01T09:00+01:00:00.5",
        "2026-11-01",
        "2026-11-01T",
        "2026-11-01T09:00z",
        "2026-11-01T24:00Z",
        "2026-11-01T9:00Z",
        "2026-11-01T09:00:00.Z",
        "2026-11-01T09:0030Z",
        "2026-13-01T09:00Z",
        "2026-02-29T09:00Z",
        "2026-11-01T09:00+24:00",
        "2026-1101T09:00Z",
        "yesterday",
        "",
    ] {
        let ran = server.scan(&file, &["--at", at]);
        let sent = server
            .requests()
            .pop()
            .map(|request| request.body["scanned_at"].clone());
        let said = ran.stderr.lines().last().unwrap_or_default();
        output += &format!(
            "{at:?}: {} {}\n",
            ran.code,
            sent.map_or(said.to_owned(), |sent| sent.to_string())
        );
    }
    assert_snapshot!(output);
}

#[rstest]
#[case::text(500, "text/plain", "not json")]
#[case::nothing(502, "text/plain", "")]
#[case::text_as_ok(200, "text/plain", "not json")]
#[case::no_detail(409, "application/json", r#"{"error": 1}"#)]
#[case::a_detail(
    422,
    "application/json",
    r#"{"detail": {"a": [true, null, 1.0, "it's"]}}"#
)]
fn any_answer_is_reported(#[case] status: u16, #[case] _kind: &str, #[case] body: &'static str) {
    let folder = new_folder();
    let (file, _) = one_tag(&folder);
    let server = FakeServer::start(status, &[], body);

    let ran = server.scan(&file, &[]);

    // The words for text that isn't JSON are each language's own.
    let output = ran.summary();
    let output = match output.split_once("cannot reach the server: ") {
        Some((start, _)) => format!("{start}cannot reach the server: [why]\n"),
        None => output,
    };
    assert_snapshot!(format!("answer_{status}"), output);
}

/// Python followed the first kind as a GET, and didn't follow the second.
#[rstest]
#[case(302, &["POST /api/v1/scans", "GET /elsewhere"])]
#[case(307, &["POST /api/v1/scans"])]
fn a_scan_is_not_sent_somewhere_else(#[case] status: u16, #[case] lines: &[&str]) {
    let folder = new_folder();
    let (file, _) = one_tag(&folder);
    let server = FakeServer::start(status, &[("Location", "/elsewhere")], "{}");

    let ran = server.scan(&file, &[]);

    assert_eq!(ran.code, 1);
    let requests = server.requests();
    let sent: Vec<&str> = requests
        .iter()
        .map(|request| request.line.as_str())
        .collect();
    assert_eq!(sent[..lines.len()], *lines);
    if status == 307 {
        assert_eq!(sent.len(), 1);
        assert_eq!(ran.stderr, "t.bin: HTTP 307 \n");
    }
}

// --- Dumps --------------------------------------------------------------------------------------

/// A ZIP with these files, as BambuTagScanner's Export button makes.
fn write_zip(file: &Path, entries: &[(&str, &[u8])]) {
    let mut archive = ZipWriter::new(File::create(file).unwrap());
    for (name, bytes) in entries {
        archive
            .start_file(*name, SimpleFileOptions::default())
            .unwrap();
        archive.write_all(bytes).unwrap();
    }
    archive.finish().unwrap();
}

#[test]
fn a_bambutagscanner_export_is_read_without_its_key_files() {
    let folder = new_folder();
    let tag = SyntheticTag::default();
    let stem = format!("{}-PLA_Basic-Black", to_hex(&tag.tag_uid));
    let file = folder.path().join("export.zip");
    write_zip(
        &file,
        &[
            (&format!("dumps/{stem}.BIN"), &tag.image(None).unwrap()),
            (&format!("dumps/{stem}-key.bin"), &[0; 96]),
            (&format!("dumps/{stem}.dic"), b"FFFFFFFFFFFF\n"),
        ],
    );
    let server = FakeServer::start(200, &[], LOOKED_UP);

    let ran = server.scan(&file, &[]);

    assert_eq!(ran.code, 0, "{ran:?}");
    assert!(
        ran.stdout
            .starts_with("********-PLA_Basic-Black.BIN: ok | ")
    );
    assert_eq!(
        server.requests()[0].body["blocks"],
        json!(tag.data_blocks().unwrap())
    );
}

#[test]
fn dumps_that_cannot_be_used_are_refused() {
    let folder = new_folder();
    let image = SyntheticTag::default().image(None).unwrap();
    let path = |name: &str| folder.path().join(name);
    write_zip(&path("two.zip"), &[("a.bin", &image), ("b.bin", &image)]);
    write_zip(&path("none.zip"), &[("readme.txt", b"nothing here")]);
    write_zip(&path("big.zip"), &[("big.bin", &vec![0; 10_000_000])]);
    for size in [0, 1023, 1025, 4096] {
        fs::write(path(&format!("{size}.bin")), vec![0; size]).unwrap();
    }

    let ran = run(
        &folder,
        &[
            "scan",
            "two.zip",
            "none.zip",
            "big.zip",
            "0.bin",
            "1023.bin",
            "1025.bin",
            "4096.bin",
            "missing.bin",
            "--token",
            "t",
        ],
    );

    assert_snapshot!(ran.summary());
}

// --- generate -----------------------------------------------------------------------------------

#[test]
fn generate_writes_a_tag_with_the_chosen_product() {
    let folder = new_folder();

    let ran = run(&folder, &["generate", "./default.bin"]);
    assert_snapshot!(ran.summary(), @r"
    exit code 0
    --- stdout
    wrote default.bin (PLA Basic 000000FF)
    --- stderr
    ");
    let ran = run(
        &folder,
        &[
            "generate",
            "white.bin",
            "--color",
            "ffffffff",
            "--detailed-type",
            "PLA Matte",
            "--type",
            "PLA-S",
            "--material-id",
            "GFA01",
            "--variant-id",
            "A01-W2",
        ],
    );
    assert_snapshot!(ran.summary(), @r"
    exit code 0
    --- stdout
    wrote white.bin (PLA Matte FFFFFFFF)
    --- stderr
    ");

    let read = |name: &str| {
        let image = fs::read(folder.path().join(name)).unwrap();
        assert_eq!(image.len(), 1024);
        let blocks = rollcall::decoder::strip_trailers(&image).unwrap();
        let blocks: Vec<String> = blocks.into_iter().map(to_hex).collect();
        decode(&blocks).unwrap()
    };
    // Every tag has its own UIDs. The rest is the same each time.
    let default = serde_json::to_value(read("default.bin")).unwrap();
    assert_ne!(default["tray_uid"], json!(read("white.bin").tray_uid));
    assert_json_snapshot!(with_placeholders(default, &["/tag_uid", "/tray_uid"]));
    let white = read("white.bin");
    assert_eq!(white.color_rgba, "FFFFFFFF");
    assert_eq!(white.detailed_filament_type, "PLA Matte");
    assert_eq!(white.filament_type, "PLA-S");
    assert_eq!(white.material_id, "GFA01");
    assert_eq!(white.variant_id, "A01-W2");
}

#[test]
fn generate_overwrites_only_with_force() {
    let folder = new_folder();
    let file = folder.path().join("t.bin");
    fs::write(&file, "keep").unwrap();

    let ran = run(&folder, &["generate", "t.bin"]);
    assert_snapshot!(ran.summary(), @r"
    exit code 2
    --- stdout
    --- stderr
    t.bin exists; use --force to overwrite
    ");
    assert_eq!(fs::read(&file).unwrap(), b"keep");

    assert_eq!(run(&folder, &["generate", "t.bin", "--force"]).code, 0);
    assert_eq!(fs::read(&file).unwrap().len(), 1024);
}

#[test]
fn generate_refuses_values_that_do_not_fit() {
    let folder = new_folder();
    let mut output = String::new();
    for option in [
        ["--variant-id", "MUCH-TOO-LONG"],
        ["--type", "it's a long name"],
        ["--type", "it's a longer name"],
        ["--detailed-type", "PLÄ"],
        ["--color", "blue"],
    ] {
        let ran = run(&folder, &["generate", "t.bin", option[0], option[1]]);
        output += &format!("$ {}\n{}\n", option.join(" "), ran.summary());
        let _ = fs::remove_file(folder.path().join("t.bin"));
    }
    assert_snapshot!(output);
}

// --- check-salt ---------------------------------------------------------------------------------

fn check_salt(folder: &TempDir, salt: &str, files: &[&str]) -> Ran {
    Tool::new("rc-sim", folder.path())
        .arguments(&[&["check-salt"], files].concat())
        .set("BAMBU_KDF_SALT", salt)
        .run()
}

/// Write a dump whose keys come from `SALT`, and return its UID.
fn write_salted(file: &Path) -> String {
    let tag = SyntheticTag::default();
    fs::write(file, tag.image(Some(&SALT)).unwrap()).unwrap();
    to_hex(&tag.tag_uid)
}

#[test]
fn the_right_salt_is_confirmed() {
    let folder = new_folder();
    let uid = write_salted(&folder.path().join("a.bin"));
    fs::rename(
        folder.path().join("a.bin"),
        folder.path().join(format!("{uid}-PLA.bin")),
    )
    .unwrap();

    let ran = check_salt(&folder, &to_hex(&SALT), &["*.bin"]);

    assert_snapshot!(ran.summary(), @r"
    exit code 0
    --- stdout
    dump 1: 16 of 16 sector keys match
    BAMBU_KDF_SALT is correct.
    --- stderr
    ");
}

#[test]
fn a_wrong_salt_and_unreadable_dumps_are_reported() {
    let folder = new_folder();
    write_salted(&folder.path().join("a.bin"));

    let ran = check_salt(&folder, &"00".repeat(16), &["a.bin", "missing.bin"]);
    assert_snapshot!(ran.summary(), @r"
    exit code 1
    --- stdout
    dump 1: 0 of 16 sector keys match
    BAMBU_KDF_SALT does not match.
    --- stderr
    dump 2: cannot read: not a file
    ");
    let ran = check_salt(&folder, &to_hex(&SALT), &["a.bin", "missing.bin"]);
    assert_snapshot!(ran.summary(), @r"
    exit code 1
    --- stdout
    dump 1: 16 of 16 sector keys match
    BAMBU_KDF_SALT does not match.
    --- stderr
    dump 2: cannot read: not a file
    ");
}

#[test]
fn check_salt_needs_a_salt() {
    let folder = new_folder();
    write_salted(&folder.path().join("a.bin"));

    let ran = check_salt(&folder, "", &["a.bin"]);
    assert_snapshot!(ran.summary(), @r"
    exit code 2
    --- stdout
    --- stderr
    Set the salt first: Settings > Scanners, or BAMBU_KDF_SALT in server/.env.
    ");

    // It is found in a .env file too, as the server finds it.
    let env = format!("BAMBU_KDF_SALT={}\n", to_hex(&SALT));
    fs::write(folder.path().join(".env"), env).unwrap();
    assert_eq!(run(&folder, &["check-salt", "a.bin"]).code, 0);
}

/// A mistake in the setting is an error, and its value isn't shown.
#[test]
fn an_unusable_salt_is_refused() {
    let folder = new_folder();
    write_salted(&folder.path().join("a.bin"));
    for salt in ["abc", "not hex, but secret", &"00".repeat(65)] {
        let ran = check_salt(&folder, salt, &["a.bin"]);
        assert_eq!(ran.code, 1, "{ran:?}");
        assert!(ran.stderr.to_uppercase().contains("BAMBU_KDF_SALT"));
        assert!(!ran.stderr.contains("but secret"), "{}", ran.stderr);
    }
}

#[tokio::test]
async fn the_salt_saved_in_the_app_wins() {
    let saved = SavedDatabase::new();
    write_salted(&saved.folder.path().join("a.bin"));
    let run = |salt: &str, key: &str| {
        let tool = saved.tool("rc-sim").arguments(&["check-salt", "a.bin"]);
        tool.set("BAMBU_KDF_SALT", salt)
            .set("SETTINGS_KEY", key)
            .run()
    };
    let key = support::saved::settings_key();

    // Nothing saved.
    assert_eq!(run(&to_hex(&SALT), &key).code, 0);

    saved.save_secret("bambu_kdf_salt", &to_hex(&SALT)).await;
    assert_eq!(run(&"00".repeat(16), &key).code, 0);

    // The key may also be in a file beside the database.
    let key_file = saved.folder.path().join("settings.key");
    fs::write(&key_file, format!("{key}\n")).unwrap();
    assert_eq!(run("", "").code, 0);
    fs::remove_file(&key_file).unwrap();
    let ran = run("", "");
    assert_snapshot!(ran.summary(), @r"
    exit code 2
    --- stdout
    --- stderr
    The salt saved in the app can't be read without its key.
    ");
    assert!(!key_file.exists());

    // Turned off in the app.
    saved.save_secret("bambu_kdf_salt", "").await;
    let ran = run(&to_hex(&SALT), &key);
    assert_snapshot!(ran.summary(), @r"
    exit code 2
    --- stdout
    --- stderr
    Set the salt first: Settings > Scanners, or BAMBU_KDF_SALT in server/.env.
    ");
}

// --- Options ------------------------------------------------------------------------------------

#[test]
fn help_and_mistakes_in_the_options_are_shown_as_before() {
    let folder = new_folder();
    let mut output = String::new();
    for arguments in [
        &[] as &[&str],
        &["-h"],
        &["scan", "--help"],
        &["scan", "--he"],
        &["generate", "-h"],
        &["check-salt", "-h"],
        &["what"],
        &["--what"],
        &["--what", "generate", "t.bin", "u.bin", "--which"],
        &["scan"],
        &["check-salt"],
        &["generate", "--color"],
        &["scan", "a", "--action", "eaten"],
        &["scan", "a", "--action"],
        &["scan", "a", "--at", "it's now"],
        &["scan", "a", "--event-id", "1"],
        &["scan", "a", "--json=yes"],
        &["scan", "a", "--a", "empty"],
        &["scan", "a", "--a=empty"],
        &["scan", "a", "--token", "t", "b"],
        &["scan", "-x", "a", "--token", "t"],
        &["scan", "--token", "-5", "-1.5"],
        &["scan", "--token", "-t", "a"],
        &["scan", "--token", "t", "--", "-a.bin", "--json"],
        &["generate", "a", "b", "c"],
    ] {
        let ran = run(&folder, arguments);
        output += &format!("$ rc-sim {}\n{}\n", arguments.join(" "), ran.summary());
    }
    assert_snapshot!(output);
}
