//! Waiting for what the server does in the background.

use std::time::Duration;

use tokio::time::{sleep, timeout};

const TOO_LONG: Duration = Duration::from_secs(10);

/// Wait until `done` says so. `what` is named when it takes too long.
pub async fn wait_until(what: &str, done: impl Fn() -> bool) {
    let waiting = async {
        while !done() {
            sleep(Duration::from_millis(20)).await;
        }
    };
    let result = timeout(TOO_LONG, waiting).await;
    assert!(result.is_ok(), "waited too long for {what}");
}
