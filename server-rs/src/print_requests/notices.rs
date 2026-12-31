//! What people are told about requests: Editors and Admins of a new one, and the requester of most
//! moves of theirs, and of photos that are added later. Who of them is told, and how, is up to
//! `notifications/`.

use jiff::civil::Date;
use uuid::Uuid;

use super::files;
use super::photos::Photo;
use super::pipeline::Move;
use super::request::PrintRequest;
use super::status::Status;
use crate::accounts::notifications::Kind;
use crate::app::App;
use crate::notifications::{Notification, send};

pub async fn new_request(app: &App, request: &PrintRequest) {
    let requester = &request.requester;
    let mut details = vec![("Priority", request.priority.label().to_owned())];
    details.extend(needed_by(request).map(|day| ("Needed by", day)));
    let notification = Notification {
        kind: Kind::NewRequest,
        subject: format!(
            "New print request from {requester}: {}",
            on_one_line(&request.title)
        ),
        sentence: format!(
            "{requester} submitted a new print request: \"{}\".",
            request.title
        ),
        path: path_of(request),
        link_text: "Open the request",
        details,
        photos: Vec::new(),
        phone_photo: None,
        actor: Some(request.requester_id),
        requester: None,
    };
    send(app, &notification).await;
}

/// `4 Dec 2026`, as the web app shows a day.
fn needed_by(request: &PrintRequest) -> Option<String> {
    let day: Date = request.needed_by.as_deref()?.parse().ok()?;
    Some(day.strftime("%-d %b %Y").to_string())
}

/// A move that was made.
pub struct Moved {
    pub the_move: Move,
    /// Where an approved request went at once.
    pub then: Option<Status>,
    pub note: String,
    /// The user who made it. None: a token did, or the server by itself.
    pub by: Option<i64>,
    pub photos: Vec<Photo>,
}

impl Moved {
    /// A move that the server made, and that the requester is told of.
    pub fn by_itself(to: Status) -> Self {
        Self {
            the_move: Move {
                to,
                reason_required: false,
                photos: false,
                tells: true,
            },
            then: None,
            note: String::new(),
            by: None,
            photos: Vec::new(),
        }
    }
}

/// Tell the requester, if this is a move that they are told of.
pub async fn moved(app: &App, request: &PrintRequest, moved: &Moved) {
    let to = moved.the_move.to;
    let Some((thing, became)) = wording(to).filter(|_| moved.the_move.tells) else {
        return;
    };
    let then = match moved.then {
        Some(Status::Queued) => " It's queued.",
        Some(_) => " It's waiting on filament.",
        None => "",
    };
    let label = if moved.the_move.reason_required {
        "Reason"
    } else {
        "Note"
    };
    let note = Some(moved.note.clone()).filter(|note| !note.is_empty());
    let title = &request.title;
    let notification = Notification {
        kind: Kind::RequestUpdate,
        subject: format!("Your {thing} {became}: {}", on_one_line(title)),
        sentence: format!("Your {thing} \"{title}\" {became}.{then}"),
        path: path_of(request),
        link_text: "Open the request",
        details: note.map(|note| (label, note)).into_iter().collect(),
        photos: files::read_those_there(app, moved.photos.iter().map(|it| &it.email_name)),
        phone_photo: moved.photos.first().map(|it| photo_path(request, it.id)),
        actor: moved.by,
        requester: Some(request.requester_id),
    };
    send(app, &notification).await;
}

/// Tell the requester of photos that this user added after the print was Done.
pub async fn new_photos(app: &App, request: &PrintRequest, user: i64, photos: &[Photo]) {
    let shown = files::read_those_there(app, photos.iter().map(|it| &it.email_name));
    if shown.is_empty() {
        return;
    }
    let title = &request.title;
    let notification = Notification {
        kind: Kind::NewPhoto,
        subject: format!("New photo of your print: {}", on_one_line(title)),
        sentence: format!("A new photo of your print \"{title}\" was added."),
        path: path_of(request),
        link_text: "Open the request",
        details: Vec::new(),
        photos: shown,
        phone_photo: photos.first().map(|it| photo_path(request, it.id)),
        actor: Some(user),
        requester: Some(request.requester_id),
    };
    send(app, &notification).await;
}

fn wording(status: Status) -> Option<(&'static str, &'static str)> {
    Some(match status {
        Status::Approved => ("print request", "was approved"),
        Status::Rejected => ("print request", "was rejected"),
        Status::WaitingOnFilament => ("print request", "is waiting on filament"),
        Status::Printing => ("print request", "is printing"),
        Status::Done => ("print", "is done"),
        Status::Failed => ("print", "failed"),
        Status::Cancelled => ("print request", "was cancelled"),
        Status::Submitted | Status::Queued | Status::PickedUp => return None,
    })
}

fn path_of(request: &PrintRequest) -> String {
    format!("/requests/{}", request.id)
}

/// Where a phone downloads a photo.
fn photo_path(request: &PrintRequest, photo: Uuid) -> String {
    format!("/api/v1/requests/{}/photos/{photo}", request.id)
}

/// A subject can't have a line break.
fn on_one_line(text: &str) -> String {
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}
