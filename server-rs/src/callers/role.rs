//! What a user or a machine token may do.

use serde::{Deserialize, Serialize};

use crate::fields::Choice;

/// Each may do what those before it may, and more.
#[derive(Clone, Copy, Debug, Deserialize, PartialEq, PartialOrd, Serialize, sqlx::Type)]
#[serde(rename_all = "lowercase")]
#[sqlx(rename_all = "lowercase")]
pub enum Role {
    Viewer,
    Editor,
    Admin,
}

impl Role {
    pub fn allows(self, needed: Self) -> bool {
        self >= needed
    }

    pub fn name(self) -> &'static str {
        match self {
            Self::Viewer => "viewer",
            Self::Editor => "editor",
            Self::Admin => "admin",
        }
    }
}

impl Choice for Role {
    const NAMES: &'static str = "'viewer', 'editor' or 'admin'";
}
