//! Print requests build on the stock, and never the reverse (ADR-0014, ADR-0020, ADR-0023). So the
//! rest of the server uses only what `print_requests` offers it, and leaves its tables alone.

use std::collections::BTreeSet;
use std::fs;
use std::path::{Path, PathBuf};

use regex::Regex;
use rstest::rstest;

/// What the rest of the server may use. More of it needs a reason: the stock doesn't know what a
/// print request is.
const INTERFACE: [&str; 15] = [
    // Something changed that requests may be waiting for (ADR-0020).
    "stock_changed",
    // What requests are short of, for the shopping list.
    "Short",
    "short_of_products",
    // What a spool is held for, for its page.
    "HoldingRequest",
    "holding",
    // Whose prints used the filament, for the stats.
    "owners_of_jobs",
    // Whether somebody has the Requests pages, for their account.
    "has_requests",
    // Which request a print job is for, or which collection it was put in, for the print jobs'
    // own routes. The jobs don't name them (ADR-0020).
    "JobRequest",
    "requests_of_jobs",
    "JobCollection",
    "collections_of_jobs",
    // The request marked next to print on each printer, for the printers' own routes.
    "next_to_print_on",
    // What the print jobs that a printer reports do to requests (ADR-0020).
    "print_jobs_changed",
    // Reading the model files again, for `rc-admin`.
    "Reread",
    "reread_model_files",
];

/// These only connect the routes and the MCP tools with what answers them.
const CONNECTIONS: [&str; 2] = ["app.rs", "mcp/requests.rs"];

const TABLES: [&str; 12] = [
    "print_request",
    "filament_choice",
    "request_history",
    "request_upload",
    "request_photo",
    "next_to_print",
    "request_print_job",
    "hold_share",
    "taken_share",
    "collection",
    "collection_print_job",
    "collection_label",
];

/// Every file in `src/` with its path there, except those of `print_requests`.
fn files_outside() -> Vec<(String, String)> {
    let source = Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
    let mut found = Vec::new();
    let mut folders: Vec<PathBuf> = vec![source.clone()];
    while let Some(folder) = folders.pop() {
        for entry in fs::read_dir(folder).unwrap() {
            let path = entry.unwrap().path();
            let name = path.strip_prefix(&source).unwrap().to_str().unwrap();
            let name = name.replace('\\', "/");
            if path.is_dir() {
                if name != "print_requests" {
                    folders.push(path);
                }
            } else if name.ends_with(".rs") {
                found.push((name, fs::read_to_string(&path).unwrap()));
            }
        }
    }
    found
}

/// The names that a file uses of the module: `print_requests::{one, two}` or `print_requests::one`.
/// One that uses the module itself, by `use crate::print_requests;` or `self`, has them where it
/// calls them.
fn names_used(code: &str) -> BTreeSet<String> {
    let uses = Regex::new(r"\bprint_requests::(?:\{([^}]*)\}|(\w+|\*))").unwrap();
    let mut names = BTreeSet::new();
    for found in uses.captures_iter(code) {
        let list = found.get(1).or(found.get(2)).unwrap().as_str();
        let listed = list.split(',').map(str::trim);
        names.extend(
            listed
                .filter(|name| !["", "self"].contains(name))
                .map(str::to_owned),
        );
    }
    names
}

/// The tables of print requests that a file's SQL reads or writes.
fn tables_used(code: &str) -> BTreeSet<String> {
    let tables = TABLES.join("|");
    let uses = Regex::new(&format!(r#"\b(?:FROM|JOIN|INTO|UPDATE)\s+"?({tables})\b"#)).unwrap();
    let found = uses.captures_iter(code);
    found.map(|found| found[1].to_owned()).collect()
}

#[test]
fn the_rest_of_the_server_uses_only_the_interface() {
    for (file, code) in files_outside() {
        if CONNECTIONS.contains(&file.as_str()) {
            continue;
        }
        for name in names_used(&code) {
            assert!(
                INTERFACE.contains(&name.as_str()),
                "{file} uses print_requests::{name}"
            );
        }
    }
}

#[test]
fn no_other_module_touches_the_requests_tables() {
    for (file, code) in files_outside() {
        let tables = tables_used(&code);
        assert!(tables.is_empty(), "{file} uses {tables:?}");
    }
}

/// So the check above can't pass because it looked at nothing.
#[test]
fn the_interface_is_used() {
    let files = files_outside();
    let used: BTreeSet<String> = files
        .iter()
        .filter(|(file, _)| !CONNECTIONS.contains(&file.as_str()))
        .flat_map(|(_, code)| names_used(code))
        .collect();
    assert_eq!(used, INTERFACE.map(str::to_owned).into());
}

#[rstest]
#[case("use crate::print_requests::pipeline;", &["pipeline"])]
#[case("use crate::print_requests::{\n    Short,\n    history::add,\n};", &["Short", "history::add"])]
#[case("use crate::print_requests::{self, holding};", &["holding"])]
#[case("print_requests::stock_changed(db, now).await?", &["stock_changed"])]
#[case("use crate::print_requests::*;", &["*"])]
#[case("// what print_requests does", &[])]
fn a_use_of_the_module_is_found(#[case] code: &str, #[case] expected: &[&str]) {
    let expected: BTreeSet<String> = expected.iter().map(|&name| name.to_owned()).collect();
    assert_eq!(names_used(code), expected);
}

#[rstest]
#[case("SELECT title FROM print_request WHERE id = ?", &["print_request"])]
#[case("UPDATE spool SET x = 1\n FROM spool_hold JOIN\n  hold_share ON 1", &["hold_share"])]
#[case("INSERT INTO \"collection\" (name)", &["collection"])]
#[case("SELECT * FROM print_job", &[])]
fn a_use_of_a_table_is_found(#[case] code: &str, #[case] expected: &[&str]) {
    let expected: BTreeSet<String> = expected.iter().map(|&name| name.to_owned()).collect();
    assert_eq!(tables_used(code), expected);
}
