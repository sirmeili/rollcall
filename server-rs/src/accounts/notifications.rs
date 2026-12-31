//! What a user wants to be told, and how. notifications/kinds.py has the same rules, for as long
//! as the Python server sends the messages.

use axum::http::StatusCode;
use serde::{Deserialize, Serialize};
use sqlx::SqliteConnection;

use crate::answers::Failure;
use crate::callers::Role;
use crate::fields::{Choice, Fields, choice, flag};

#[derive(Clone, Copy, Debug, Deserialize, PartialEq, Serialize, sqlx::Type)]
#[serde(rename_all = "snake_case")]
#[sqlx(rename_all = "snake_case")]
pub enum Kind {
    NewRequest,
    RequestUpdate,
    NewPhoto,
    LowStock,
    Suggestion,
    NearlyOut,
    AlmostGone,
    BackupFailed,
}

impl Kind {
    pub fn name(self) -> &'static str {
        match self {
            Self::NewRequest => "new_request",
            Self::RequestUpdate => "request_update",
            Self::NewPhoto => "new_photo",
            Self::LowStock => "low_stock",
            Self::Suggestion => "suggestion",
            Self::NearlyOut => "nearly_out",
            Self::AlmostGone => "almost_gone",
            Self::BackupFailed => "backup_failed",
        }
    }
}

impl Choice for Kind {
    const NAMES: &'static str = "'new_request', 'request_update', 'new_photo', 'low_stock', \
         'suggestion', 'nearly_out', 'almost_gone' or 'backup_failed'";
}

#[derive(Clone, Copy, Debug, Deserialize, PartialEq, Serialize, sqlx::Type)]
#[serde(rename_all = "lowercase")]
#[sqlx(rename_all = "lowercase")]
pub enum Channel {
    Email,
    Phone,
}

impl Choice for Channel {
    const NAMES: &'static str = "'email' or 'phone'";
}

/// In the order in which the Account page lists them.
const KINDS: [Kind; 8] = [
    Kind::NewRequest,
    Kind::RequestUpdate,
    Kind::NewPhoto,
    Kind::LowStock,
    Kind::Suggestion,
    Kind::NearlyOut,
    Kind::AlmostGone,
    Kind::BackupFailed,
];

/// What decides which kinds someone may choose.
pub struct Person {
    pub id: i64,
    pub role: Role,
    pub requester: bool,
    pub has_requests: bool,
}

impl Person {
    fn may_choose(&self, kind: Kind) -> bool {
        match kind {
            Kind::LowStock | Kind::NearlyOut | Kind::AlmostGone => true,
            // Someone who is no longer a Requester still hears about their requests (ADR-0017).
            Kind::RequestUpdate | Kind::NewPhoto => self.requester || self.has_requests,
            Kind::NewRequest | Kind::Suggestion => self.role >= Role::Editor,
            Kind::BackupFailed => self.role >= Role::Admin,
        }
    }

    /// Whether they are told of this kind on this channel. `chosen` is what they chose, if they
    /// did.
    pub fn is_told(&self, kind: Kind, channel: Channel, chosen: Option<bool>) -> bool {
        self.may_choose(kind) && chosen.unwrap_or_else(|| self.default(kind, channel))
    }

    /// Whether they are told while they haven't chosen. Setting up a phone is enough to hear of
    /// everything on it.
    fn default(&self, kind: Kind, channel: Channel) -> bool {
        match (channel, kind) {
            (Channel::Phone, _) | (_, Kind::RequestUpdate | Kind::NewPhoto) => true,
            (_, Kind::NewRequest) => self.role >= Role::Admin,
            _ => false,
        }
    }
}

#[derive(Serialize)]
pub struct Setting {
    kind: Kind,
    channel: Channel,
    on: bool,
    /// Whether the user hasn't chosen.
    default: bool,
}

/// Each kind the person may choose, on each channel.
pub async fn settings(
    database: &mut SqliteConnection,
    person: &Person,
) -> Result<Vec<Setting>, sqlx::Error> {
    let chosen = sqlx::query!(
        r#"SELECT kind AS "kind: Kind", channel AS "channel: Channel", "on" AS "on: bool"
           FROM notification_choice WHERE user_id = ?"#,
        person.id
    )
    .fetch_all(database)
    .await?;
    let mut settings = Vec::new();
    for kind in KINDS.into_iter().filter(|kind| person.may_choose(*kind)) {
        for channel in [Channel::Email, Channel::Phone] {
            let choice = chosen
                .iter()
                .find(|choice| choice.kind == kind && choice.channel == channel);
            settings.push(Setting {
                kind,
                channel,
                on: person.is_told(kind, channel, choice.map(|choice| choice.on)),
                default: choice.is_none(),
            });
        }
    }
    Ok(settings)
}

/// What a user chose for one kind on one channel.
pub struct Chosen {
    kind: Kind,
    channel: Channel,
    on: bool,
}

impl Chosen {
    pub fn read(mut fields: Fields) -> Result<Self, Failure> {
        let kind = fields.required("kind", choice);
        let channel = fields.required("channel", choice);
        let on = fields.required("on", flag);
        fields.finish(|| {
            Some(Self {
                kind: kind?,
                channel: channel?,
                on: on?,
            })
        })
    }
}

/// Save the choices, or refuse them all if one isn't the person's to make.
pub async fn choose(
    database: &mut SqliteConnection,
    person: &Person,
    choices: &[Chosen],
) -> Result<(), Failure> {
    if !choices.iter().all(|choice| person.may_choose(choice.kind)) {
        let why = "you can't choose that notification";
        return Err(Failure::Refused(StatusCode::FORBIDDEN, why));
    }
    for choice in choices {
        sqlx::query!(
            r#"INSERT INTO notification_choice (user_id, kind, channel, "on")
               VALUES (?1, ?2, ?3, ?4) ON CONFLICT DO UPDATE SET "on" = ?4"#,
            person.id,
            choice.kind,
            choice.channel,
            choice.on
        )
        .execute(&mut *database)
        .await?;
    }
    Ok(())
}
