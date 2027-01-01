//! Asking for a password as Python's `getpass` did: on the terminal, with what is typed not
//! shown. Without a terminal, it is read from the standard input, with a warning that it may be
//! shown.

use std::fs::{File, OpenOptions};
use std::io::{self, BufRead, BufReader, Write};
use std::os::fd::AsFd;
use std::os::unix::fs::OpenOptionsExt;
use std::thread;

use nix::libc::O_NOCTTY;
use nix::sys::termios::{LocalFlags, SetArg, Termios, tcgetattr, tcsetattr};
use tokio::signal::unix::{SignalKind, signal};
use tokio::sync::oneshot;

use super::Stop;

/// Where the password is typed.
enum Input {
    Terminal(BufReader<File>),
    /// Shared by every question, so a line read ahead for one is there for the next.
    Standard,
}

impl Input {
    /// A line without its end. None: the input ended first.
    fn line(self) -> io::Result<Option<String>> {
        let mut line = String::new();
        let read = match self {
            Self::Terminal(mut terminal) => terminal.read_line(&mut line)?,
            Self::Standard => io::stdin().lock().read_line(&mut line)?,
        };
        if read == 0 {
            return Ok(None);
        }
        if line.ends_with('\n') {
            line.pop();
        }
        Ok(Some(line))
    }
}

/// Ask for a password with `prompt`.
pub async fn ask(prompt: &str) -> Result<String, Stop> {
    let failed = |error: io::Error| Stop::Because(error.to_string());
    // The terminal of this session, else the standard input with the prompt on stderr.
    let terminal = OpenOptions::new()
        .read(true)
        .write(true)
        .custom_flags(O_NOCTTY)
        .open("/dev/tty");
    let (input, mut output, control): (Input, Box<dyn Write + Send>, File) = match terminal {
        Ok(terminal) => (
            Input::Terminal(BufReader::new(terminal.try_clone().map_err(failed)?)),
            Box::new(terminal.try_clone().map_err(failed)?),
            terminal,
        ),
        Err(_) => {
            let input = io::stdin().as_fd().try_clone_to_owned().map_err(failed)?;
            (Input::Standard, Box::new(io::stderr()), File::from(input))
        }
    };
    let shown = tcgetattr(&control).ok();
    match &shown {
        Some(shown) => {
            let mut hidden = shown.clone();
            hidden.local_flags.remove(LocalFlags::ECHO);
            // Also throws away what was typed before the question.
            set(&control, &hidden)?;
        }
        None => writeln!(output, "Warning: Password input may be echoed.").map_err(failed)?,
    }
    let answer = read(prompt, input, &mut output).await;
    if let Some(shown) = &shown {
        set(&control, shown)?;
    }
    if !matches!(answer, Err(Stop::Because(_))) {
        output
            .write_all(b"\n")
            .and_then(|()| output.flush())
            .map_err(failed)?;
    }
    answer
}

fn set(terminal: &File, settings: &Termios) -> Result<(), Stop> {
    let set = tcsetattr(terminal, SetArg::TCSAFLUSH, settings);
    set.map_err(|error| Stop::Because(error.to_string()))
}

/// Ask, and wait for the answer or for Ctrl+C.
async fn read(prompt: &str, input: Input, output: &mut impl Write) -> Result<String, Stop> {
    let failed = |error: io::Error| Stop::Because(error.to_string());
    let mut interrupt = signal(SignalKind::interrupt()).map_err(failed)?;
    output.write_all(prompt.as_bytes()).map_err(failed)?;
    output.flush().map_err(failed)?;
    // A thread of its own, which is left waiting if Ctrl+C is pressed: the program then ends.
    let (send, answer) = oneshot::channel();
    thread::spawn(move || send.send(input.line()));
    tokio::select! {
        answer = answer => match answer {
            Ok(Ok(Some(line))) => Ok(line),
            Ok(Ok(None)) => Err("the input ended before a password was typed".into()),
            Ok(Err(error)) => Err(failed(error)),
            Err(error) => Err(Stop::Because(error.to_string())),
        },
        _ = interrupt.recv() => Err(Stop::Interrupted),
    }
}
