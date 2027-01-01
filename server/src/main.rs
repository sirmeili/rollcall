//! The `rollcall` program: the container's first process.

use std::error::Error;
use std::net::SocketAddr;
use std::process::ExitCode;
use std::sync::Arc;
use std::time::Duration;

use rollcall::app::{App, routes};
use rollcall::catalog::CatalogSchedule;
use rollcall::clock::SystemClock;
use rollcall::connections::{Connections, IDLE};
use rollcall::database::Database;
use rollcall::health::check_health;
use rollcall::home_assistant::HomeAssistant;
use rollcall::nightly_backups::NightlyBackups;
use rollcall::options::{Options, Task};
use rollcall::poll::DatabasePoll;
use rollcall::printer::PrinterLinks;
use rollcall::schema::migrate;
use rollcall::settings::Settings;
use rollcall::tools;
use rollcall::variables::Variables;
use rollcall::web_app::WebApp;
use tokio::net::TcpListener;
use tokio::signal::unix::{SignalKind, signal};

/// Docker kills a container 10 seconds after asking it to stop, so everything ends before that.
const STOP_CONNECTIONS: Duration = Duration::from_secs(9);

const BAD_ARGUMENTS: u8 = 2;

#[tokio::main]
async fn main() -> ExitCode {
    // The command-line tools are this program under other names.
    if let Some(code) = tools::run(std::env::args_os()).await {
        return code;
    }
    let options = match Options::parse(std::env::args().skip(1)) {
        Ok(options) => options,
        Err(mistake) => {
            eprintln!("rollcall: {mistake}");
            return ExitCode::from(BAD_ARGUMENTS);
        }
    };
    let done = match options.task {
        Task::Serve => serve(options.listen).await,
        Task::CheckHealth => check_health(options.listen).await,
        Task::Migrate => migrate_only().await,
    };
    match done {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("rollcall: {error}");
            ExitCode::FAILURE
        }
    }
}

async fn migrate_only() -> Result<(), Box<dyn Error>> {
    let settings = Settings::read(&Variables::read())?;
    migrate(&settings.database).await
}

/// Serve until a signal says stop.
async fn serve(listen: SocketAddr) -> Result<(), Box<dyn Error>> {
    let mut terminate = signal(SignalKind::terminate())?;
    let mut interrupt = signal(SignalKind::interrupt())?;
    let settings = Settings::read(&Variables::read())?;
    let web = WebApp::read(&settings.web_dir).map_err(|error| {
        let folder = settings.web_dir.display();
        format!("could not read the web app in {folder}: {error}")
    })?;

    let listener = TcpListener::bind(listen)
        .await
        .map_err(|error| format!("could not listen on {listen}: {error}"))?;
    // Once it is sure that nothing else already serves at this address. A client that connects
    // meanwhile waits.
    migrate(&settings.database).await?;
    let database = Database::new(&settings.database);

    let connections = Connections::new(IDLE);
    let clock = Arc::new(SystemClock::start());
    let app = App::new(settings, database.clone(), web, clock).await?;
    let (mail, push) = (app.mail.clone(), app.push.clone());
    let catalog = CatalogSchedule::start(&app);
    HomeAssistant::start(&app).await;
    let home_assistant = app.home_assistant.clone();
    PrinterLinks::start(&app).await;
    let printers = app.printers.clone();
    let backups = NightlyBackups::start(&app);
    // Always, whether or not Home Assistant is set up (ADR-0009).
    let poll = DatabasePoll::new(&app).start();
    eprintln!("rollcall: listening on http://{}", listener.local_addr()?);
    tokio::select! {
        () = connections.accept(&listener, routes(app)) => {}
        _ = terminate.recv() => {}
        _ = interrupt.recv() => {}
    }

    eprintln!("rollcall: stopping");
    drop(listener);
    catalog.stop();
    poll.stop().await;
    tokio::join!(
        connections.finish(STOP_CONNECTIONS),
        mail.stop(),
        push.stop(),
        home_assistant.stop(),
        async {
            if let Some(backups) = backups {
                backups.stop().await;
            }
        },
        printers.stop()
    );
    // Last, once nothing else uses the database.
    database.close().await;
    eprintln!("rollcall: stopped");
    Ok(())
}
