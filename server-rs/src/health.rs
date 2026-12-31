//! `GET /api/v1/health`: that the server works, which release it is, and the state of its links
//! to Home Assistant. Anyone may ask.

use std::time::Duration;

use axum::Json;
use axum::extract::State;
use serde::Serialize;
use tokio::time::timeout;

use crate::answers::Failure;
use crate::app::App;
use crate::forward::get_from_python;
use crate::home_assistant::Status;

/// Answered by the Python server's `front_door.py`, only to the front door.
const ALIVE: &str = "/front-door/alive";
/// Less than the 4 seconds the container's health check waits (Dockerfile).
const PATIENCE: Duration = Duration::from_secs(3);

#[derive(Serialize)]
pub struct Health {
    status: &'static str,
    version: String,
    home_assistant: Status,
}

/// Most routes still need the Python server, so without it RollCall is unhealthy.
pub async fn get_health(State(app): State<App>) -> Result<Json<Health>, Failure> {
    let answer = timeout(PATIENCE, get_from_python(&app.python, ALIVE)).await;
    let alive = answer
        .map_err(|_| "no answer in time".to_owned())
        .and_then(|answer| answer.map_err(|error| error.to_string()));
    match alive {
        Ok(_) => Ok(Json(Health {
            status: "ok",
            version: app.settings.version.clone(),
            home_assistant: app.home_assistant.status(),
        })),
        Err(error) => {
            eprintln!("rollcall: unhealthy: the Python server: {error}");
            Err(Failure::Starting)
        }
    }
}
