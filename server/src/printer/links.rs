//! A link for each saved printer that can be connected to. Saving or removing a printer on the
//! Devices page starts its link again with the new values, or stops it.
//!
//! ```ignore
//! PrinterLinks::start(&app).await;         // as the program starts
//! app.printers.reload(&app, id).await;     // the printer was saved or removed
//! app.printers.stop().await;               // as the program stops
//! ```

use std::collections::HashMap;
use std::sync::Mutex;

use tokio::sync::Mutex as AsyncMutex;
use tokio::task::JoinSet;

use super::connection::Printer;
use super::job::Job;
use super::link::{Link, LinkStatus, Seen};
use super::saved::usable;
use crate::answers::Failure;
use crate::app::App;
use crate::sealed::SettingsKey;

#[derive(Default)]
pub struct PrinterLinks {
    /// None before they start, and once they have stopped.
    links: AsyncMutex<Option<HashMap<i64, Link>>>,
    /// What the pages read, which doesn't wait while a link starts again.
    shown: Mutex<HashMap<i64, Seen>>,
}

impl PrinterLinks {
    /// Start a link for each saved printer.
    pub async fn start(app: &App) {
        *app.printers.links.lock().await = Some(HashMap::new());
        let printers = sqlx::query_scalar!(r#"SELECT id AS "id!" FROM printer ORDER BY id"#)
            .fetch_all(app.database.connections())
            .await;
        match printers {
            Ok(printers) => {
                for printer in printers {
                    app.printers.reload(app, printer).await;
                }
            }
            Err(error) => eprintln!("rollcall: could not read the printers: {error}"),
        }
        let count = app.printers.shown.lock().unwrap().len();
        eprintln!("rollcall: watching {count} printer(s)");
    }

    /// Start, start again or stop one printer's link, as it is saved: stopped if the printer is
    /// gone, or can't be connected to.
    pub async fn reload(&self, app: &App, printer: i64) {
        let mut links = self.links.lock().await;
        let Some(links) = links.as_mut() else {
            return;
        };
        self.shown.lock().unwrap().remove(&printer);
        if let Some(old) = links.remove(&printer) {
            old.stop(printer).await;
        }
        let found = match saved(app, printer).await {
            Ok(found) => found,
            Err(failure) => {
                eprintln!("rollcall: printer {printer}: could not read it: {failure:?}");
                None
            }
        };
        let Some(found) = found else {
            return;
        };
        let link = Link::start(app, printer, found);
        self.shown.lock().unwrap().insert(printer, link.seen());
        links.insert(printer, link);
    }

    /// Stop every link.
    pub async fn stop(&self) {
        let Some(links) = self.links.lock().await.take() else {
            return;
        };
        self.shown.lock().unwrap().clear();
        let mut stopping = JoinSet::new();
        for (printer, link) in links {
            stopping.spawn(link.stop(printer));
        }
        stopping.join_all().await;
    }

    /// The state of the printer's link. None: it has none.
    pub fn status(&self, printer: i64) -> Option<LinkStatus> {
        let seen = self.shown.lock().unwrap().get(&printer).cloned();
        seen.map(|seen| seen.status())
    }

    /// The printer's job as its link last heard it.
    pub fn job(&self, printer: i64) -> Option<Job> {
        let seen = self.shown.lock().unwrap().get(&printer).cloned();
        seen.and_then(|seen| seen.job())
    }
}

async fn saved(app: &App, printer: i64) -> Result<Option<Printer>, Failure> {
    let key = SettingsKey::of(&app.settings)?;
    let mut database = app.database.connections().acquire().await?;
    usable(&mut database, &key, printer).await
}
