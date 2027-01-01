//! Print jobs as the printers leave them in the database, and what people then do with them.
//!
//! ```ignore
//! let desk = queued(2).await;                          // request 1, of two print jobs
//! print_job(&desk, 7, "finished", &[(1, None)]).await; // it printed from spool 1
//! done(link(&desk, 1, QUEUED, 7).await);
//! assert_snapshot!(state(&desk, 1).await);
//! ```

use reqwest::Method;
use serde_json::{Value, json};

use super::answer::{Answer, send};
use super::requests::{Desk, QUEUED};
use super::server::Server;
use super::shelf::done;

pub const PRINT_JOBS: &str = "/api/v1/print-jobs";
/// The result of a job that hasn't ended.
pub const RUNNING: &str = "";

/// Request 1 is Queued, holds 300 g of spool 1 and 101 g of spool 2, and needs so many print jobs.
pub async fn queued(jobs: i64) -> Desk {
    queued_on(Server::start(), jobs).await
}

pub async fn queued_on(server: Server, jobs: i64) -> Desk {
    let desk = Desk::on(server).await;
    let id = desk.submitted(json!({})).await;
    desk.approved(id, &[401]).await;
    set_count(&desk, id, jobs).await;
    desk
}

/// Set how many print jobs a Queued request needs, and so what each takes of its holds.
pub async fn set_count(desk: &Desk, id: i64, jobs: i64) {
    let body = json!({"from_status": QUEUED, "job_count": jobs});
    let path = format!("/{id}/job-count");
    done(desk.ask(&desk.editor, Method::PUT, &path, &body).await);
}

/// A print job that belongs to nothing. It used these spools, one in each slot, with what the AMS
/// measured of each. A later number started later.
pub async fn print_job(desk: &Desk, id: i64, result: &str, spools: &[(i64, Option<i64>)]) {
    let start = format!("2026-11-05 {id:02}:00:00.000000");
    let end = if result == RUNNING {
        "NULL".to_owned()
    } else {
        format!("'2026-11-05 {id:02}:30:00.000000'")
    };
    desk.sql(format!(
        "INSERT INTO print_job (id, printer_id, printer_name, task_id, name, started_at, ended_at,
                                result)
         VALUES ({id}, 1, 'P1S', 'task-{id}', 'Cable clip', '{start}', {end}, nullif('{result}', ''))"
    ))
    .await;
    for (tray, (spool, ams)) in spools.iter().enumerate() {
        let ams = ams.map_or("NULL".to_owned(), |grams| grams.to_string());
        desk.sql(format!(
            "INSERT INTO print_job_slot (print_job_id, ams_index, tray_index, spool_id, ams_g)
             VALUES ({id}, 0, {tray}, {spool}, {ams})"
        ))
        .await;
    }
}

/// Say how far a job got, which counts if it failed.
pub async fn reached(desk: &Desk, job: i64, percent: i64) {
    desk.sql(format!(
        "UPDATE print_job SET progress_pct = {percent} WHERE id = {job}"
    ))
    .await;
}

pub async fn link(desk: &Desk, request: i64, seen: &str, job: i64) -> Answer {
    let body = json!({"from_status": seen, "print_job_id": job});
    let path = format!("/{request}/print-jobs");
    desk.ask(&desk.editor, Method::POST, &path, &body).await
}

pub async fn unlink(desk: &Desk, request: i64, seen: &str, job: i64) -> Answer {
    let path = format!("/{request}/print-jobs/{job}?from_status={seen}");
    desk.ask(&desk.editor, Method::DELETE, &path, &json!({}))
        .await
}

/// Say how a job really ended.
pub async fn correct(desk: &Desk, job: i64, result: &str) -> Answer {
    let body = json!({ "result": result });
    about_job(desk, &desk.editor, &format!("/{job}/result"), &body).await
}

/// Set by hand what a job used of a spool.
pub async fn use_grams(desk: &Desk, job: i64, spool: i64, grams: i64) -> Answer {
    let body = json!({ "grams": grams });
    about_job(desk, &desk.editor, &format!("/{job}/usage/{spool}"), &body).await
}

/// Change something of a job: `path` comes after `/api/v1/print-jobs`.
pub async fn about_job(desk: &Desk, session: &str, path: &str, body: &Value) -> Answer {
    let path = format!("{PRINT_JOBS}{path}");
    let request = desk.shelf.server.write(Method::PUT, &path, session);
    send(request.json(body)).await
}

/// All that print jobs change: the request, its history since it was queued, the holds with their
/// shares, what each job took of them and used, and what is left on the spools.
pub async fn state(desk: &Desk, id: i64) -> String {
    let request = desk.seen(&desk.editor, id).await;
    let short: Vec<String> = request["choices"]
        .as_array()
        .unwrap()
        .iter()
        .map(|choice| choice["short_g"].to_string())
        .collect();
    let list = |query: &str| {
        let query = format!("SELECT coalesce(group_concat(line, ', '), '-') FROM ({query})");
        async move { desk.shelf.server.value(&query).await.unwrap() }
    };
    let shares = list("SELECT hold_id || ': ' || grams AS line FROM hold_share ORDER BY hold_id");
    let taken = list(
        "SELECT print_job_id || ' took ' || grams || ' of ' || hold_id AS line
         FROM taken_share JOIN request_print_job AS link ON link.id = request_print_job_id
         ORDER BY taken_share.id",
    );
    let jobs = list(
        "SELECT job.id || ' ' || coalesce(result, 'running') || iif(result_corrected, '!', '')
                || coalesce(' of ' || request_id || '/' || attempt, '') AS line
         FROM print_job AS job LEFT JOIN request_print_job ON print_job_id = job.id
         ORDER BY job.id",
    );
    let used = list(
        "SELECT print_job_id || ' of spool ' || spool_id || ': ams ' || coalesce(ams_g, '-')
                || ' estimate ' || coalesce(estimate_g, '-') || ' by hand '
                || coalesce(admin_g || ' by ' || admin_by_id, '-') || ' applied ' || applied_g
                AS line
         FROM print_job_slot ORDER BY print_job_id, tray_index",
    );
    let left = list("SELECT id || ': ' || coalesce(grams_left_g, '?') AS line FROM spool");
    let marks = list("SELECT request_id || ' on ' || printer_name AS line FROM next_to_print");
    let history = request["history"].as_array().unwrap().iter().rev();
    let history = history.filter(|entry| {
        let kind = entry["kind"].as_str().unwrap();
        !["submitted", "job_count_changed"].contains(&kind)
    });
    let history = history.map(|entry| {
        format!(
            "\n    {} by {}{}: {} -> {}{}",
            entry["kind"].as_str().unwrap(),
            entry["username"].as_str().unwrap_or("nobody"),
            if entry["automatic"] == true {
                " automatically"
            } else {
                ""
            },
            entry["from_value"],
            entry["to_value"],
            entry["printer_name"]
                .as_str()
                .map_or(String::new(), |name| format!(", {name}")),
        )
    });
    format!(
        "  {}, progress {}, short {}\n  holds {}\n  shares {}\n  taken {}\n  jobs {}\n  \
         used {}\n  left {}\n  marks {}\n  history{}\n\n",
        request["status"].as_str().unwrap(),
        request["progress"],
        short.join(" "),
        desk.holds().await,
        shares.await,
        taken.await,
        jobs.await,
        used.await,
        left.await,
        marks.await,
        history.collect::<String>()
    )
}
