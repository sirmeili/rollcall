//! Syncing the catalog: replacing the stored copies of the two files with the newest ones, and
//! working out again which product is which color.
//!
//! The files are synced one after the other, and if one can't be, its copy stays and the other is
//! synced all the same. Why it failed is only shown on the Settings page.
//!
//! Only one sync runs at a time, whoever starts it. A download can take minutes, so nothing is
//! locked in the database until a file is read; then it is replaced in one short transaction. The
//! links are in another, after both files.

use std::sync::Arc;

use axum::Json;
use axum::extract::State;
use axum::http::StatusCode;
use reqwest::Client;
use serde::Serialize;
use tokio::sync::{Mutex, OwnedMutexGuard};

use super::color_codes::{ColorCode, read_color_codes};
use super::download::{Answer, Place, client, download};
use super::export::{Export, read_export};
use super::store::{
    Attempt, Outcome, Source, last_attempt, last_success, record, replace_codes, replace_colors,
};
use crate::answers::Failure;
use crate::app::App;
use crate::callers::Admin;
use crate::clock::Clock;
use crate::database::Database;
use crate::products::{links, names};
use crate::settings::Settings;
use crate::stock::Change;
use crate::times::Time;

/// The export is about 3.5 MB today, and the list 250 KB.
const MOST_OF_OFDB: usize = 64 * 1024 * 1024;
const MOST_OF_BAMBUSTUDIO: usize = 16 * 1024 * 1024;

pub struct CatalogSync {
    pub(super) database: Database,
    pub(super) settings: Arc<Settings>,
    pub(super) clock: Arc<dyn Clock>,
    client: Client,
    /// Held while a sync runs.
    running: Arc<Mutex<()>>,
}

#[derive(Serialize)]
pub struct Status {
    /// How many are in the catalog.
    colors: i64,
    ofdb: SourceStatus,
    bambustudio: SourceStatus,
}

#[derive(Serialize)]
struct SourceStatus {
    last_success_at: Option<Time>,
    last_attempt_at: Option<Time>,
    last_result: Option<Outcome>,
    /// Why the last attempt failed.
    last_reason: Option<String>,
    /// Only OFDB's has one.
    dataset_version: Option<String>,
}

/// A file that was downloaded and read.
enum File {
    Colors(Box<Export>),
    Codes(Vec<ColorCode>),
}

pub async fn get_sync_status(_: Admin, State(app): State<App>) -> Result<Json<Status>, Failure> {
    app.catalog.status().await.map(Json)
}

/// Sync now. If a file can't be synced, the status says so.
pub async fn refresh_now(_: Admin, State(app): State<App>) -> Result<Json<Status>, Failure> {
    app.catalog.sync().await?;
    app.catalog.status().await.map(Json)
}

impl CatalogSync {
    pub fn new(
        database: Database,
        settings: Arc<Settings>,
        clock: Arc<dyn Clock>,
    ) -> Result<Arc<Self>, String> {
        Ok(Arc::new(Self {
            database,
            settings,
            clock,
            client: client()?,
            running: Arc::default(),
        }))
    }

    /// Sync both files, or refuse if a sync is running. It goes on if the one who asked for it
    /// doesn't wait.
    pub async fn sync(self: &Arc<Self>) -> Result<(), Failure> {
        let Ok(running) = self.running.clone().try_lock_owned() else {
            let why = "A catalog sync is already running";
            return Err(Failure::Refused(StatusCode::CONFLICT, why));
        };
        tokio::spawn(self.clone().run(running))
            .await
            .map_err(|error| Failure::broken("the catalog sync", error))?
    }

    async fn run(self: Arc<Self>, _running: OwnedMutexGuard<()>) -> Result<(), Failure> {
        let mut database = self.database.connections().acquire().await?;
        let linked_before = links::linked(&mut database).await?;
        drop(database);
        for source in Source::ALL {
            self.sync_file(source).await?;
        }
        let before: Vec<i64> = linked_before.iter().map(|product| product.id).collect();
        if let Err(failure) = self.link_again(&before).await {
            eprintln!("rollcall: the catalog's links could not be updated: {failure:?}");
        }
        Ok(())
    }

    /// Whether one of the files was never synced, so that the catalog isn't whole.
    pub async fn is_missing_a_file(&self) -> Result<bool, Failure> {
        let mut database = self.database.connections().acquire().await?;
        for source in Source::ALL {
            if last_success(&mut database, source).await?.is_none() {
                return Ok(true);
            }
        }
        Ok(false)
    }

