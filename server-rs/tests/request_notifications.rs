//! Who is told about print requests, by email and on their phones, and what they are told.

mod support;

use std::fs;
use std::time::Duration;

use insta::assert_snapshot;
use reqwest::Method;
use serde_json::{Value, json};
use support::fake_mail::{Email, FakeMail};
use support::fake_push::FakePush;
use support::phones::WebPushPhone;
use support::pictures::{Picture, add, jpeg, jpeg_of, png, remove, uploaded};
use support::requests::{
    APPROVED, CANCELLED, DONE, Desk, FAILED, PICKED_UP, PRINTING, QUEUED, REJECTED, SUBMITTED,
    WAITING,
};
use support::server::Server;
use support::shelf::done;
use support::waiting::wait_until;

const PUBLIC_URL: (&str, &str) = ("PUBLIC_URL", "https://rollcall.example.com");

async fn with_mail(mail: &FakeMail) -> Desk {
    let settings = [&mail.settings()[..], &[PUBLIC_URL]].concat();
    let desk = Desk::on(Server::start_with(&settings)).await;
    // Nobody but rita is told of anything yet.
    desk.sql(
        "UPDATE user SET email = username || '@example.com';
         INSERT INTO notification_choice (user_id, kind, channel, \"on\")
         SELECT id, 'new_request', 'email', 0 FROM user",
    )
    .await;
    desk
}

/// The newest email, once there are so many.
async fn newest(mail: &FakeMail, count: usize) -> Email {
    wait_until("an email", || mail.emails().len() >= count).await;
    let emails = mail.emails();
    assert_eq!(emails.len(), count);
    emails.into_iter().next_back().unwrap()
}

fn whole(email: &Email) -> String {
    format!(
        "to {}\n{}\n---\n{}---\n{}\n\n",
        email.to.join(", "),
        email.subject(),
        email.text().replace('\r', ""),
        email.html().replace('\r', "")
    )
}

/// Long enough for an email that shouldn't be sent.
async fn a_moment() {
    tokio::time::sleep(Duration::from_millis(500)).await;
}

// --- A new request -----------------------------------------------------------------------------

/// Admins, and Editors who chose it. Nobody is told of their own request.
#[tokio::test]
async fn a_new_request_is_told_to_those_who_decide() {
    let mail = FakeMail::start();
    let desk = with_mail(&mail).await;
    desk.sql(
        "DELETE FROM notification_choice;
         INSERT INTO notification_choice (user_id, kind, channel, \"on\") VALUES
             (1, 'new_request', 'email', 1), (4, 'new_request', 'email', 1);
         UPDATE user SET requester = 1 WHERE username = 'admin'",
    )
    .await;

    desk.submitted(json!({
        "title": "A <b>\"big\"</b>\n lamp & more", "priority": "urgent",
        "needed_by": "2199-12-04",
    }))
    .await;
    mail.wait_for::<2>().await;
    // To the Editor alone.
    desk.submitted_by(&desk.admin, json!({"priority": "no_rush"}))
        .await;
    mail.wait_for::<3>().await;
    a_moment().await;

    let mut emails = mail.emails();
    assert_eq!(emails.len(), 3);
    emails[..2].sort_by_key(|email| email.to.clone());
    let said: String = emails.iter().map(whole).collect();
    assert_snapshot!(said);
}

/// A request that isn't saved is told to nobody, and neither is an edit.
#[tokio::test]
async fn only_a_new_request_is_told() {
    let mail = FakeMail::start();
    let desk = with_mail(&mail).await;
    desk.sql("DELETE FROM notification_choice").await;
    let body = support::requests::request(json!({"title": ""}));
    let answer = desk.ask(&desk.rita, Method::POST, "", &body).await;
    assert_eq!(answer.status, 422);
    desk.submitted(json!({})).await;
    let body = support::requests::request(json!({"title": "Other"}));
    done(desk.ask(&desk.rita, Method::PATCH, "/1", &body).await);
    let body = json!({"priority": "urgent"});
    done(
        desk.ask(&desk.editor, Method::POST, "/1/priority", &body)
            .await,
    );
    a_moment().await;

    assert_eq!(newest(&mail, 1).await.to, ["admin@example.com"]);
}

// --- What became of it -------------------------------------------------------------------------

/// Every move that is told to the requester, with a note, and those that aren't.
#[tokio::test]
async fn a_requester_is_told_what_became_of_their_request() {
    let mail = FakeMail::start();
    let desk = with_mail(&mail).await;
    let id = desk
        .submitted(json!({"title": "Tom & Jerry's\n\tlamp"}))
        .await;
    let mut said = String::new();
    let mut told = 0;
    for (from, to, grams, note, is_told) in [
        (SUBMITTED, APPROVED, Some(100), "", true),
        (SUBMITTED, APPROVED, Some(5000), "Soon,\nI hope", true),
        (SUBMITTED, REJECTED, None, "Too <big>", true),
        (APPROVED, QUEUED, None, "", false),
        (APPROVED, WAITING, None, "", true),
        (WAITING, QUEUED, None, "", false),
        (QUEUED, PRINTING, None, "", true),
        (PRINTING, DONE, None, "On the shelf", true),
        (PRINTING, FAILED, None, "", true),
        (FAILED, QUEUED, Some(100), "", false),
        (DONE, PICKED_UP, None, "", false),
        (QUEUED, CANCELLED, None, "No time", true),
    ] {
        desk.put_in(id, from).await;
        let mut body = json!({ "note": note });
        if let Some(grams) = grams {
            body["grams"] = desk.grams(id, &[grams]).await;
        }
        desk.moved(id, from, to, body).await;
        said += &format!("# {from} -> {to}\n");
        if is_told {
            told += 1;
            said += &whole(&newest(&mail, told).await);
        }
    }
    a_moment().await;
    assert_eq!(mail.emails().len(), told);
    assert_snapshot!(said);
}

/// Not for what they did themselves. Someone who isn't a Requester any more is told; someone who
/// turned it off isn't.
#[tokio::test]
async fn only_the_requester_is_told() {
    let mail = FakeMail::start();
    let desk = with_mail(&mail).await;
    let reject = json!({"note": "No"});
    let first = desk.submitted(json!({"title": "First"})).await;
    let second = desk.submitted(json!({"title": "Second"})).await;
    let third = desk.submitted(json!({"title": "Third"})).await;
    let own = desk.submitted_by(&desk.sam, json!({"title": "Own"})).await;
    desk.sql(
        "UPDATE user SET requester = 0 WHERE username = 'rita';
         UPDATE user SET role = 'admin' WHERE username = 'sam'",
    )
    .await;

    desk.moved(first, SUBMITTED, REJECTED, reject.clone()).await;
    assert_eq!(newest(&mail, 1).await.to, ["rita@example.com"]);
    // Sam's own, and what rita takes back herself.
    let answer = desk.moving(&desk.sam, own, SUBMITTED, REJECTED, reject.clone());
    done(answer.await);
    let answer = desk.moving(&desk.rita, second, SUBMITTED, CANCELLED, json!({}));
    done(answer.await);
    desk.sql(
        "INSERT INTO notification_choice (user_id, kind, channel, \"on\")
         VALUES (3, 'request_update', 'email', 0)",
    )
    .await;
    desk.moved(third, SUBMITTED, REJECTED, reject).await;
    a_moment().await;

    assert_eq!(mail.emails().len(), 1);
}

/// A token acts for no user, so an Admin who asked is told what theirs did.
#[tokio::test]
async fn what_a_token_does_is_told_too() {
    let mail = FakeMail::start();
    let desk = with_mail(&mail).await;
    let id = desk.submitted(json!({})).await;
    let token = desk.shelf.server.machine_token("admin").await;
    let body = json!({"from_status": SUBMITTED, "to_status": REJECTED, "note": "No"});

    done(
        desk.ask_with_token(&token, Method::POST, &format!("/{id}/moves"), &body)
            .await,
    );

    assert_eq!(
        newest(&mail, 1).await.subject(),
        "Your print request was rejected: Lamp"
    );
}

/// A job count that is reached makes it Done, which nobody did: also the one who set it is told.
#[tokio::test]
async fn an_automatic_move_to_done_is_told() {
    let mail = FakeMail::start();
    let desk = with_mail(&mail).await;
    desk.sql("UPDATE user SET requester = 1 WHERE username = 'editor'")
        .await;
    let id = desk.submitted_by(&desk.editor, json!({})).await;
    desk.put_in(id, PRINTING).await;
    desk.sql(
        "INSERT INTO print_job (id, printer_name, task_id, started_at, result)
         VALUES (1, 'P1S', 't', '2026-11-05 08:00:00.000000', 'finished');
         INSERT INTO request_print_job (print_job_id, request_id, attempt) VALUES (1, 1, 1);
         UPDATE print_request SET job_count = 5",
    )
    .await;

    let body = json!({"from_status": PRINTING, "job_count": 1});
    done(
        desk.ask(&desk.editor, Method::PUT, "/1/job-count", &body)
            .await,
    );

    let email = newest(&mail, 1).await;
    assert_eq!(email.to, ["editor@example.com"]);
    assert_eq!(email.subject(), "Your print is done: Lamp");
}

/// Holds changed by hand, the priority and marks are nobody's news.
#[tokio::test]
async fn what_happens_to_the_filament_is_not_told() {
    let mail = FakeMail::start();
    let desk = with_mail(&mail).await;
    let id = desk.submitted(json!({})).await;
    desk.approved(id, &[1400]).await;
    newest(&mail, 1).await;

    let body = json!({"from_status": WAITING, "grams": 100});
    let seen = done(
        desk.ask(&desk.admin, Method::PUT, "/1/choices/1/grams", &body)
            .await,
    );
    assert_eq!(seen["status"], QUEUED);
    let body = json!({"from_status": QUEUED, "printer_id": 1});
    done(
        desk.ask(&desk.admin, Method::POST, "/1/next-to-print", &body)
            .await,
    );
    a_moment().await;

    assert_eq!(mail.emails().len(), 1);
}

// --- Photos ------------------------------------------------------------------------------------

/// The photos are in the email itself. One whose file has gone is left out.
#[tokio::test]
async fn the_email_about_a_finished_print_shows_its_photos() {
    let mail = FakeMail::start();
    let desk = with_mail(&mail).await;
    let id = desk.submitted(json!({})).await;
    desk.put_in(id, PRINTING).await;
    let photos = upload_photos(&desk).await;
    let body = json!({ "photo_ids": photos });

    desk.moved(id, PRINTING, DONE, body).await;

    let email = newest(&mail, 1).await;
    let message = email.message();
    let images: Vec<_> = message.attachments().collect();
    let mut said = whole(&email);
    for (number, image) in images.iter().enumerate() {
        let id = image.content_id().unwrap();
        assert!(said.contains(&format!("cid:{id}\"")), "{said}");
        said = said.replace(id, &format!("<id {number}>"));
        assert!(image.is_content_type("image", "jpeg") && image.is_inline());
        said += &format!(
            "<id {number}>: {}\n",
            String::from_utf8_lossy(&image.decoded())
        );
    }
    assert_snapshot!(said);
}

/// Three photos that `admin` uploaded. The second's email copy has gone from the disk.
async fn upload_photos(desk: &Desk) -> Vec<Value> {
    let files = desk
        .shelf
        .server
        .program
        .folder
        .path()
        .join("request-files");
    fs::create_dir_all(&files).unwrap();
    let mut ids = Vec::new();
    for number in 1..=3 {
        let id = format!("{number}1111111-1111-4111-8111-111111111111");
        let stored = id.replace('-', "");
        desk.sql(format!(
            "INSERT INTO request_photo (id, stored_name, email_stored_name, uploaded_by,
                                        uploaded_at, file_name)
             VALUES ('{stored}', 'full-{number}', 'email-{number}.jpg', 2,
                     '2026-11-01 08:00:00.000000', 'photo.jpg')"
        ))
        .await;
        if number != 2 {
            fs::write(
                files.join(format!("email-{number}.jpg")),
                format!("photo {number}"),
            )
            .unwrap();
        }
        ids.push(json!(id));
    }
    ids
}

/// One email for all that were added together, each in its small copy. The requester is told, also
/// when they have it already and are no Requester any more.
#[tokio::test]
async fn a_new_photo_is_told_with_the_photo() {
    let mail = FakeMail::start();
    let desk = with_mail(&mail).await;
    let id = desk
        .submitted(json!({"title": "Tom & Jerry's\n\tlamp"}))
        .await;
    desk.put_in(id, DONE).await;
    let large = uploaded(&desk, &desk.admin, "large.jpg", jpeg_of(25, 1)).await;
    let small = uploaded(&desk, &desk.admin, "small.png", png(6)).await;

    done(add(&desk, &desk.admin, id, &[&large, &small]).await);

    let email = newest(&mail, 1).await;
    let message = email.message();
    let mut said = whole(&email);
    let mut sizes = Vec::new();
    for (number, image) in message.attachments().enumerate() {
        said = said.replace(image.content_id().unwrap(), &format!("<id {number}>"));
        assert!(image.is_content_type("image", "jpeg") && image.is_inline());
        sizes.push(Picture::read(&image.decoded()).size);
    }
    assert_eq!(sizes, [(1024, 683), (32, 48)]);
    assert_snapshot!(said);

    desk.put_in(id, PICKED_UP).await;
    desk.sql("UPDATE user SET requester = 0 WHERE username = 'rita'")
        .await;
    let later = uploaded(&desk, &desk.editor, "later.jpg", jpeg(1)).await;
    done(add(&desk, &desk.editor, id, &[&later]).await);
    assert_eq!(newest(&mail, 2).await.to, ["rita@example.com"]);
}

/// Not of one's own photo, nor of one that is removed or whose file has gone. It is a choice of
/// its own, apart from the news about moves.
#[tokio::test]
async fn not_every_new_photo_is_told() {
    let mail = FakeMail::start();
    let desk = with_mail(&mail).await;
    desk.sql(
        "INSERT INTO notification_choice (user_id, kind, channel, \"on\") VALUES
             (3, 'request_update', 'email', 0), (4, 'new_photo', 'email', 0);
         UPDATE user SET requester = 1 WHERE username = 'admin'",
    )
    .await;
    let hers = desk.submitted(json!({"title": "Hers"})).await;
    let his = desk.submitted_by(&desk.sam, json!({"title": "His"})).await;
    let own = desk
        .submitted_by(&desk.admin, json!({"title": "Own"}))
        .await;
    for id in [his, own, hers] {
        desk.put_in(id, DONE).await;
        let photo = uploaded(&desk, &desk.admin, "a.jpg", jpeg(1)).await;
        done(add(&desk, &desk.admin, id, &[&photo]).await);
        done(remove(&desk, &desk.admin, id, &photo).await);
    }
    let photo = uploaded(&desk, &desk.admin, "a.jpg", jpeg(1)).await;
    let folder = desk.shelf.server.program.folder.path();
    fs::remove_dir_all(folder.join("request-files")).unwrap();
    done(add(&desk, &desk.admin, hers, &[&photo]).await);
    a_moment().await;

    let subject = newest(&mail, 1).await.subject();
    assert_eq!(subject, "New photo of your print: Hers");
}

// --- Phones ------------------------------------------------------------------------------------

/// The same news, with the first photo.
#[tokio::test]
async fn phones_are_told_the_same() {
    let push = FakePush::start();
    let desk = Desk::on(Server::start_with(&push.settings())).await;
    let server = &desk.shelf.server;
    let (hers, his) = (
        WebPushPhone::new("rita-phone", &push),
        WebPushPhone::new("admin-phone", &push),
    );
    hers.register(server, "rita").await;
    his.register(server, "admin").await;
    let photos = upload_photos(&desk).await;
    let mut said = String::new();
    let mut hear = async |phone: &WebPushPhone, count: usize| {
        wait_until("a message", || push.messages().len() >= count).await;
        let messages = push.messages();
        assert_eq!(messages.len(), count);
        said += &format!("{}: {}\n", phone.id, phone.decrypt(&messages[count - 1]));
    };

    let id = desk
        .submitted(json!({"title": "Lamp", "priority": "urgent"}))
        .await;
    hear(&his, 1).await;
    let grams = desk.grams(id, &[100]).await;
    let by_editor = json!({"note": "Nice", "grams": grams});
    desk.moved(id, SUBMITTED, APPROVED, by_editor).await;
    hear(&hers, 2).await;
    desk.moved(id, QUEUED, PRINTING, json!({})).await;
    hear(&hers, 3).await;
    // The second photo's file has gone, but it is the first that is named.
    let body = json!({"photo_ids": [photos[1], photos[0]]});
    desk.moved(id, PRINTING, DONE, body).await;
    hear(&hers, 4).await;

    // The first of those added later, too.
    let later = uploaded(&desk, &desk.admin, "a.jpg", jpeg(1)).await;
    let last = uploaded(&desk, &desk.admin, "b.jpg", jpeg(1)).await;
    done(add(&desk, &desk.admin, id, &[&later, &last]).await);
    let messages = {
        wait_until("a message", || push.messages().len() >= 5).await;
        push.messages()
    };
    let new_photo = hers.decrypt(&messages[4]);
    assert_eq!(
        new_photo,
        json!({
            "kind": "new_photo", "title": "New photo of your print: Lamp",
            "text": "A new photo of your print \"Lamp\" was added.",
            "path": format!("/requests/{id}"),
            "photo": format!("/api/v1/requests/{id}/photos/{later}"),
        })
    );

    assert_snapshot!(said);
}
