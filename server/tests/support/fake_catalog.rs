//! The two files that a catalog sync downloads, on this machine: the Open Filament Database's
//! export, and BambuStudio's color code list on GitHub. It records each request, and answers as
//! the test says.
//!
//! ```ignore
//! let catalog = FakeCatalog::start();
//! let server = Server::start_with(&catalog.settings());
//! catalog.ofdb.serve(&[Reply::Status(500)]);
//! // ... Refresh now ...
//! assert_eq!(catalog.ofdb.requests().len(), 1);
//! ```
//!
//! Until a test says otherwise, both files are there, and small. They are made up: BambuStudio's
//! own list is AGPL-3.0, and nothing of it is copied here.
//!
//! It runs on its own threads, so it also answers while a test waits without `await`.

use std::collections::HashMap;
use std::io::{self, BufRead, BufReader, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::sync::{Arc, Condvar, Mutex};
use std::thread;

use flate2::Compression;
use flate2::write::GzEncoder;
use serde_json::{Value, json};

const OFDB: &str = "/json/all.json.gz";
const BAMBUSTUDIO: &str = "/filaments_color_codes.json";

pub const ETAG: &str = "\"v1-etag\"";
pub const LAST_MODIFIED: &str = "Sat, 14 Nov 2026 02:23:50 GMT";

/// How a source answers a request.
#[derive(Clone, Debug)]
pub enum Reply {
    /// The file, with these headers.
    File(Vec<u8>, Vec<(&'static str, String)>),
    Status(u16),
    /// The file is at this address.
    MovedTo(String),
    /// The file's start: the connection is closed before all that was promised.
    CutShort(Vec<u8>),
    /// Nothing is said: the connection is closed.
    HangUp,
    /// The connection stays open, but nothing is ever said.
    Silence,
}

/// The file, with the headers that a source sends about it.
pub fn file(body: Vec<u8>, etag: &str) -> Reply {
    let headers = vec![
        ("ETag", etag.to_owned()),
        ("Last-Modified", LAST_MODIFIED.to_owned()),
    ];
    Reply::File(body, headers)
}

/// An export, gzipped as the Open Filament Database does.
pub fn export_file(export: &Value, etag: &str) -> Reply {
    file(gzipped(export.to_string().as_bytes()), etag)
}

/// BambuStudio's list, or what is in its place.
pub fn list_file(list: &Value) -> Reply {
    file(list.to_string().into_bytes(), "\"bs-v1\"")
}

pub fn gzipped(bytes: &[u8]) -> Vec<u8> {
    let mut gzip = GzEncoder::new(Vec::new(), Compression::default());
    gzip.write_all(bytes).unwrap();
    gzip.finish().unwrap()
}

/// What the server asked. The names of the headers are in lower case.
#[derive(Clone, Debug)]
pub struct Asked {
    pub path: String,
    pub headers: HashMap<String, String>,
}

impl Asked {
    pub fn header(&self, name: &str) -> Option<&str> {
        self.headers.get(name).map(String::as_str)
    }
}

struct Answers {
    /// The next answers, the last of which repeats.
    replies: Vec<Reply>,
    requests: Vec<Asked>,
    held: bool,
}

#[derive(Clone)]
pub struct Source {
    pub url: String,
    answers: Arc<(Mutex<Answers>, Condvar)>,
}

impl Source {
    fn new(url: String, first: Reply) -> Self {
        let answers = Answers {
            replies: vec![first],
            requests: Vec::new(),
            held: false,
        };
        Self {
            url,
            answers: Arc::new((Mutex::new(answers), Condvar::new())),
        }
    }

    /// Answer the next requests in these ways, in turn, and any after them as the last one.
    pub fn serve(&self, replies: &[Reply]) {
        self.answers.0.lock().unwrap().replies = replies.to_vec();
    }

    /// How it answers the next request.
    pub fn answers_now(&self) -> Reply {
        self.answers.0.lock().unwrap().replies[0].clone()
    }

    /// Every request so far, oldest first.
    pub fn requests(&self) -> Vec<Asked> {
        self.answers.0.lock().unwrap().requests.clone()
    }

    /// The last request.
    pub fn last(&self) -> Asked {
        self.requests().pop().expect("nothing was asked")
    }

    /// Let each request wait for its answer until `release`.
    pub fn hold(&self) {
        self.answers.0.lock().unwrap().held = true;
    }

    pub fn release(&self) {
        self.answers.0.lock().unwrap().held = false;
        self.answers.1.notify_all();
    }

    fn reply(&self, asked: Asked) -> Reply {
        let (answers, released) = &*self.answers;
        let mut answers = answers.lock().unwrap();
        answers.requests.push(asked);
        let mut answers = released.wait_while(answers, |it| it.held).unwrap();
        if answers.replies.len() > 1 {
            answers.replies.remove(0)
        } else {
            answers.replies[0].clone()
        }
    }
}

pub struct FakeCatalog {
    /// Its scheme, host and port.
    pub origin: String,
    pub ofdb: Source,
    pub bambustudio: Source,
}

impl FakeCatalog {
    /// Start it on a free port. It runs until the test's process ends.
    pub fn start() -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let origin = format!("http://{}", listener.local_addr().unwrap());
        let ofdb = Source::new(format!("{origin}{OFDB}"), export_file(&export(), ETAG));
        let list = list_file(&color_codes(&[]));
        let bambustudio = Source::new(format!("{origin}{BAMBUSTUDIO}"), list);
        let sources = (ofdb.clone(), bambustudio.clone());
        thread::spawn(move || {
            for stream in listener.incoming() {
                let (ofdb, bambustudio) = sources.clone();
                // An error is the server leaving early, which its own answer shows.
                thread::spawn(move || {
                    let stream = stream?;
                    let asked = read_request(&stream)?;
                    let source = if asked.path.starts_with(BAMBUSTUDIO) {
                        bambustudio
                    } else {
                        ofdb
                    };
                    answer(stream, source.reply(asked))
                });
            }
        });
        Self {
            origin,
            ofdb,
            bambustudio,
        }
    }

    /// The settings that make a server download from here.
    pub fn settings(&self) -> Vec<(&str, &str)> {
        vec![
            ("TEST_OFDB_URL", &self.ofdb.url),
            ("TEST_BAMBUSTUDIO_URL", &self.bambustudio.url),
        ]
    }
}

fn read_request(stream: &TcpStream) -> io::Result<Asked> {
    let mut lines = BufReader::new(stream).lines();
    let first = lines.next().ok_or(io::ErrorKind::UnexpectedEof)??;
    let path = first.split(' ').nth(1).unwrap_or_default().to_owned();
    let mut headers = HashMap::new();
    for line in lines {
        let line = line?;
        let Some((name, value)) = line.split_once(": ") else {
            break;
        };
        headers.insert(name.to_lowercase(), value.to_owned());
    }
    Ok(Asked { path, headers })
}

fn answer(mut stream: TcpStream, reply: Reply) -> io::Result<()> {
    let (status, headers, body, promised) = match reply {
        Reply::File(body, headers) => {
            let length = body.len();
            (200, headers, body, length)
        }
        Reply::Status(status) => (status, Vec::new(), Vec::new(), 0),
        Reply::MovedTo(url) => (302, vec![("Location", url)], Vec::new(), 0),
        Reply::CutShort(body) => {
            let promised = body.len() + 1000;
            (200, Vec::new(), body, promised)
        }
        Reply::HangUp => return Ok(()),
        // Until the server gives up.
        Reply::Silence => return stream.read_to_end(&mut Vec::new()).map(|_| ()),
    };
    let mut head = format!("HTTP/1.1 {status} So\r\nConnection: close\r\n");
    if status != 304 {
        head += &format!("Content-Length: {promised}\r\n");
    }
    for (name, value) in headers {
        head += &format!("{name}: {value}\r\n");
    }
    stream.write_all(head.as_bytes())?;
    stream.write_all(b"\r\n")?;
    stream.write_all(&body)
}

// --- What the files hold -----------------------------------------------------------------------

/// Bambu Lab with two filament lines (PLA Basic in Black, Jade White and a gradient; PETG HF in a
/// discontinued Cream), and another brand, which the server leaves out.
pub fn export() -> Value {
    json!({
        "version": "2026.11.14",
        "generated_at": "2026-11-14T02:22:51Z",
        "brands": [
            {"uuid": "other-brand", "id": "id-other-brand", "name": "Other Brand",
             "slug": "other_brand"},
            {"uuid": "bambu-brand", "id": "id-bambu-brand", "name": "Bambu Lab",
             "slug": "bambu_lab", "moved_from": ["old-bambu-uuid"]},
        ],
        "filaments": [
            {"uuid": "fil-pla-basic", "id": "id-fil-pla-basic", "name": "PLA Basic",
             "material": "PLA", "brand_id": "id-bambu-brand", "density": 1.26,
             "min_print_temperature": 190, "max_print_temperature": 230,
             "min_bed_temperature": 35, "max_bed_temperature": 45, "discontinued": false},
            {"uuid": "fil-petg-hf", "id": "id-fil-petg-hf", "name": "PETG HF",
             "material": "PETG", "brand_id": "id-bambu-brand", "density": 1.25,
             "discontinued": false, "moved_from": ["old-petg-uuid"]},
            {"uuid": "fil-other-pla", "id": "id-fil-other-pla", "name": "Other PLA",
             "material": "PLA", "brand_id": "id-other-brand", "density": 1.24,
             "discontinued": false},
        ],
        "variants": [
            variant("var-black", "Black", "#000000", "id-fil-pla-basic", &json!({})),
            variant("var-jade", "Jade White", "#ffffff", "id-fil-pla-basic", &json!({})),
            variant("var-gradient", "Arctic Whisper", "#9CDBD9", "id-fil-pla-basic",
                    &json!({"color_hexes": ["#9CDBD9", "#FFFFFF"]})),
            variant("var-cream", "Cream", "#F3E0B8", "id-fil-petg-hf",
                    &json!({"discontinued": true, "moved_from": ["x"]})),
            variant("var-other", "Other Red", "#FF0000", "id-fil-other-pla", &json!({})),
        ],
        "sizes": [
            size("size-black-refill", "id-var-black", &json!(
                {"spool_refill": true, "article_number": "10101"})),
            size("size-black-spool", "id-var-black", &json!({})),
            size("size-other", "id-var-other", &json!({"filament_weight": 750})),
        ],
        "stores": [{"uuid": "store-uuid", "id": "id-store", "name": "Bambu Lab US"}],
        "purchase_links": [
            {"id": "link-1", "store_id": "id-store", "size_id": "id-size-black-refill",
             "url": "https://store.example/black-refill", "spool_refill": true},
            {"id": "link-2", "store_id": "id-store", "size_id": "id-size-other",
             "url": "https://store.example/other", "spool_refill": false},
        ],
    })
}

/// A color of a filament line, with some more fields.
pub fn variant(uuid: &str, name: &str, hex: &str, filament_id: &str, more: &Value) -> Value {
    with(
        json!({"uuid": uuid, "id": format!("id-{uuid}"), "name": name, "color_hex": hex,
               "filament_id": filament_id, "discontinued": false}),
        more,
    )
}

/// A size of a color, with some more fields.
pub fn size(uuid: &str, variant_id: &str, more: &Value) -> Value {
    with(
        json!({"uuid": uuid, "id": format!("id-{uuid}"), "variant_id": variant_id,
               "filament_weight": 1000, "discontinued": false}),
        more,
    )
}

fn with(mut record: Value, more: &Value) -> Value {
    let more = more.as_object().unwrap().clone();
    record.as_object_mut().unwrap().extend(more);
    record
}

/// The next day's export: Jade White is gone, and PLA Basic gains Red.
pub fn changed_export() -> Value {
    let mut export = export();
    export["version"] = json!("2026.11.15");
    let variants = export["variants"].as_array_mut().unwrap();
    variants.retain(|variant| variant["uuid"] != "var-jade");
    let red = variant("var-red", "Red", "#C12E1F", "id-fil-pla-basic", &json!({}));
    variants.push(red);
    export
}

/// BambuStudio's list with these: a Bambu code, a filament ID and a color code each. Without any
/// it has PLA Basic Black, and a code that the Open Filament Database lacks.
pub fn color_codes(entries: &[(&str, &str, &str)]) -> Value {
    let usual = [("10101", "GFA00", "K0"), ("99999", "GFA00", "Z9")];
    let entries = if entries.is_empty() { &usual } else { entries };
    let entries: Vec<Value> = entries
        .iter()
        .map(|(code, filament_id, color_code)| {
            json!({"fila_color_code": code, "fila_id": filament_id, "fila_color_type": "single",
                   "fila_type": "PLA Basic", "fila_color_name": {"en": "A name"},
                   "color_code": color_code, "fila_color": ["#000000FF"]})
        })
        .collect();
    json!({"data": entries, "total": entries.len()})
}
