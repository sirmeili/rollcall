//! The Devices page's Test of a printer: connect once, and say goodbye.
//!
//! The certificate is compared before anything is sent: with a pin, another certificate is a
//! mismatch, and never gets the access code. Without a pin, the certificate found is trusted for
//! this one connection, as the first time, but isn't pinned. The answer is only what kind of
//! problem there was, never the printer's own words.

use rumqttc::mqttbytes::v4::ConnectReturnCode;
use serde::Serialize;

use super::connection::{Printer, PrinterError};
use crate::mqtt::MqttError;

#[derive(Debug, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Check {
    Ok,
    Unreachable,
    /// The access code wasn't accepted.
    Refused,
    PinMismatch,
    Error,
}

pub async fn check(printer: &Printer, pinned: Option<&str>) -> Check {
    let Ok(found) = printer.fingerprint().await else {
        return Check::Unreachable;
    };
    if pinned.is_some_and(|pinned| found != pinned.to_lowercase()) {
        return Check::PinMismatch;
    }
    match printer.connect("rollcall-test", &found).await {
        Ok(connection) => {
            connection.disconnect().await;
            Check::Ok
        }
        Err(PrinterError::Mqtt(MqttError::Refused(code))) => match code {
            ConnectReturnCode::BadUserNamePassword | ConnectReturnCode::NotAuthorized => {
                Check::Refused
            }
            _ => Check::Error,
        },
        Err(_) => Check::Unreachable,
    }
}
