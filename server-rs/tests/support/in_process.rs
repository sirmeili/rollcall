//! The routes called in the test's own process, with a clock that the test moves. For what
//! depends on time passing; everything else is tested from outside (server.rs).
//!
//! ```ignore
//! let app = InProcess::start().await;
//! app.sql(&new_user("alice", "viewer")).await;
//!
//! app.clock.pass(Duration::days(30));
//! let answer = app.send(request).await;
//! ```
//!
//! There is no Python server, so the routes that ask it something, such as health, can't answer.

use std::net::SocketAddr;
use std::path::Path;
use std::pin::{Pin, pin};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

use axum::Router;
use axum::body::Body;
use axum::http::Request;
use http_body_util::BodyExt;
use rollcall::Peer;
use rollcall::app::{App, routes};
use rollcall::catalog::CatalogSchedule;
use rollcall::clock::Clock;
use rollcall::connections::Connections;
use rollcall::database::Database;
use rollcall::home_assistant::HomeAssistant;
use rollcall::mail::MailSender;
use rollcall::nightly_backups::NightlyBackups;
use rollcall::poll::DatabasePoll;
use rollcall::printer::PrinterLinks;
use rollcall::push::PushSender;
use rollcall::schema::migrate;
use rollcall::settings::Settings;
use rollcall::variables::Variables;
use rollcall::web_app::WebApp;
use sqlx::AssertSqlSafe;
use tempfile::TempDir;
use time::{Duration, OffsetDateTime};
use tokio::net::TcpListener;
use tokio::sync::Notify;
use tower::ServiceExt;

use super::answer::Answer;
use super::program::DATABASE;

/// Starts at 2026-11-01 09:00, and moves only when the test says so.
pub struct TestClock {
    now: Mutex<(OffsetDateTime, std::time::Duration)>,
    moved: Notify,
    /// The number of each wait that began and hasn't ended, and when it is over.
    waiting: Mutex<Vec<(usize, std::time::Duration)>>,
    waits: AtomicUsize,
}

impl TestClock {
    fn start() -> Self {
        let start = OffsetDateTime::from_unix_timestamp(1_793_523_600).unwrap();
        Self {
            now: Mutex::new((start, std::time::Duration::ZERO)),
            moved: Notify::new(),
            waiting: Mutex::default(),
            waits: AtomicUsize::new(0),
        }
    }

    pub fn pass(&self, time: Duration) {
        let mut clock = self.now.lock().unwrap();
        clock.0 += time;
        clock.1 += time.unsigned_abs();
        self.moved.notify_waiters();
    }

    /// How often the server began to wait for a moment. A queue with nothing to send waits for
    /// none.
    pub fn waits(&self) -> usize {
        self.waits.load(Ordering::SeqCst)
    }

    /// How many parts of the server wait for a moment that hasn't come yet.
    pub fn waiting(&self) -> usize {
        self.moments().len()
    }

    /// Let time pass until the first of those moments.
    pub fn pass_to_the_next_moment(&self) {
        let next = self.moments().into_iter().min().expect("nothing waits");
        self.pass((next - self.running()).try_into().unwrap());
    }

    fn moments(&self) -> Vec<std::time::Duration> {
        let now = self.running();
        let waiting = self.waiting.lock().unwrap();
        let moments = waiting.iter().map(|(_, moment)| *moment);
        moments.filter(|moment| *moment > now).collect()
    }

    /// Someone sets the system's clock.
    pub fn set_ahead(&self, time: Duration) {
        self.now.lock().unwrap().0 += time;
    }
}

/// A wait, which also ends when the server stops waiting.
struct Wait<'a>(&'a TestClock, usize);

impl Drop for Wait<'_> {
    fn drop(&mut self) {
        let mut waiting = self.0.waiting.lock().unwrap();
        waiting.retain(|(number, _)| *number != self.1);
    }
}

impl Clock for TestClock {
    fn now(&self) -> OffsetDateTime {
        self.now.lock().unwrap().0
    }

    fn running(&self) -> std::time::Duration {
        self.now.lock().unwrap().1
    }

