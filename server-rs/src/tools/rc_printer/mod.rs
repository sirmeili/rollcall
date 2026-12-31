//! `rc-printer check`: connect to a real printer once and show what its AMS reports.
//!
//! ```text
//! rc-printer check --dump tag-dumps/roll1.bin --save captures/p1s.jsonl
//! ```
//!
//! It finds the printer as the server does, pins the certificate it finds for this connection
//! only, asks for a full report and prints each slot. The database isn't changed. With `--dump`
//! it says whether each tag's tray UID or tag UID is what a slot reports. No ID is printed.

mod capture;
mod redact;

use std::fs;
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::time::Duration;

use tokio::time::{Instant, sleep_until};

use super::arguments::{self, Command, Opt, Takes, Tool, anything};
use super::dumps::load_dump;
use super::failed;
use super::saved::Saved;
use crate::decoder::decode;
use crate::mqtt::MqttError;
use crate::printer::connection::{PUSHALL, Printer, PrinterError};
use crate::python::{file_error, json};
use capture::{Capture, TagIds};
use redact::Redactor;

/// The tool wasn't told what it needs to know.
const NOT_POSSIBLE: u8 = 2;
const DAY: f64 = 86400.0;

const TOOL: Tool = Tool {
    itself: Command {
        name: "rc-printer",
        help: include_str!("../help/rc-printer.txt"),
        options: &[],
        positional: None,
    },
    commands: &[("check", CHECK)],
};

const CHECK: Command = Command {
    name: "rc-printer check",
    help: include_str!("../help/rc-printer-check.txt"),
    options: &[
        option("--name", Takes::One(anything)),
        option("--dump", Takes::Any),
        option("--save", Takes::One(anything)),
        option("--seconds", Takes::One(seconds)),
    ],
    positional: None,
};

const fn option(name: &'static str, takes: Takes) -> Opt {
    Opt {
        name,
        takes,
        required: false,
    }
}

fn seconds(text: &str) -> Result<(), String> {
    arguments::seconds(text).map(|_| ())
}

pub async fn run(arguments: &[String]) -> ExitCode {
    let (_, given) = match TOOL.parse(arguments) {
        Ok(parsed) => parsed,
        Err(stop) => return stop.tell(),
    };
    let printer = match find_printer(given.one("--name")).await {
        Ok(Some(printer)) => printer,
        Ok(None) => {
            eprintln!(
                "No such printer: add it on the Devices page, or in PRINTERS in server/.env."
            );
            return ExitCode::from(NOT_POSSIBLE);
        }
        Err(error) => return failed("rc-printer", error),
    };
    let tags = match load_tags(given.all("--dump")) {
        Ok(tags) => tags,
        Err(error) => {
            eprintln!("Cannot read a dump: {error}");
            return ExitCode::from(NOT_POSSIBLE);
        }
    };
    let time = given.one("--seconds").unwrap_or("15.0");
    let time = arguments::seconds(time).unwrap_or_default();
    let (pin, capture) = match listen(&printer, time).await {
        Ok(heard) => heard,
        Err(error) => {
            eprintln!("Cannot connect to {}: {error}", printer.name);
            return ExitCode::FAILURE;
        }
    };
    let (name, count) = (&printer.name, capture.messages.len());
    println!("{name}: certificate {}..., {count} messages", &pin[..16]);
    for line in capture.describe(&tags) {
        println!("{line}");
    }
    if let Some(file) = given.one("--save") {
        let file = Path::new(file);
        if let Err(error) = save(&capture, file, &printer.serial) {
            return failed("rc-printer", file_error(&error, file));
        }
        println!("Saved the redacted messages to {}", file.display());
    }
    ExitCode::SUCCESS
}

/// The printer with this name, or the first.
async fn find_printer(name: Option<&str>) -> Result<Option<Printer>, String> {
    let printers = Saved::read()?.printers().await?;
    let mut printers = printers.into_iter();
    Ok(printers.find(|printer| name.is_none_or(|name| printer.name == name)))
}

/// Each dump's IDs, called by its place on the command line and its product. A file name may hold
/// the UID, so it isn't used.
fn load_tags(files: &[String]) -> Result<Vec<TagIds>, String> {
    let load = |(number, file): (usize, &String)| {
        let dump = load_dump(&PathBuf::from(file))?;
        let record = decode(&dump.blocks).map_err(|error| error.to_string())?;
        let (kind, color) = (record.detailed_filament_type, record.color_rgba);
        Ok(TagIds {
            label: format!("tag {} ({kind}, {color})", number + 1),
            tag_uid: record.tag_uid,
            tray_uid: record.tray_uid,
        })
    };
    files.iter().enumerate().map(load).collect()
}

/// Ask for a full report and listen for this many seconds, or until Ctrl+C, which keeps what was
/// heard so far. Returns the certificate's fingerprint too.
async fn listen(printer: &Printer, seconds: f64) -> Result<(String, Capture), PrinterError> {
    let pin = printer.fingerprint().await?;
    let mut connection = printer.connect("rollcall-check", &pin).await?;
    connection.subscribe(&printer.report_topic()).await?;
    connection
        .publish(&printer.request_topic(), PUSHALL)
        .await?;

    let mut capture = Capture::default();
    // No one listens for more than ten years, which a clock can still count.
    let time = Duration::try_from_secs_f64(seconds.clamp(0.0, 3650.0 * DAY)).unwrap_or_default();
    let end = Instant::now() + time;
    let hearing = async {
        loop {
            capture.add(&connection.next().await?.payload);
        }
    };
    let ended: Result<(), MqttError> = tokio::select! {
        ended = hearing => ended,
        () = sleep_until(end) => Ok(()),
        _ = tokio::signal::ctrl_c() => Ok(()),
    };
    ended?;
    connection.disconnect().await;
    Ok((pin, capture))
}

/// One message per line.
fn save(capture: &Capture, file: &Path, serial: &str) -> io::Result<()> {
    if let Some(folder) = file.parent() {
        fs::create_dir_all(folder)?;
    }
    let redactor = Redactor::new(serial);
    let mut out = io::BufWriter::new(fs::File::create(file)?);
    for message in capture
        .messages
        .iter()
        .filter_map(|message| redactor.redact(message))
    {
        writeln!(out, "{}", json(&message))?;
    }
    out.flush()
}
