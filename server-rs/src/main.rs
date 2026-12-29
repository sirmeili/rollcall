//! The `rollcall` program: the container's first process.

use std::error::Error;
use std::fs::Permissions;
use std::os::unix::fs::PermissionsExt;
use std::process::ExitCode;
use std::sync::Arc;
use std::time::Duration;

use rollcall::app::app;
use rollcall::connections::{Connections, IDLE};
use rollcall::options::Options;
use rollcall::python_server::PythonServer;
use tokio::net::TcpListener;
use tokio::signal::unix::{SignalKind, signal};

/// Docker kills a container 10 seconds after asking it to stop, so everything ends before that.
const STOP_PYTHON: Duration = Duration::from_secs(8);
const STOP_CONNECTIONS: Duration = Duration::from_secs(9);

const BAD_ARGUMENTS: u8 = 2;

#[tokio::main]
async fn main() -> ExitCode {
    let options = match Options::parse(std::env::args().skip(1)) {
        Ok(options) => options,
        Err(mistake) => {
            eprintln!("rollcall: {mistake}");
            return ExitCode::from(BAD_ARGUMENTS);
        }
    };
    match run(options).await {
        Ok(code) => code,
        Err(error) => {
            eprintln!("rollcall: {error}");
            ExitCode::FAILURE
        }
    }
}

/// Serve until a signal says stop, or until the Python server can't start.
async fn run(options: Options) -> Result<ExitCode, Box<dyn Error>> {
    let mut terminate = signal(SignalKind::terminate())?;
    let mut interrupt = signal(SignalKind::interrupt())?;

    // A new folder only this user can open. uvicorn lets everyone use the socket itself.
    let folder = tempfile::Builder::new()
        .prefix("rollcall-")
        .permissions(Permissions::from_mode(0o700))
        .tempdir()?;
    let socket = folder.path().join("server.sock");
    let mut python = PythonServer::new(options.command, &socket)?;

    let listener = TcpListener::bind(options.listen)
        .await
        .map_err(|error| format!("could not listen on {}: {error}", options.listen))?;
    eprintln!("rollcall: listening on http://{}", listener.local_addr()?);

    let connections = Connections::new(IDLE);
    let app = app(Arc::from(socket));
    tokio::select! {
        why = python.keep_running() => {
            eprintln!("rollcall: the Python server can't start: {why}");
            return Ok(ExitCode::from(why.exit_code()));
        }
        () = connections.accept(&listener, app) => {}
        _ = terminate.recv() => {}
        _ = interrupt.recv() => {}
    }

    eprintln!("rollcall: stopping");
    drop(listener);
    // Together: the Python server stops once it has answered the requests still open.
    tokio::join!(
        connections.finish(STOP_CONNECTIONS),
        python.stop(STOP_PYTHON)
    );
    eprintln!("rollcall: stopped");
    Ok(ExitCode::SUCCESS)
}