    fn wait_until(
        &self,
        moment: std::time::Duration,
    ) -> Pin<Box<dyn Future<Output = ()> + Send + '_>> {
        let wait = (moment < std::time::Duration::MAX).then(|| {
            let number = self.waits.fetch_add(1, Ordering::SeqCst);
            self.waiting.lock().unwrap().push((number, moment));
            Wait(self, number)
        });
        Box::pin(async move {
            let _wait = wait;
            loop {
                let mut moved = pin!(self.moved.notified());
                // From here on, a move isn't missed.
                moved.as_mut().enable();
                if self.running() >= moment {
                    return;
                }
                moved.await;
            }
        })
    }
}

pub struct InProcess {
    pub clock: Arc<TestClock>,
    /// What sends the server's emails.
    pub mail: Arc<MailSender>,
    /// What sends its phone notifications.
    pub push: Arc<PushSender>,
    app: App,
    routes: Router,
    database: Database,
    _folder: TempDir,
}

impl InProcess {
    pub async fn start() -> Self {
        Self::start_with(&[]).await
    }

    /// With some of the settings in docs/configuration.md.
    pub async fn start_with(settings: &[(&str, &str)]) -> Self {
        let folder = tempfile::tempdir().unwrap();
        let file = folder.path().join(DATABASE);
        migrate(&file).await.unwrap();
        let database = Database::new(&file);
        let url = format!("sqlite:///{}", file.display());
        let mut variables = settings.to_vec();
        variables.push(("DATABASE_URL", &url));
        let settings = Settings::read(&Variables::new(&variables, "")).unwrap();
        let clock = Arc::new(TestClock::start());
        let no_python = Arc::from(Path::new("no-python.sock"));
        let app = App::new(
            no_python,
            settings,
            database.clone(),
            WebApp::default(),
            clock.clone(),
        );
        let app = app.await.unwrap();
        Self {
            clock,
            mail: app.mail.clone(),
            push: app.push.clone(),
            routes: routes(app.clone()),
            app,
            database,
            _folder: folder,
        }
    }

    /// Listen as the program does, but with this limit for a connection with no request on it.
    pub async fn listen(&self, idle: std::time::Duration) -> SocketAddr {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = listener.local_addr().unwrap();
        let routes = self.routes.clone();
        tokio::spawn(async move { Connections::new(idle).accept(&listener, routes).await });
        address
    }

    /// The database poll, which the test runs a step at a time, or starts as the program does.
    /// Another is the poll after a restart.
    pub fn database_poll(&self) -> Arc<DatabasePoll> {
        DatabasePoll::new(&self.app)
    }

    /// Start the links to Home Assistant with the settings in use, as the program does.
    pub async fn start_home_assistant(&self) {
        HomeAssistant::start(&self.app).await;
    }

    pub fn home_assistant(&self) -> &HomeAssistant {
        &self.app.home_assistant
    }

    /// Start a link to each saved printer, as the program does.
    pub async fn start_printers(&self) {
        PrinterLinks::start(&self.app).await;
    }

    /// Start one printer's link again, as saving it does.
    pub async fn reload_printer(&self, id: i64) {
        self.app.printers.reload(&self.app, id).await;
    }

    /// Stop the printers' links, as the program does as it stops.
    pub async fn stop_printers(&self) {
        self.app.printers.stop().await;
    }

    /// Let the catalog sync by itself, as the program does.
    pub fn sync_by_schedule(&self) -> CatalogSchedule {
        CatalogSchedule::start(&self.app)
    }

    /// Take the nightly backups, as the program does.
    pub fn back_up_nightly(&self) -> Option<NightlyBackups> {
        NightlyBackups::start(&self.app)
    }

    pub async fn send(&self, mut request: Request<Body>) -> Answer {
        let peer = SocketAddr::from(([127, 0, 0, 1], 4711));
        request.extensions_mut().insert(Peer(peer));
        let answer = self.routes.clone().oneshot(request).await.unwrap();
        let (head, body) = answer.into_parts();
        let body = body.collect().await.unwrap().to_bytes();
        Answer {
            status: head.status.as_u16(),
            headers: head.headers,
            text: String::from_utf8(body.to_vec()).unwrap(),
        }
    }

    pub async fn sql(&self, statements: &str) {
        sqlx::raw_sql(AssertSqlSafe(statements))
            .execute(self.database.connections())
            .await
            .unwrap();
    }

    /// The first column of the one row that `query` gives.
    pub async fn value(&self, query: &str) -> Option<String> {
        sqlx::query_scalar(AssertSqlSafe(query))
            .fetch_one(self.database.connections())
            .await
            .unwrap()
    }
}
