//! The real `rollcall` program, run as it is in the container.

use std::fs::{self, File};
use std::io::{Read, Write};
use std::net::TcpStream;
use std::path::PathBuf;
use std::process::{Child, Command, ExitStatus};
use std::thread::sleep;
use std::time::{Duration, Instant};

use nix::sys::signal::{Signal, kill};
use nix::unistd::Pid;
use tempfile::TempDir;

const TOO_LONG: Duration = Duration::from_secs(60);

pub struct Program {
    process: Child,
    log: PathBuf,
    pub folder: TempDir,
}

impl Program {
    /// Start it on a free port, with the real Python server on a new database.
    pub fn start() -> Self {
        Self::start_with(&["--listen", "127.0.0.1:0"], &[])
    }

    pub fn start_with(arguments: &[&str], settings: &[(&str, &str)]) -> Self {
        let folder = tempfile::tempdir().unwrap();
        let log = folder.path().join("log.txt");
        let output = File::create(&log).unwrap();
        let database = format!("sqlite:///{}", folder.path().join("rollcall.db").display());
        let process = Command::new(env!("CARGO_BIN_EXE_rollcall"))
            .args(arguments)
            // Away from any .env file, which the Python server would read.
            .current_dir(folder.path())
            .env("DATABASE_URL", database)
            .env("CATALOG_SYNC", "off")
            .envs(settings.iter().copied())
            .stdout(output.try_clone().unwrap())
            .stderr(output)
            .spawn()
            .unwrap();
        Self {
            process,
            log,
            folder,
        }
    }

    pub fn log(&self) -> String {
        fs::read_to_string(&self.log).unwrap()
    }

    /// Wait until the log holds `text` `times` times.
    pub fn wait_for_log(&self, text: &str, times: usize) {
        let start = Instant::now();
        while self.log().matches(text).count() < times {
            assert!(start.elapsed() < TOO_LONG, "no {text:?} in {}", self.log());
            sleep(Duration::from_millis(20));
        }
    }

    pub fn wait_until_ready(&self) {
        self.wait_for_log("the Python server is ready", 1);
    }

    /// The process id of the Python server started last.
    pub fn python(&self) -> Pid {
        let log = self.log();
        let (_, rest) = log.rsplit_once("Started server process [").unwrap();
        let (id, _) = rest.split_once(']').unwrap();
        Pid::from_raw(id.parse().unwrap())
    }

    /// GET `path` with some more header lines, and return the whole answer.
    pub fn get(&self, path: &str, headers: &str) -> String {
        let log = self.log();
        let (_, rest) = log.split_once("listening on http://").unwrap();
        let mut stream = TcpStream::connect(rest.lines().next().unwrap()).unwrap();
        let request =
            format!("GET {path} HTTP/1.1\r\nHost: a\r\nConnection: close\r\n{headers}\r\n");
        stream.write_all(request.as_bytes()).unwrap();
        let mut answer = String::new();
        stream.read_to_string(&mut answer).unwrap();
        answer
    }

    pub fn signal(&self, signal: Signal) {
        let id = Pid::from_raw(self.process.id().cast_signed());
        kill(id, signal).unwrap();
    }

    pub fn wait_for_exit(&mut self) -> ExitStatus {
        let start = Instant::now();
        loop {
            if let Some(status) = self.process.try_wait().unwrap() {
                return status;
            }
            assert!(start.elapsed() < TOO_LONG, "still running: {}", self.log());
            sleep(Duration::from_millis(20));
        }
    }
}

/// A failed test stops the program, so it can stop its Python server.
impl Drop for Program {
    fn drop(&mut self) {
        if let Ok(None) = self.process.try_wait() {
            self.signal(Signal::SIGTERM);
            let _ = self.process.wait();
        }
    }
}

pub fn is_running(process: Pid) -> bool {
    kill(process, None).is_ok()
}
