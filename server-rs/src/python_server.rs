//! The Python server as a child process: starting it, starting it again if it dies, and
//! stopping it.
//!
//! In the container the front door is process 1, so orphaned processes become its children too,
//! and it must collect them when they end. That is why it waits for any child, not one.

use std::fmt;
use std::io;
use std::os::unix::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::{Duration, Instant};

use nix::sys::signal::{Signal, kill, killpg};
use nix::sys::wait::{WaitPidFlag, WaitStatus, waitpid};
use nix::unistd::Pid;
use tokio::net::UnixStream;
use tokio::signal::unix::{Signal as SignalStream, SignalKind, signal};
use tokio::time::{sleep, timeout};

use crate::backoff::Backoff;

const LOOK_AGAIN: Duration = Duration::from_millis(50);

pub struct PythonServer {
    command: Vec<String>,
    socket: PathBuf,
    child_ended: SignalStream,
    running: Option<Pid>,
}

/// How the child process ended.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Ended {
    Code(i32),
    Killed(Signal),
}

impl fmt::Display for Ended {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Code(code) => write!(formatter, "exited with code {code}"),
            Self::Killed(signal) => write!(formatter, "was killed by {signal}"),
        }
    }
}

/// Why the server can't run at all, such as a database it refuses.
#[derive(Debug)]
pub enum CannotStart {
    NoProcess(io::Error),
    Ended(Ended),
}

impl CannotStart {
    /// The front door's own exit code: the Python server's, unless that would look like success.
    pub fn exit_code(&self) -> u8 {
        match self {
            Self::Ended(Ended::Code(code)) => u8::try_from(*code).unwrap_or(1).max(1),
            _ => 1,
        }
    }
}

impl fmt::Display for CannotStart {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NoProcess(error) => write!(formatter, "it could not be run: {error}"),
            Self::Ended(ended) => write!(formatter, "it {ended} before it was ready"),
        }
    }
}

impl PythonServer {
    /// `command` is given `--uds <socket>` as its last arguments.
    pub fn new(command: Vec<String>, socket: &Path) -> io::Result<Self> {
        Ok(Self {
            command,
            socket: socket.to_owned(),
            child_ended: signal(SignalKind::child())?,
            running: None,
        })
    }

    /// Run the server, and start it again whenever it dies. Returns only when it ends before it
    /// was ready: trying again here would not help, and the container's restart policy decides.
    /// `on_ready` is called each time the server is ready.
    pub async fn keep_running(&mut self, on_ready: impl Fn()) -> CannotStart {
        let mut backoff = Backoff::new();
        loop {
            let child = match self.start() {
                Ok(child) => child,
                Err(error) => return CannotStart::NoProcess(error),
            };
            let socket = self.socket.clone();
            tokio::select! {
                ended = self.ended(child) => return CannotStart::Ended(ended),
                () = accepts_connections(&socket) => {}
            }
            let ready = Instant::now();
            on_ready();
            eprintln!("rollcall: the Python server is ready");

            let ended = self.ended(child).await;
            let delay = backoff.delay_after(ready.elapsed());
            let seconds = delay.as_secs();
            eprintln!("rollcall: the Python server {ended}; starting it again in {seconds} s");
            sleep(delay).await;
        }
    }

    /// Ask the server to stop, and kill it if it hasn't within `limit`.
    pub async fn stop(&mut self, limit: Duration) {
        let Some(child) = self.running else { return };
        // This fails only if the process is gone already.
        let _ = kill(child, Signal::SIGTERM);
        if timeout(limit, self.ended(child)).await.is_err() {
            eprintln!("rollcall: the Python server did not stop in time, so it is killed");
            // Its whole group, so nothing it started is left behind.
            let _ = killpg(child, Signal::SIGKILL);
            self.ended(child).await;
        }
    }

    // The child is not waited for here: `ended` does that, for every child.
    fn start(&mut self) -> io::Result<Pid> {
        // Left by a server that was killed.
        let _ = std::fs::remove_file(&self.socket);
        let child = Command::new(&self.command[0])
            .args(&self.command[1..])
            .arg("--uds")
            .arg(&self.socket)
            // Its own group, so Ctrl+C in a terminal reaches only the front door, which then
            // stops the server in order.
            .process_group(0)
            .spawn()?;
        let child = Pid::from_raw(child.id().cast_signed());
        self.running = Some(child);
        Ok(child)
    }

    async fn ended(&mut self, child: Pid) -> Ended {
        loop {
            if let Some(ended) = collect_ended_children(child) {
                self.running = None;
                return ended;
            }
            self.child_ended.recv().await;
        }
    }
}

/// Collect every child process that has ended, and say how `wanted` did, if it was one of them.
fn collect_ended_children(wanted: Pid) -> Option<Ended> {
    loop {
        let (child, ended) = match waitpid(None, Some(WaitPidFlag::WNOHANG)) {
            Ok(WaitStatus::Exited(child, code)) => (child, Ended::Code(code)),
            Ok(WaitStatus::Signaled(child, signal, _)) => (child, Ended::Killed(signal)),
            // The others are still running, or there are none.
            Ok(WaitStatus::StillAlive) | Err(_) => return None,
            Ok(_) => continue,
        };
        if child == wanted {
            return Some(ended);
        }
    }
}

/// Wait until the server listens on its socket, which uvicorn does once the app has started.
async fn accepts_connections(socket: &Path) {
    while UnixStream::connect(socket).await.is_err() {
        sleep(LOOK_AGAIN).await;
    }
}
