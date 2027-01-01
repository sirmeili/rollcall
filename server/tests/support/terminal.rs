//! A tool run as someone at a terminal runs it, for one that asks for a password: on a
//! pseudo-terminal of its own, which is the terminal of its session.

use std::fs::File;
use std::io::{Read, Write};
use std::os::fd::OwnedFd;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, ExitStatus, Stdio};
use std::sync::{Arc, Mutex};
use std::thread::{self, JoinHandle, sleep};
use std::time::{Duration, Instant};

use nix::pty::openpty;
use nix::sys::termios::{LocalFlags, tcgetattr};

use super::tool::{Ran, linked};

const TOO_LONG: Duration = Duration::from_secs(30);

pub struct Terminal {
    process: Child,
    /// The terminal's other end, where the person types and reads.
    keyboard: File,
    /// Everything it has shown so far.
    shown: Arc<Mutex<Vec<u8>>>,
    reader: Option<JoinHandle<()>>,
    /// How much of `shown` has been waited for.
    seen: usize,
}

impl Terminal {
    /// Start the tool in `folder`, with these settings, in a session of its own whose terminal is
    /// this one (`setsid --ctty`).
    pub fn start(name: &str, folder: &Path, arguments: &[&str], settings: &[(&str, &str)]) -> Self {
        let pty = openpty(None, None).unwrap();
        let screen = |fd: &OwnedFd| Stdio::from(fd.try_clone().unwrap());
        let process = session(name, folder, arguments, settings)
            .with_terminal()
            .stdin(screen(&pty.slave))
            .stdout(screen(&pty.slave))
            .stderr(screen(&pty.slave))
            .spawn()
            .unwrap();
        // Only the tool holds the terminal now, so reading ends when it does.
        drop(pty.slave);
        let keyboard = File::from(pty.master);
        let shown = Arc::new(Mutex::new(Vec::new()));
        let mut screen = keyboard.try_clone().unwrap();
        let filled = shown.clone();
        let reader = thread::spawn(move || {
            let mut buffer = [0; 4096];
            // The terminal says EIO when nothing holds its end any more.
            while let Ok(read @ 1..) = screen.read(&mut buffer) {
                filled.lock().unwrap().extend_from_slice(&buffer[..read]);
            }
        });
        Self {
            process,
            keyboard,
            shown,
            reader: Some(reader),
            seen: 0,
        }
    }

    fn shown(&self) -> String {
        String::from_utf8_lossy(&self.shown.lock().unwrap()).into_owned()
    }

    /// Wait until it shows `text`, after what was waited for before.
    pub fn wait_for(&mut self, text: &str) {
        let start = Instant::now();
        loop {
            let shown = self.shown();
            if let Some(at) = shown.get(self.seen..).and_then(|rest| rest.find(text)) {
                self.seen += at + text.len();
                return;
            }
            assert!(start.elapsed() < TOO_LONG, "no {text:?} in {shown:?}");
            sleep(Duration::from_millis(10));
        }
    }

    /// Type a line and press Enter.
    pub fn type_line(&mut self, line: &str) {
        self.keyboard.write_all(line.as_bytes()).unwrap();
        self.keyboard.write_all(b"\r").unwrap();
    }

    /// Press Ctrl+C.
    pub fn interrupt(&mut self) {
        self.keyboard.write_all(b"\x03").unwrap();
    }

    /// Whether the terminal shows what is typed.
    pub fn echoes(&self) -> bool {
        let settings = tcgetattr(&self.keyboard).unwrap();
        settings.local_flags.contains(LocalFlags::ECHO)
    }

    /// Wait until it ends: how, and all that it showed, with the terminal's `\r\n` as `\n`.
    pub fn finish(&mut self) -> (ExitStatus, String) {
        let status = wait(&mut self.process);
        if let Some(reader) = self.reader.take() {
            reader.join().unwrap();
        }
        (status, self.shown().replace("\r\n", "\n"))
    }

    /// The same, for one that ends with an exit code.
    pub fn ran(mut self) -> (i32, String) {
        let (status, shown) = self.finish();
        (status.code().expect("it was killed by a signal"), shown)
    }
}

/// A failed test doesn't leave it running.
impl Drop for Terminal {
    fn drop(&mut self) {
        let _ = self.process.kill();
        let _ = self.process.wait();
    }
}

fn wait(process: &mut Child) -> ExitStatus {
    let start = Instant::now();
    loop {
        if let Some(status) = process.try_wait().unwrap() {
            return status;
        }
        assert!(start.elapsed() < TOO_LONG, "it didn't end");
        sleep(Duration::from_millis(10));
    }
}

/// The tool in a session of its own, which has no terminal unless it is given one.
fn session(name: &str, folder: &Path, arguments: &[&str], settings: &[(&str, &str)]) -> Session {
    let mut command = Command::new("setsid");
    command
        .current_dir(folder)
        .envs(settings.iter().copied())
        .env("COLUMNS", "80");
    Session {
        command,
        program: linked(name, folder),
        arguments: arguments
            .iter()
            .map(|&argument| argument.to_owned())
            .collect(),
    }
}

struct Session {
    command: Command,
    program: PathBuf,
    arguments: Vec<String>,
}

impl Session {
    /// Its terminal is the one on its standard input.
    fn with_terminal(mut self) -> Command {
        self.command.args(["--ctty", "--wait"]);
        self.finish()
    }

    fn finish(mut self) -> Command {
        self.command.arg(&self.program).args(&self.arguments);
        self.command
    }
}

/// Run the tool with no terminal at all, with `typed` on its standard input.
pub fn without_terminal(
    name: &str,
    folder: &Path,
    arguments: &[&str],
    settings: &[(&str, &str)],
    typed: &str,
) -> Ran {
    let mut process = session(name, folder, arguments, settings)
        .finish()
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    let mut input = process.stdin.take().unwrap();
    // It may end before it has read all of it.
    let _ = input.write_all(typed.as_bytes());
    drop(input);
    Ran::from(process.wait_with_output().unwrap())
}
