//! What a scanner is told, which drives its screen.

use serde::Serialize;
use serde_json::{Value, json};
use sqlx::SqliteConnection;
use uuid::Uuid;

use crate::answers::Failure;
use crate::decoder::TagRecord;
use crate::events::replay::{Projection, State};
use crate::products::names::default_name;
use crate::times::{Given, Time};

/// What the screen says and which sound it makes.
#[derive(Clone, Copy, Debug, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Feedback {
    Ok,
    /// The spool was never received, so it was received too.
    OkCreated,
    AlreadyInState,
    /// Somebody should look at it.
    Flagged,
    Unreadable,
}

/// What a button does.
#[derive(Clone, Copy, Debug, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Button {
    Received,
    Opened,
    Empty,
    Info,
    Cancel,
}

/// The answer to a scan. It is also stored with the event, for when the same scan comes again.
#[derive(Serialize)]
pub struct Answer {
    pub feedback: Feedback,
    pub event_id: Option<Uuid>,
    state: &'static str,
    product: Option<ShownProduct>,
    spool: Option<ShownSpool>,
    /// The left, middle and right button. None: there is nothing on it.
    actions: [Option<Button>; 3],
    suggested: Option<Button>,
    /// The spool was added by hand, and this tag will be linked to it.
    pub placeholder: bool,
    /// The scan took the spool off its product's on order.
    pub on_order: Option<OnOrder>,
}

#[derive(Serialize)]
pub struct OnOrder {
    pub still_on_order: i64,
}

impl Answer {
    pub fn unreadable() -> Self {
        Self {
            feedback: Feedback::Unreadable,
            event_id: None,
            state: "unknown",
            product: None,
            spool: None,
            actions: [None; 3],
            suggested: None,
            placeholder: false,
            on_order: None,
        }
    }

    pub fn of(feedback: Feedback, product: ShownProduct, spool: Option<ShownSpool>) -> Self {
        let state = spool.as_ref().and_then(|spool| spool.known_state);
        let (actions, suggested) = buttons(state);
        Self {
            feedback,
            event_id: None,
            state: name(state),
            product: Some(product),
            spool,
            actions,
            suggested: Some(suggested),
            placeholder: false,
            on_order: None,
        }
    }

    /// For a phone that may not record anything: only what is known about the spool.
    pub fn view_only(mut self) -> Self {
        let info = self.spool.as_ref().map(|_| Button::Info);
        self.actions = [info, None, Some(Button::Cancel)];
        self.suggested = None;
        self
    }
}

/// The buttons for a spool in this state, and the one that is likely wanted.
fn buttons(state: Option<State>) -> ([Option<Button>; 3], Button) {
    use Button::{Cancel, Empty, Info, Opened, Received};
    match state {
        None => ([Some(Received), Some(Opened), Some(Empty)], Received),
        Some(State::Sealed) => ([Some(Opened), Some(Empty), Some(Cancel)], Opened),
        Some(State::Open) => ([Some(Empty), Some(Info), Some(Cancel)], Empty),
        Some(State::Empty) => ([Some(Info), None, Some(Cancel)], Info),
    }
}

fn name(state: Option<State>) -> &'static str {
    match state {
        None => "unknown",
        Some(State::Sealed) => "sealed",
        Some(State::Open) => "open",
        Some(State::Empty) => "empty",
    }
}

#[derive(Serialize)]
pub struct ShownProduct {
    /// None: there is no such product yet.
    id: Option<i64>,
    display_name: String,
    filament_type: String,
    color_rgba: String,
    material_id: Option<String>,
    variant_id: Option<String>,
    default_price_minor: Option<i64>,
}

impl ShownProduct {
    pub async fn read(database: &mut SqliteConnection, id: i64) -> Result<Self, Failure> {
        let product = sqlx::query_as!(
            Self,
            r#"SELECT id AS "id?", display_name, filament_type, color_rgba, material_id,
                      variant_id, default_price_minor
               FROM product WHERE id = ?"#,
            id
        )
        .fetch_one(database)
        .await?;
        Ok(product)
    }

    /// The product that recording something on this tag would make.
    pub fn to_be_made(tag: &TagRecord) -> Self {
        Self {
            id: None,
            display_name: name_of_tag(tag),
            filament_type: tag.filament_type.clone(),
            color_rgba: tag.color_rgba.clone(),
            material_id: Some(tag.material_id.clone()),
            variant_id: Some(tag.variant_id.clone()),
            default_price_minor: None,
        }
    }
}

/// What a product is called that this tag makes.
pub fn name_of_tag(tag: &TagRecord) -> String {
    let filament = if tag.detailed_filament_type.is_empty() {
        &tag.filament_type
    } else {
        &tag.detailed_filament_type
    };
    default_name(filament, &tag.color_rgba)
}

#[derive(Serialize)]
pub struct ShownSpool {
    id: i64,
    state: &'static str,
    received_at: Option<Given>,
    opened_at: Option<Given>,
    emptied_at: Option<Given>,
    remaining_pct: Option<i64>,
    #[serde(skip)]
    known_state: Option<State>,
}

impl ShownSpool {
    /// A spool that an event was just recorded or undone on.
    pub async fn read(
        database: &mut SqliteConnection,
        id: i64,
        projection: &Projection,
    ) -> Result<Self, Failure> {
        let remaining_pct = sqlx::query_scalar!("SELECT remaining_pct FROM spool WHERE id = ?", id)
            .fetch_one(database)
            .await?;
        Ok(Self {
            id,
            state: name(projection.state),
            received_at: projection.received_at,
            opened_at: projection.opened_at,
            emptied_at: projection.emptied_at,
            remaining_pct,
            known_state: projection.state,
        })
    }

    pub async fn read_stored(database: &mut SqliteConnection, id: i64) -> Result<Self, Failure> {
        let stored = sqlx::query!(
            r#"SELECT state AS "state: State", received_at AS "received_at: Time",
                      opened_at AS "opened_at: Time", emptied_at AS "emptied_at: Time"
               FROM spool WHERE id = ?"#,
            id
        )
        .fetch_one(&mut *database)
        .await?;
        let projection = Projection {
            state: stored.state,
            received_at: stored.received_at.map(Given::from),
            opened_at: stored.opened_at.map(Given::from),
            emptied_at: stored.emptied_at.map(Given::from),
        };
        Self::read(database, id, &projection).await
    }
}

/// The answer that was stored with an event, for the same scan sent again. One stored by an
/// earlier version may not have the newer fields.
pub fn again(stored: &str) -> Result<Value, Failure> {
    let broken = |error| Failure::broken("a stored answer", error);
    let mut answer: Value = serde_json::from_str(stored).map_err(broken)?;
    add_missing(&mut answer, "event_id", Value::Null);
    add_missing(&mut answer, "product", Value::Null);
    add_missing(&mut answer, "spool", Value::Null);
    add_missing(&mut answer, "placeholder", json!(false));
    add_missing(&mut answer, "on_order", Value::Null);
    add_missing(&mut answer["product"], "default_price_minor", Value::Null);
    Ok(answer)
}

fn add_missing(value: &mut Value, name: &str, default: Value) {
    if let Some(fields) = value.as_object_mut() {
        fields.entry(name).or_insert(default);
    }
}
