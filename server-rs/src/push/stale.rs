//! Dropping the registrations of phones that stopped working: something wasn't delivered since
//! the last success, and that was 30 days ago, or the registration if nothing ever worked. A
//! phone that nothing was sent to is kept. One that is still in use registers again when its
//! app starts.

use std::sync::Arc;
use std::time::Duration;

use crate::clock::Clock;
use crate::database::Database;
use crate::times::Time;

const DAYS: i64 = 30;
const HOUR: Duration = Duration::from_secs(3600);

/// Look at the start, and then every hour. Only this process does, not the Python server.
pub async fn keep_dropping_stale(database: Database, clock: Arc<dyn Clock>) {
    loop {
        if let Err(error) = drop_stale(&database, Time::of(clock.now())).await {
            eprintln!("rollcall: could not drop stale phone endpoints: {error}");
        }
        clock.wait_until(clock.running() + HOUR).await;
    }
}

async fn drop_stale(database: &Database, now: Time) -> Result<(), sqlx::Error> {
    let too_old = now.plus_days(-DAYS).stored();
    sqlx::query!(
        "DELETE FROM push_endpoint
         WHERE failing_since IS NOT NULL AND coalesce(last_success_at, registered_at) <= ?",
        too_old
    )
    .execute(database.connections())
    .await
    .map(|_| ())
}
