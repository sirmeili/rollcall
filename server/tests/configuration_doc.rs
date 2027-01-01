//! docs/configuration.md lists the settings that the server reads, and says which can be set in the
//! app.

mod support;

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::Path;

use regex::Regex;
use support::answer::send;
use support::program::ADMIN_TOKEN;
use support::server::Server;

/// For tests only: they point the server at the fakes in tests/support.
const FOR_TESTS: [&str; 4] = [
    "TEST_FCM_URL",
    "TEST_OAUTH_URL",
    "TEST_OFDB_URL",
    "TEST_BAMBUSTUDIO_URL",
];
const GROUPS: [&str; 6] = [
    "general",
    "scanners",
    "catalog",
    "email",
    "phone-notifications",
    "home-assistant",
];

fn read(path: &str) -> String {
    fs::read_to_string(Path::new(env!("CARGO_MANIFEST_DIR")).join(path)).unwrap()
}

/// What the Settings page can change, by its name in the environment.
async fn in_the_app() -> BTreeSet<String> {
    let server = Server::start();
    let mut names = BTreeSet::new();
    for group in GROUPS {
        let request = server.get(&format!("/api/v1/settings/{group}"));
        let answer = send(request.bearer_auth(ADMIN_TOKEN)).await.json();
        for setting in answer["settings"].as_array().unwrap() {
            names.insert(setting["key"].as_str().unwrap().to_uppercase());
        }
    }
    names
}

/// What `settings.rs` asks for by name, apart from what it takes only from the environment: the
/// image's build arguments.
fn read_by_name() -> BTreeSet<String> {
    let code = read("src/settings.rs");
    let (code, _tests) = code.split_once("#[cfg(test)]").unwrap();
    let asked = Regex::new(r#"(?:\.get(?:_or)?\(|variables,)\s*"([A-Z0-9_]+)""#).unwrap();
    let names = asked.captures_iter(code).map(|found| found[1].to_owned());
    names.collect()
}

/// Each setting in the document's table, and whether the table says that the app can set it.
fn documented(text: &str) -> BTreeMap<String, bool> {
    let name = Regex::new("`([A-Z][A-Z0-9_]*)`").unwrap();
    let mut rows = BTreeMap::new();
    let mut columns = None;
    for line in text.lines() {
        if !line.starts_with('|') {
            columns = None;
            continue;
        }
        let cells: Vec<&str> = line.trim_matches('|').split('|').map(str::trim).collect();
        let column = |title| cells.iter().position(|cell| *cell == title);
        if let (Some(setting), Some(app)) = (column("Setting"), column("In the app")) {
            columns = Some((setting, app));
        } else if let Some((setting, app)) = columns {
            let in_app = cells[app].to_lowercase().starts_with("yes");
            for found in name.captures_iter(cells[setting]) {
                rows.insert(found[1].to_owned(), in_app);
            }
        }
    }
    rows
}

#[tokio::test]
async fn the_table_has_every_setting_and_no_others() {
    let text = read("../docs/configuration.md");
    let rows = documented(&text);
    let in_the_app = in_the_app().await;
    let mut expected = read_by_name();
    assert!(expected.contains("DATABASE_URL") && expected.contains("TEST_FCM_URL"));
    expected.extend(in_the_app.iter().cloned());
    expected.retain(|name| !FOR_TESTS.contains(&name.as_str()));

    assert_eq!(rows.keys().cloned().collect::<BTreeSet<_>>(), expected);
    for name in FOR_TESTS {
        assert!(!text.contains(name), "{name} is for tests only");
    }

    // The Devices page changes the printers.
    let mut expected = in_the_app;
    expected.insert("PRINTERS".to_owned());
    let marked = rows.into_iter().filter(|(_, in_app)| *in_app);
    let marked: BTreeSet<String> = marked.map(|(name, _)| name).collect();
    assert_eq!(marked, expected);
}

#[test]
fn the_columns_are_found_by_their_titles() {
    let table = "| In the app | Purpose | Setting |\n\
                 | --- | --- | --- |\n\
                 | Yes | Where scans go | `TZ` |\n\
                 | No | Who may connect | `TRUSTED_NETWORKS` |";

    let rows = documented(table);

    assert_eq!(rows.len(), 2);
    assert!(rows["TZ"] && !rows["TRUSTED_NETWORKS"]);
}
