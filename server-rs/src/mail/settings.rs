//! The saved email settings, as the mail server to send with.

use crate::answers::Failure;
use crate::app_settings::{EMAIL, read_group};
use crate::database::Database;
use crate::settings::Settings;

/// How the connection to the mail server is encrypted.
#[derive(Clone, Copy, PartialEq)]
pub enum Security {
    /// After a start in plain text.
    StartTls,
    /// From the start.
    Tls,
    Never,
}

impl Security {
    pub fn named(name: &str) -> Option<Self> {
        match name {
            "starttls" => Some(Self::StartTls),
            "tls" => Some(Self::Tls),
            "none" => Some(Self::Never),
            _ => None,
        }
    }
}

/// It holds the password, so it has no `Debug`.
pub struct MailServer {
    pub host: String,
    pub port: u16,
    pub security: Security,
    /// Without one, there is no login.
    pub user: Option<String>,
    pub password: Option<String>,
    pub from: Option<String>,
}

const PORT: u16 = 587;

/// The saved mail server. None if email is off, which it is without a host.
pub async fn saved_server(
    database: &Database,
    settings: &Settings,
) -> Result<Option<MailServer>, Failure> {
    let mut saved = read_group(EMAIL, database, settings).await?;
    let mut take = |key: &str| {
        let found = saved.iter_mut().find(|it| it.definition.key == key);
        found.and_then(|setting| setting.value.take())
    };
    let Some(host) = take("smtp_host") else {
        return Ok(None);
    };
    let port = take("smtp_port").and_then(|port| port.parse().ok());
    let security = take("smtp_security").and_then(|name| Security::named(&name));
    Ok(Some(MailServer {
        host,
        port: port.unwrap_or(PORT),
        security: security.unwrap_or(Security::StartTls),
        user: take("smtp_user"),
        password: take("smtp_password"),
        from: take("smtp_from"),
    }))
}
