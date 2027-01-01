//! The command line: `rollcall [--listen ADDRESS:PORT]`, with what to do instead of serving:
//! `rollcall healthcheck` or `rollcall --migrate-only`.
//!
//! The image runs plain `rollcall`, and `rollcall healthcheck` as its health check. The browser
//! tests run it with `--migrate-only`, and `--listen` is for tests and development too;
//! everything an Admin sets is in docs/configuration.md.

use std::net::SocketAddr;

const LISTEN: &str = "0.0.0.0:8000";

#[derive(Debug, PartialEq)]
pub struct Options {
    /// Where the server listens, or is asked how it is.
    pub listen: SocketAddr,
    pub task: Task,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Task {
    Serve,
    /// Ask the server that runs already whether it is healthy.
    CheckHealth,
    /// Bring the database up to date, or make it, and end.
    Migrate,
}

impl Options {
    /// Read the arguments after the program's own name.
    pub fn parse(arguments: impl IntoIterator<Item = String>) -> Result<Self, String> {
        let mut arguments = arguments.into_iter();
        let mut listen = LISTEN.to_owned();
        let mut task = Task::Serve;
        while let Some(argument) = arguments.next() {
            match argument.as_str() {
                "--listen" => {
                    listen = arguments.next().ok_or("--listen needs an address")?;
                }
                "healthcheck" => task = Task::CheckHealth,
                "--migrate-only" => task = Task::Migrate,
                other => return Err(format!("unknown argument: {other}")),
            }
        }
        let listen = listen
            .parse()
            .map_err(|_| format!("not an address and port: {listen}"))?;
        Ok(Self { listen, task })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parse(arguments: &[&str]) -> Result<Options, String> {
        Options::parse(arguments.iter().map(|argument| (*argument).to_owned()))
    }

    #[test]
    fn with_no_arguments_it_serves_on_the_images_port() {
        let options = parse(&[]).unwrap();

        assert_eq!(options.listen, "0.0.0.0:8000".parse().unwrap());
        assert_eq!(options.task, Task::Serve);
    }

    #[test]
    fn the_address_can_be_given() {
        let options = parse(&["--listen", "127.0.0.1:0"]).unwrap();

        assert_eq!(options.listen, "127.0.0.1:0".parse().unwrap());
        assert_eq!(options.task, Task::Serve);
    }

    #[test]
    fn it_can_be_told_to_do_something_else() {
        assert_eq!(parse(&["--migrate-only"]).unwrap().task, Task::Migrate);

        let options = parse(&["healthcheck", "--listen", "127.0.0.1:1"]).unwrap();
        assert_eq!(options.task, Task::CheckHealth);
        assert_eq!(options.listen.port(), 1);
    }

    #[test]
    fn a_mistake_is_refused() {
        for (arguments, message) in [
            (vec!["sh", "-c", "exit"], "unknown argument: sh"),
            (vec!["--"], "unknown argument: --"),
            (vec!["--listen"], "--listen needs an address"),
            (vec!["--listen", "8000"], "not an address and port: 8000"),
        ] {
            assert_eq!(parse(&arguments).unwrap_err(), message);
        }
    }
}