    async fn status(&self) -> Result<Status, Failure> {
        let mut database = self.database.connections().begin().await?;
        let mut of = async |source| {
            let last = last_attempt(&mut database, source).await?;
            let success = last_success(&mut database, source).await?;
            Ok::<_, Failure>(SourceStatus {
                last_success_at: success.as_ref().map(|success| success.finished),
                last_attempt_at: last.as_ref().map(|last| last.finished),
                last_result: last.as_ref().map(|last| last.outcome),
                last_reason: last.and_then(|last| last.reason),
                dataset_version: success.and_then(|success| success.dataset_version),
            })
        };
        let (ofdb, bambustudio) = (of(Source::Ofdb).await?, of(Source::Bambustudio).await?);
        let colors = sqlx::query_scalar!("SELECT count(*) FROM catalog_variant")
            .fetch_one(&mut *database)
            .await?;
        Ok(Status {
            colors,
            ofdb,
            bambustudio,
        })
    }

    pub(super) fn now(&self) -> Time {
        Time::of(self.clock.now())
    }

    /// Sync one of the files, and record how that went.
    async fn sync_file(&self, source: Source) -> Result<(), Failure> {
        let started = self.now();
        let mut database = self.database.connections().acquire().await?;
        let previous = last_success(&mut database, source).await?;
        // Nothing waits for the download but this.
        drop(database);
        if let Err(reason) = self.replace(source, started, previous).await {
            eprintln!(
                "rollcall: the catalog sync of {} failed: {reason}",
                source.name()
            );
            let failed = Attempt {
                started,
                finished: self.now(),
                outcome: Outcome::Failed,
                reason: Some(reason),
                dataset_version: None,
                version: Default::default(),
            };
            let mut database = self.database.connections().acquire().await?;
            record(&mut database, source, &failed).await?;
        }
        Ok(())
    }

    /// Download a file and replace its copy, if it is a new one. What went wrong is a sentence for
    /// the Settings page.
    async fn replace(
        &self,
        source: Source,
        started: Time,
        previous: Option<Attempt>,
    ) -> Result<(), String> {
        let place = self.place(source);
        let version = previous.as_ref().map(|previous| &previous.version);
        let answer = download(&self.client, &place, version).await?;
        let (file, outcome, dataset_version, version) = match (answer, previous) {
            (Answer::File(body, version), _) => {
                let file = read(source, body).await?;
                let dataset_version = match &file {
                    File::Colors(export) => Some(export.version.clone()),
                    File::Codes(_) => None,
                };
                let version = version.kept();
                (Some(file), Outcome::Updated, dataset_version, version)
            }
            (Answer::NotModified(version), Some(previous)) => {
                let version = version.kept().or(previous.version);
                let same = previous.dataset_version;
                (None, Outcome::NotModified, same, version)
            }
            // Without a copy, `download` gives no such answer.
            (Answer::NotModified(_), None) => return Err("nothing was downloaded".to_owned()),
        };
        let attempt = Attempt {
            started,
            finished: self.now(),
            outcome,
            reason: None,
            dataset_version,
            version,
        };
        self.store(source, file.as_ref(), &attempt)
            .await
            .map_err(|error| {
                let what = source.name();
                eprintln!("rollcall: the catalog's copy of {what}: {error}");
                format!("could not store the {what} copy")
            })
    }

    /// Replace the copy and record the attempt, or neither.
    async fn store(
        &self,
        source: Source,
        file: Option<&File>,
        attempt: &Attempt,
    ) -> Result<(), sqlx::Error> {
        let mut database = self.database.write().await?;
        match file {
            Some(File::Colors(export)) => replace_colors(&mut database, export).await?,
            Some(File::Codes(codes)) => replace_codes(&mut database, codes).await?,
            None => {}
        }
        record(&mut database, source, attempt).await?;
        database.commit().await
    }

    fn place(&self, source: Source) -> Place<'_> {
        match source {
            Source::Ofdb => Place {
                url: &self.settings.ofdb_url,
                server: "OFDB",
                most_bytes: MOST_OF_OFDB,
            },
            Source::Bambustudio => Place {
                url: &self.settings.bambustudio_url,
                server: "GitHub",
                most_bytes: MOST_OF_BAMBUSTUDIO,
            },
        }
    }

    /// Work out every link again, also if no file was replaced. A product that wasn't linked
    /// `before` gets its color's name, if nobody has named it.
    async fn link_again(&self, before: &[i64]) -> Result<(), Failure> {
        let mut change = Change::start_at(&self.database, self.now()).await?;
        links::link_all_again(&mut change).await?;
        for product in links::linked(&mut change).await? {
            if !before.contains(&product.id) {
                let (id, was) = (product.id, &product.color_rgba);
                names::name_after(&mut change, id, was, &product.color).await?;
            }
        }
        change.commit().await
    }
}

/// Reading a large file keeps a processor busy for a while, so it isn't done where the requests
/// are answered.
async fn read(source: Source, body: Vec<u8>) -> Result<File, String> {
    let read = move || match source {
        Source::Ofdb => read_export(&body).map(|export| File::Colors(Box::new(export))),
        Source::Bambustudio => read_color_codes(&body).map(File::Codes),
    };
    tokio::task::spawn_blocking(read)
        .await
        .unwrap_or_else(|error| {
            eprintln!("rollcall: reading the catalog's {}: {error}", source.name());
            Err("the file could not be read".to_owned())
        })
}
