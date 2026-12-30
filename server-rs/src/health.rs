//! `GET /api/v1/health`: that the server works, which release it is, and the state of its links
//! to Home Assistant. Anyone may ask.

use std::time::Duration;

use axum::Json;
use axum::extract::State;
use serde::{Deserialize, Serialize};
use tokio::time::timeout;

use crate::answers::Failure;
use crate::app::App;
use crate::forward::get_from_python;

/// Answered by the Python server's `front_door.py`, only to the front door.
const HOME_ASSISTANT: &str = "/front-door/home-assistant";
/// Less than the 4 seconds the container's health check waits (Dockerfile).
const PATIENCE: Duration = Duration::from_secs(3);

#[derive(Serialize)]
pub struct Health {
    status: &'static str,
    version: String,
    home_assistant: HomeAssistant,
}

#[derive(Deserialize, Serialize)]
struct HomeAssistant {
    /// off, connecting, connected or disconnected.
    mqtt: String,
    /// off, ready or failing.
    events: String,
}

/// The Python server still has the links to Home Assistant. Asking it for their state is also
/// how this finds out whether it works: most routes need it, so without it RollCall is unhealthy.
pub async fn get_health(State(app): State<App>) -> Result<Json<Health>, Failure> {
    let answer = timeout(PATIENCE, get_from_python(&app.python, HOME_ASSISTANT)).await;
    let home_assistant = answer
        .map_err(|_| "no answer in time".to_owned())
        .and_then(|answer| answer.map_err(|error| error.to_string()))
        .and_then(|body| serde_json::from_slice(&body).map_err(|error| error.to_string()));
    match home_assistant {
        Ok(home_assistant) => Ok(Json(Health {
            status: "ok",
            version: app.settings.version.clone(),
            home_assistant,
        })),
        Err(error) => {
            eprintln!("rollcall: unhealthy: the Python server: {error}");
            Err(Failure::Starting)
        }
    }
}
