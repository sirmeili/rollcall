//! A Docker Compose stack that runs the image, for the tests that are only run on request
//! (README.md, Tests of the image).

use std::env;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::{Duration, Instant};

use reqwest::{Client, Method, RequestBuilder};
use serde_json::{Value, json};
use tokio::time::sleep;

use super::answer::send;

const TOO_LONG: Duration = Duration::from_secs(30);

/// A variable that says what to test, or `default`.
pub fn given(name: &str, default: &str) -> String {
    env::var(name).unwrap_or(default.to_owned())
}

/// The computer whose Docker runs the stack. In a container that isn't this one.
pub fn host() -> String {
    given("TEST_HOST", "127.0.0.1")
}

/// Its containers and volumes are removed when it goes out of scope, and before it is first used.
pub struct Stack {
    file: PathBuf,
    project: &'static str,
    port: u16,
    settings: Vec<(&'static str, String)>,
}

impl Stack {
    /// `file` is in `deploy/`. `settings` are those that the file reads, with its port.
    pub fn new(
        file: &str,
        project: &'static str,
        port: u16,
        settings: Vec<(&'static str, String)>,
    ) -> Self {
        let deploy = Path::new(env!("CARGO_MANIFEST_DIR")).join("../deploy");
        let stack = Self {
            file: deploy.join(file),
            project,
            port,
            settings,
        };
        stack.compose(&["down", "--volumes"]);
        stack
    }

    pub fn set(&mut self, name: &'static str, value: &str) {
        self.settings.retain(|(known, _)| *known != name);
        self.settings.push((name, value.to_owned()));
    }

    fn command(&self, arguments: &[&str]) -> Command {
        let mut command = Command::new("docker");
        command
            .args(["compose", "--project-name", self.project, "--file"])
            .arg(&self.file)
            .args(arguments)
            .envs(self.settings.iter().map(|(name, value)| (name, value)));
        command
    }

    /// Run `docker compose`, and give what it writes.
    pub fn compose(&self, arguments: &[&str]) -> String {
        let output = self.command(arguments).output().unwrap();
        let errors = String::from_utf8_lossy(&output.stderr);
        assert!(output.status.success(), "{arguments:?}: {errors}");
        String::from_utf8_lossy(&output.stdout).into_owned()
    }

    /// Start a service and what it needs, and wait until it is healthy.
    pub async fn up(&self, service: &str) {
        let wait = ["--detach", "--wait", "--wait-timeout", "120"];
        self.compose(&[&["up"], &wait[..], &[service]].concat());
        // The health check asks inside the container.
        let start = Instant::now();
        while self.get("/health").send().await.is_err() {
            assert!(start.elapsed() < TOO_LONG, "{}", self.logs(service));
            sleep(Duration::from_millis(200)).await;
        }
    }

    pub fn logs(&self, service: &str) -> String {
        self.compose(&["logs", "--no-color", "--no-log-prefix", service])
    }

    /// Run a command in a service's container.
    pub fn run(&self, service: &str, command: &[&str]) -> String {
        self.compose(&[&["exec", "-T", service], command].concat())
    }

    /// One line of `docker inspect` about a service's container.
    pub fn inspect(&self, service: &str, format: &str) -> String {
        let id = self.compose(&["ps", "--all", "--quiet", service]);
        let mut command = Command::new("docker");
        command.args(["inspect", "--format", format, id.trim()]);
        let output = command.output().unwrap();
        assert!(output.status.success(), "{output:?}");
        String::from_utf8(output.stdout).unwrap().trim().to_owned()
    }

    pub fn address(&self) -> String {
        format!("http://{}:{}", host(), self.port)
    }

    pub fn request(&self, method: Method, path: &str) -> RequestBuilder {
        let url = format!("{}/api/v1{path}", self.address());
        let request = Client::new().request(method, url);
        request.header("X-Requested-With", "rollcall")
    }

    pub fn get(&self, path: &str) -> RequestBuilder {
        self.request(Method::GET, path)
    }

    /// The code for first-start setup, which the server writes to its log.
    pub fn setup_codes(&self, service: &str) -> Vec<String> {
        let log = self.logs(service);
        let codes = log.split("setup code: ").skip(1);
        codes.map(|rest| rest[..14].to_owned()).collect()
    }

    /// Set up the first Admin, `frank`.
    pub async fn set_up(&self, service: &str, password: &str) -> Session {
        let codes = self.setup_codes(service);
        assert_eq!(codes.len(), 1, "{}", self.logs(service));
        let body = json!({"code": codes[0], "username": "frank", "password": password});
        let answer = send(self.request(Method::POST, "/setup").json(&body)).await;
        assert_eq!(answer.status, 201, "{}", answer.text);
        self.sign_in("frank", password).await
    }

    pub async fn sign_in(&self, username: &str, password: &str) -> Session {
        let body = json!({"username": username, "password": password});
        let answer = send(self.request(Method::POST, "/auth/login").json(&body)).await;
        assert_eq!(answer.status, 200, "{}", answer.text);
        let cookie = answer.header("set-cookie").unwrap();
        Session(cookie.split(';').next().unwrap().to_owned())
    }

    /// Ask as someone who is signed in, and read the JSON of an answer that isn't a refusal.
    pub async fn ask(&self, who: &Session, method: Method, path: &str, body: Value) -> Value {
        let mut request = self.request(method, path).header("Cookie", &who.0);
        if !body.is_null() {
            request = request.json(&body);
        }
        let answer = send(request).await;
        assert!(answer.status < 300, "{path}: {}", answer.text);
        answer.json()
    }

    pub async fn read(&self, who: &Session, path: &str) -> Value {
        self.ask(who, Method::GET, path, Value::Null).await
    }
}

/// The cookie of someone who is signed in.
pub struct Session(String);

impl Drop for Stack {
    fn drop(&mut self) {
        if std::thread::panicking() {
            // The containers go, so their logs are kept here.
            let logs = self.command(&["logs", "--no-color"]).output();
            eprintln!("{}", String::from_utf8_lossy(&logs.unwrap().stdout));
        }
        let _ = self.command(&["down", "--volumes"]).output();
    }
}
