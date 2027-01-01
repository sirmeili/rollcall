//! Firebase, through which phones with the google flavor of the app get their messages: the
//! saved settings (docs/configuration.md), and the service account that sends.

use openssl::pkey::Private;
use openssl::rsa::Rsa;
use serde::Serialize;

use crate::answers::Failure;
use crate::app_settings::{PHONES, read_group, service_account};
use crate::database::Database;
use crate::settings::Settings;

/// What a phone starts Firebase with. None of it is secret.
#[derive(Serialize)]
pub struct Client {
    pub project_id: String,
    app_id: String,
    api_key: String,
    sender_id: String,
}

/// It has no `Debug`, so the key can't be logged by mistake.
pub struct ServiceAccount {
    pub email: String,
    pub key: Rsa<Private>,
}

pub struct Firebase {
    pub client: Client,
    pub account: ServiceAccount,
}

/// Firebase as it is set up now. None unless all five settings are there.
pub async fn saved_firebase(
    database: &Database,
    settings: &Settings,
) -> Result<Option<Firebase>, Failure> {
    let mut saved = read_group(PHONES, database, settings).await?;
    let mut take = |key: &str| {
        let found = saved.iter_mut().find(|it| it.definition.key == key);
        found.and_then(|setting| setting.value.take())
    };
    let mut read = || {
        let client = Client {
            project_id: take("firebase_project_id")?,
            app_id: take("firebase_app_id")?,
            api_key: take("firebase_api_key")?,
            sender_id: take("firebase_sender_id")?,
        };
        // One from the environment wasn't checked when it was set.
        let (email, key) = service_account(&take("firebase_service_account")?)?;
        let account = ServiceAccount { email, key };
        Some(Firebase { client, account })
    };
    Ok(read())
}
