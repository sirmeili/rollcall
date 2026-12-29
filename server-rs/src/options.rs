//! The command line: `rollcall [--listen ADDRESS:PORT] [-- COMMAND...]`.
//!
//! The image runs plain `rollcall`. The options are for tests and development; everything an
//! Admin sets is in docs/configuration.md.

use std::net::SocketAddr;

const LISTEN: &str = "0.0.0.0:8000";
/// The Python server. The front door adds `--uds <socket>`.
const PYTHON_SERVER: [&str; 4] = [
    "uvicorn",
    "rollcall.front_door:create_app",
    "--factory",
    // front_door.py reads the proxy headers instead, once it knows the client's address.
    "--no-proxy-headers",
];

#[derive(Debug, PartialEq)]
pub struct Options {
    pub listen: SocketAddr,
    /// The program that serves the requests, and its arguments.
    pub command: Vec<String>,
}

impl Options {
    /// Read the arguments after the program's own name.
    pub fn parse(arguments: impl IntoIterator<Item = String>) -> Result<Self, String> {
        let mut arguments = arguments.into_iter();
        let mut listen = LISTEN.to_owned();
        let mut command = PYTHON_SERVER.map(str::to_owned).to_vec();
        while let Some(argument) = arguments.next() {
            match argument.as_str() {
                "--listen" => {
                    listen = arguments.next().ok_or("--listen needs an address")?;
                }
                "--" => {
                    command = arguments.by_ref().collect();
                    if command.is_empty() {
                        return Err("-- needs a command after it".to_owned());
                    }
                }
                other => return Err(format!("unknown argument: {other}")),
            }
        }
        let listen = listen
            .parse()
            .map_err(|_| format!("not an address and port: {listen}"))?;
        Ok(Self { listen, command })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parse(arguments: &[&str]) -> Result<Options, String> {
        Options::parse(arguments.iter().map(|argument| (*argument).to_owned()))
    }

    #[test]
    fn with_no_arguments_the_python_server_is_served_on_the_images_port() {
        let options = parse(&[]).unwrap();

        assert_eq!(options.listen, "0.0.0.0:8000".parse().unwrap());
        assert_eq!(
            options.command.join(" "),
            "uvicorn rollcall.front_door:create_app --factory --no-proxy-headers"
        );
    }

    #[test]
    fn the_address_and_the_command_can_be_given() {
        let options = parse(&["--listen", "127.0.0.1:0", "--", "server", "--listen"]).unwrap();

        assert_eq!(options.listen, "127.0.0.1:0".parse().unwrap());
        assert_eq!(options.command, ["server", "--listen"]);
    }

    #[test]
    fn a_mistake_is_refused() {
        for (arguments, message) in [
            (vec!["sh", "-c", "exit"], "unknown argument: sh"),
            (vec!["--listen"], "--listen needs an address"),
            (vec!["--listen", "8000"], "not an address and port: 8000"),
            (vec!["--"], "-- needs a command after it"),
        ] {
            assert_eq!(parse(&arguments).unwrap_err(), message);
        }
    }
}
