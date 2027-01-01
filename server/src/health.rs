//! `GET /api/v1/health`: that the server works, which release it is, and the state of its links
//! to Home Assistant. Anyone may ask. `rollcall healthcheck`, the container's health check, does.

use std::error::Error;
use std::net::{Ipv4Addr, SocketAddr};
use std::time::Duration;

use axum::Json;
use axum::extract::State;
use reqwest::Client;
use serde::Serialize;

use crate::app::App;
use crate::home_assistant::Status;

/// Less than the 5 seconds that Docker waits (Dockerfile).
const PATIENCE: Duration = Duration::from_secs(4);

#[derive(Serialize)]
pub struct Health {
    status: &'static str,
    version: String,
    home_assistant: Status,
}

pub async fn get_health(State(app): State<App>) -> Json<Health> {
    Json(Health {
        status: "ok",
        version: app.settings.version.clone(),
        home_assistant: app.home_assistant.status(),
    })
}

/// Ask the server that listens on this port of this computer how it is. An error says what is
/// wrong with it.
pub async fn check_health(listens: SocketAddr) -> Result<(), Box<dyn Error>> {
    let address = SocketAddr::from((Ipv4Addr::LOCALHOST, listens.port()));
    // Not through a proxy that the environment names: the server is right here.
    let client = Client::builder().no_proxy().timeout(PATIENCE).build()?;
    let asked = client.get(format!("http://{address}/api/v1/health"));
    asked.send().await?.error_for_status()?;
    Ok(())
}
