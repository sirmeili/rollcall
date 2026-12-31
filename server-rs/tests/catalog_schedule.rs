//! Catalog syncs that start by themselves.

mod support;

use support::fake_catalog::FakeCatalog;
use support::program::Program;

/// Of the two servers, only one may.
#[test]
fn the_program_has_one_schedule() {
    let catalog = FakeCatalog::start();
    let mut settings = catalog.settings();
    settings.extend([("CATALOG_SYNC", "weekly"), ("TZ", "Europe/Berlin")]);

    let program = Program::start_with(&["--listen", "127.0.0.1:0"], &settings);
    program.wait_until_ready();

    let says = "catalog sync: weekly at 04:00 (Europe/Berlin)";
    program.wait_for_log(says, 1);
    assert_eq!(program.log().matches("catalog sync: ").count(), 1);
}
