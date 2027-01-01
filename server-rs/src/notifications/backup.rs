//! Last night's backup failed (`nightly_backups.rs`). Admins are told.

use super::Notification;
use crate::accounts::notifications::Kind;

/// `why` is one line, without a full stop.
pub fn backup_failed(why: &str) -> Notification {
    Notification {
        kind: Kind::BackupFailed,
        subject: "Backup failed".to_owned(),
        sentence: format!("Last night's backup failed: {why}."),
        path: "/settings".to_owned(),
        link_text: "Open Settings",
        details: Vec::new(),
        photos: Vec::new(),
        phone_photo: None,
        actor: None,
        requester: None,
    }
}
