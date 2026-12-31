//! The command-line tools, run as processes in a folder of their own.

use std::io::{BufRead, BufReader, Read};
use std::os::unix::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStderr, Command, Output, Stdio};

use nix::sys::signal::{Signal, kill};
use nix::unistd::Pid;

/// What a tool did.
#[derive(Debug, PartialEq)]
pub struct Ran {
    pub code: i32,
    pub stdout: String,
    pub stderr: String,
}

impl Ran {
    /// All of it, for a snapshot.
    pub fn summary(&self) -> String {
        format!(
            "exit code {}\n--- stdout\n{}--- stderr\n{}",
            self.code, self.stdout, self.stderr
        )
    }
}

pub struct Tool(Command);

impl Tool {
    /// A tool as it is run in the image, by its name, in `folder`, with none of its settings.
    pub fn new(name: &str, folder: &Path) -> Self {
        let mut command = Command::new(env!("CARGO_BIN_EXE_rollcall"));
        command
            // As the link in the image does.
            .arg0(name)
            // Away from any .env file, which the tools read.
            .current_dir(folder)
            // Python fits its help to the terminal.
            .env("COLUMNS", "80")
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        Self(command)
    }

    pub fn arguments<Text: AsRef<str>>(mut self, arguments: &[Text]) -> Self {
        self.0.args(arguments.iter().map(AsRef::as_ref));
        self
    }

    /// For a run that the test kills, so that it writes no coverage profile (`without_profile`).
    pub fn killed_on_purpose(mut self) -> Self {
        without_profile(&mut self.0);
        self
    }

    pub fn set(mut self, name: &str, value: &str) -> Self {
        self.0.env(name, value);
        self
    }

    /// Run it to its end.
    pub fn run(mut self) -> Ran {
        Ran::from(self.0.output().unwrap())
    }

    /// Start it, to be stopped with `interrupt`.
    pub fn start(mut self) -> Running {
        let mut process = self.0.spawn().unwrap();
        let stderr = BufReader::new(process.stderr.take().unwrap());
        Running {
            process: Some(process),
            stderr,
            read: String::new(),
        }
    }
}

impl From<Output> for Ran {
    fn from(output: Output) -> Self {
        Self {
            code: output.status.code().expect("it was killed by a signal"),
            stdout: String::from_utf8(output.stdout).unwrap(),
            stderr: String::from_utf8(output.stderr).unwrap(),
        }
    }
}

pub struct Running {
    process: Option<Child>,
    stderr: BufReader<ChildStderr>,
    /// What it has said on stderr so far.
    read: String,
}

impl Running {
    /// Wait until it has said a line on stderr.
    pub fn wait_for_line(&mut self, line: &str) {
        while !self.read.lines().any(|said| said == line) {
            let read = self.stderr.read_line(&mut self.read).unwrap();
            assert!(read > 0, "it ended without {line:?}: {}", self.read);
        }
    }

    /// Whether it has not ended yet.
    pub fn is_running(&mut self) -> bool {
        let process = self.process.as_mut().unwrap();
        process.try_wait().unwrap().is_none()
    }

    /// Press Ctrl+C, and wait until it has ended.
    pub fn interrupt(mut self) -> Ran {
        let process = self.process.take().unwrap();
        kill(Pid::from_raw(process.id().cast_signed()), Signal::SIGINT).unwrap();
        self.end(process)
    }

    /// Wait until it ends by itself.
    pub fn wait(mut self) -> Ran {
        let process = self.process.take().unwrap();
        self.end(process)
    }

    fn end(&mut self, process: Child) -> Ran {
        self.stderr.read_to_string(&mut self.read).unwrap();
        let mut ran = Ran::from(process.wait_with_output().unwrap());
        ran.stderr.clone_from(&self.read);
        ran
    }
}

/// A failed test doesn't leave it running.
impl Drop for Running {
    fn drop(&mut self) {
        if let Some(process) = &mut self.process {
            let _ = process.kill();
            let _ = process.wait();
        }
    }
}

/// A process that is killed can be cut off while it writes its coverage profile, and a broken
/// profile stops `cargo llvm-cov` merging any. One that the test kills on purpose writes none;
/// those that end by themselves keep theirs.
pub fn without_profile(command: &mut Command) -> &mut Command {
    command.env("LLVM_PROFILE_FILE", "/dev/null")
}

/// A link to the program by the tool's name, in `folder`, as in the image: for running it through
/// another program, which can't choose the name it is run by.
pub fn linked(name: &str, folder: &Path) -> PathBuf {
    let links = folder.join(".tools");
    let link = links.join(name);
    if !link.exists() {
        std::fs::create_dir_all(&links).unwrap();
        std::os::unix::fs::symlink(env!("CARGO_BIN_EXE_rollcall"), &link).unwrap();
    }
    link
}

/// A real report or capture from a printer, with its identifiers replaced.
pub fn report(name: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../server/tests/printer/reports")
        .join(name)
}
