//! `rc-sim`, the scan simulator: it sends saved tag dumps to the server as a scanner would.
//!
//! ```text
//! rc-sim generate black-pla.bin [--color 000000FF ...]
//! rc-sim scan black-pla.bin --action received
//! rc-sim scan 'tag-dumps/*.zip' --action lookup
//! rc-sim check-salt tag-dumps/*.zip
//! ```
//!
//! The server, token and device ID come from options, or from RC_SERVER, RC_TOKEN and
//! RC_DEVICE_ID. Tag UIDs, tray UIDs and keys are never printed.

mod client;
mod scan;
mod when;

use std::fs;
use std::path::PathBuf;
use std::process::ExitCode;

use super::arguments::{
    Arguments, Command, Opt, Positional, Takes, Tool, anything, invalid_choice,
};
use super::dumps::{expand, load_image};
use super::failed;
use super::saved::{Salt, Saved};
use crate::decoder::{SECTORS, SyntheticTag, matching_keys};
use crate::python::{file_error, repr_text};

const ACTIONS: [&str; 4] = ["lookup", "received", "opened", "empty"];
/// The tool can't do what was asked, as with a wrong option.
const NOT_POSSIBLE: u8 = 2;

const TOOL: Tool = Tool {
    itself: Command {
        name: "rc-sim",
        help: include_str!("../help/rc-sim.txt"),
        options: &[],
        positional: None,
    },
    commands: &[
        ("scan", SCAN),
        ("generate", GENERATE),
        ("check-salt", CHECK_SALT),
    ],
};

const SCAN: Command = Command {
    name: "rc-sim scan",
    help: include_str!("../help/rc-sim-scan.txt"),
    options: &[
        option("--action", action),
        option("--server", anything),
        option("--token", anything),
        option("--device-id", anything),
        option("--at", when::check),
        option("--event-id", event_id),
        Opt {
            name: "--json",
            takes: Takes::Nothing,
            required: false,
        },
    ],
    positional: DUMPS,
};

const GENERATE: Command = Command {
    name: "rc-sim generate",
    help: include_str!("../help/rc-sim-generate.txt"),
    options: &[
        option("--material-id", anything),
        option("--variant-id", anything),
        option("--type", anything),
        option("--detailed-type", anything),
        option("--color", anything),
        Opt {
            name: "--force",
            takes: Takes::Nothing,
            required: false,
        },
    ],
    positional: Some(Positional {
        name: "output",
        several: false,
    }),
};

const CHECK_SALT: Command = Command {
    name: "rc-sim check-salt",
    help: include_str!("../help/rc-sim-check-salt.txt"),
    options: &[],
    positional: DUMPS,
};

const DUMPS: Option<Positional> = Some(Positional {
    name: "dumps",
    several: true,
});

const fn option(name: &'static str, check: fn(&str) -> Result<(), String>) -> Opt {
    Opt {
        name,
        takes: Takes::One(check),
        required: false,
    }
}

fn action(value: &str) -> Result<(), String> {
    if ACTIONS.contains(&value) {
        return Ok(());
    }
    Err(invalid_choice(value, &ACTIONS))
}

fn event_id(value: &str) -> Result<(), String> {
    let id = client::parse_uuid(value);
    id.map(|_| ())
        .ok_or_else(|| format!("invalid UUID value: {}", repr_text(value)))
}

pub async fn run(arguments: &[String]) -> ExitCode {
    let (command, given) = match TOOL.parse(arguments) {
        Ok(parsed) => parsed,
        Err(stop) => return stop.tell(),
    };
    match command {
        "generate" => generate(&given),
        "check-salt" => check_salt(&given).await,
        _ => scan::run(&given).await,
    }
}

/// Write a synthetic tag image.
fn generate(given: &Arguments) -> ExitCode {
    // As Python writes a path: without a `.` in it.
    let output: PathBuf = given.positional.iter().collect();
    let output: PathBuf = output
        .components()
        .filter(|part| part.as_os_str() != ".")
        .collect();
    let shown = output.display();
    if output.exists() && !given.has("--force") {
        eprintln!("{shown} exists; use --force to overwrite");
        return ExitCode::from(NOT_POSSIBLE);
    }
    let value = |name, default: &str| given.one(name).unwrap_or(default).to_owned();
    let color = value("--color", "000000FF").to_uppercase();
    let detailed_type = value("--detailed-type", "PLA Basic");
    let tag = SyntheticTag {
        material_id: value("--material-id", "GFA00"),
        variant_id: value("--variant-id", "A00-K00"),
        filament_type: value("--type", "PLA"),
        detailed_filament_type: detailed_type.clone(),
        color_rgba: color.clone(),
        ..SyntheticTag::default()
    };
    let image = match tag.image(None) {
        Ok(image) => image,
        Err(mistake) => {
            eprintln!("cannot generate: {mistake}");
            return ExitCode::from(NOT_POSSIBLE);
        }
    };
    if let Err(error) = fs::write(&output, image) {
        return failed("rc-sim", file_error(&error, &output));
    }
    println!("wrote {shown} ({detailed_type} {color})");
    ExitCode::SUCCESS
}

/// Say whether the tag key constant that the server uses gives each dump's keys. No key, UID or
/// file name is printed.
async fn check_salt(given: &Arguments) -> ExitCode {
    let salt = match read_salt().await {
        Ok(Salt::Set(salt)) => salt,
        Ok(Salt::Unreadable) => {
            eprintln!("The salt saved in the app can't be read without its key.");
            return ExitCode::from(NOT_POSSIBLE);
        }
        Ok(Salt::NotSet) => {
            eprintln!("Set the salt first: Settings > Scanners, or BAMBU_KDF_SALT in server/.env.");
            return ExitCode::from(NOT_POSSIBLE);
        }
        Err(error) => return failed("rc-sim", error),
    };
    let mut all_match = true;
    for (number, file) in (1..).zip(expand(&given.positional)) {
        let matching = load_image(&file).and_then(|(_, image)| matching_keys(&image, &salt));
        match matching {
            Ok(count) => {
                println!("dump {number}: {count} of {SECTORS} sector keys match");
                all_match &= count == SECTORS;
            }
            Err(error) => {
                eprintln!("dump {number}: cannot read: {error}");
                all_match = false;
            }
        }
    }
    if all_match {
        println!("BAMBU_KDF_SALT is correct.");
        return ExitCode::SUCCESS;
    }
    println!("BAMBU_KDF_SALT does not match.");
    ExitCode::FAILURE
}

async fn read_salt() -> Result<Salt, String> {
    Saved::read()?.salt().await
}
