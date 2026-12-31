//! `rc-fakeprinter`: a stand-in for a Bambu printer, for testing the printer link.
//!
//! A real printer is its own MQTT broker. Here a Mosquitto container is the broker
//! (server/fakeprinter/), and this is the printer: it publishes reports from files to
//! `device/<serial>/report`, and answers every `pushall` on `device/<serial>/request` with the
//! full report.
//!
//! ```text
//! rc-fakeprinter --serial FAKE01 --report pushall.json --then remain-delta.json
//! ```
//!
//! A `.jsonl` file of changes holds one report per line, such as a print captured from start to
//! finish. The access code comes from RC_ACCESS_CODE, never from the command line.

use std::env;
use std::fs;
use std::io;
use std::path::Path;
use std::process::ExitCode;
use std::time::Duration;

use serde_json::Value;
use tokio::time::{Instant, sleep_until};

use super::arguments::{self, Arguments, Command, Opt, Takes, anything};
use crate::mqtt::MqttError;
use crate::printer::connection::{PrinterError, connect_to_test_broker};
use crate::python::file_error;

const ACCESS_CODE: &str = "RC_ACCESS_CODE";
/// The tool wasn't told what it needs to know.
const NOT_POSSIBLE: u8 = 2;

const COMMAND: Command = Command {
    name: "rc-fakeprinter",
    help: include_str!("help/rc-fakeprinter.txt"),
    options: &[
        option("--host", Takes::One(anything), false),
        option("--port", Takes::One(port), false),
        option("--serial", Takes::One(anything), true),
        option("--report", Takes::One(anything), true),
        option("--then", Takes::Any, false),
        option("--interval", Takes::One(seconds), false),
    ],
    positional: None,
};

const fn option(name: &'static str, takes: Takes, required: bool) -> Opt {
    Opt {
        name,
        takes,
        required,
    }
}

fn port(text: &str) -> Result<(), String> {
    arguments::port(text).map(|_| ())
}

fn seconds(text: &str) -> Result<(), String> {
    arguments::seconds(text).map(|_| ())
}

/// The printer to play.
struct FakePrinter {
    report_topic: String,
    request_topic: String,
    full_report: String,
    changes: Vec<String>,
    /// The time before each change.
    interval: Duration,
}

pub async fn run(arguments: &[String]) -> ExitCode {
    let given = match COMMAND.parse(arguments) {
        Ok(given) => given,
        Err(stop) => return stop.tell(),
    };
    let access_code = env::var(ACCESS_CODE).unwrap_or_default();
    if access_code.is_empty() {
        eprintln!("Set {ACCESS_CODE} to the broker's access code.");
        return ExitCode::from(NOT_POSSIBLE);
    }
    let printer = match FakePrinter::read(&given) {
        Ok(printer) => printer,
        Err(error) => {
            eprintln!("Cannot read a report file: {error}");
            return ExitCode::from(NOT_POSSIBLE);
        }
    };
    let host = given.one("--host").unwrap_or("127.0.0.1");
    let port = given
        .one("--port")
        .and_then(|port| arguments::port(port).ok());
    let playing = async {
        // A port that can't exist is as unreachable as one where nothing listens.
        let port = u16::try_from(port.unwrap_or(8883))
            .map_err(|_| io::Error::other("port must be 0-65535."))?;
        let mut broker =
            connect_to_test_broker(host, port, "rollcall-fakeprinter", &access_code).await?;
        let serial = given.one("--serial").unwrap_or_default();
        eprintln!("playing printer {serial} on {host}:{port}");
        printer.play(&mut broker).await?;
        Ok::<(), PrinterError>(())
    };
    let stopped = tokio::select! {
        result = playing => result,
        // Ctrl+C is how it is meant to end.
        _ = tokio::signal::ctrl_c() => Ok(()),
    };
    match stopped {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("Cannot reach the broker: {error}");
            ExitCode::FAILURE
        }
    }
}

impl FakePrinter {
    fn read(given: &Arguments) -> Result<Self, String> {
        let serial = given.one("--serial").unwrap_or_default();
        let interval = given.one("--interval").unwrap_or("5.0");
        let interval = arguments::seconds(interval)?;
        Ok(Self {
            report_topic: format!("device/{serial}/report"),
            request_topic: format!("device/{serial}/request"),
            full_report: read_json(Path::new(given.one("--report").unwrap_or_default()))?,
            changes: read_changes(given.all("--then"))?,
            // A negative time is none, and an endless one is as good as a year.
            interval: Duration::try_from_secs_f64(interval.max(0.0))
                .unwrap_or(YEAR)
                .min(YEAR),
        })
    }

    /// Publish the full report, then each change, and answer every `pushall` meanwhile and
    /// afterwards, until the connection ends.
    async fn play(
        &self,
        broker: &mut crate::printer::connection::Connection,
    ) -> Result<(), MqttError> {
        broker.subscribe(&self.request_topic).await?;
        broker
            .publish(&self.report_topic, &self.full_report)
            .await?;
        let mut changes = self.changes.iter();
        let mut next_change = changes.next();
        let mut change_at = Instant::now() + self.interval;
        loop {
            let change = async {
                sleep_until(change_at).await;
                next_change
            };
            tokio::select! {
                Some(change) = change, if next_change.is_some() => {
                    broker.publish(&self.report_topic, change).await?;
                    eprintln!("published a change");
                    next_change = changes.next();
                    change_at = Instant::now() + self.interval;
                }
                request = broker.next() => {
                    if is_pushall(&request?.payload) {
                        broker.publish(&self.report_topic, &self.full_report).await?;
                        eprintln!("answered pushall");
                    }
                }
            }
        }
    }
}

const YEAR: Duration = Duration::from_secs(365 * 24 * 60 * 60);

fn is_pushall(request: &[u8]) -> bool {
    let request: Value = serde_json::from_slice(request).unwrap_or_default();
    request["pushing"]["command"] == "pushall"
}

/// The text of a JSON file. A broken file is an error now, not when it would be sent.
fn read_json(file: &Path) -> Result<String, String> {
    let text = fs::read_to_string(file).map_err(|error| file_error(&error, file))?;
    check_json(&text)?;
    Ok(text)
}

/// Every change in order: each JSON file, or each line of a `.jsonl` file.
fn read_changes(files: &[String]) -> Result<Vec<String>, String> {
    let mut changes = Vec::new();
    for file in files.iter().map(Path::new) {
        if file.extension().is_none_or(|kind| kind != "jsonl") {
            changes.push(read_json(file)?);
            continue;
        }
        let text = fs::read_to_string(file).map_err(|error| file_error(&error, file))?;
        for line in text.lines().filter(|line| !line.trim().is_empty()) {
            check_json(line)?;
            changes.push(line.to_owned());
        }
    }
    Ok(changes)
}

fn check_json(text: &str) -> Result<(), String> {
    let checked = serde_json::from_str::<serde::de::IgnoredAny>(text);
    checked.map(|_| ()).map_err(|error| error.to_string())
}
