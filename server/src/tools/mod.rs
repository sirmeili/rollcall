//! The command-line tools. In the image each is a link to this program, which finds out from the
//! name it was run by which one it is.

pub mod arguments;
mod dumps;
mod rc_admin;
mod rc_fakeprinter;
mod rc_ha;
mod rc_printer;
mod rc_sim;
mod saved;

use std::ffi::OsString;
use std::path::Path;
use std::process::ExitCode;

/// Run the tool this program was run as. None if it was run as the server.
///
/// `arguments` starts with the name.
pub async fn run(arguments: impl IntoIterator<Item = OsString>) -> Option<ExitCode> {
    let mut arguments = arguments
        .into_iter()
        .map(|argument| argument.to_string_lossy().into_owned());
    let path = arguments.next()?;
    let name = dumps::file_name(Path::new(&path));
    let arguments: Vec<String> = arguments.collect();
    match name.as_str() {
        "rc-sim" => Some(rc_sim::run(&arguments).await),
        "rc-fakeprinter" => Some(rc_fakeprinter::run(&arguments).await),
        "rc-printer" => Some(rc_printer::run(&arguments).await),
        "rc-ha" => Some(rc_ha::run(&arguments).await),
        "rc-admin" => Some(rc_admin::run(&arguments).await),
        _ => None,
    }
}

/// Something went wrong that the tool has no answer for.
fn failed(tool: &str, error: impl std::fmt::Display) -> ExitCode {
    eprintln!("{tool}: {error}");
    ExitCode::FAILURE
}
