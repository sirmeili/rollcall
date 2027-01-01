//! The print job that a printer's reports tell of.
//!
//! Like the AMS (`report.rs`), a job comes in parts: after the first full report, each one has only
//! what changed, so `JobView` puts them together. A new job starts with a `project_file` command
//! that has its new `task_id`. Then `gcode_state` goes PREPARE, RUNNING (PAUSE and back), and it
//! ends FINISH or FAILED. The printer keeps saying that until the next job starts. What makes no
//! sense in a report is skipped, and is never an error.
//!
//! The fields, as a P1S sends them:
//!
//! ```json
//! {"print": {"gcode_state": "RUNNING", "task_id": "1503548827", "subtask_name": "Clip",
//!   "mc_percent": 78, "mc_remaining_time": 2, "layer_num": 18, "total_layer_num": 40,
//!   "ams": {"tray_now": "0"}}}
//! ```

use serde::Serialize;
use serde_json::{Map, Value};

use super::report::Slot;

/// How long a task ID and a job's name can be.
const LONGEST_TASK_ID: usize = 64;
const LONGEST_NAME: usize = 255;
/// `tray_now`: units 0 to 3 have four slots each, and the first AMS HT is 128.
const AMS_SLOTS: i64 = 16;
const SLOTS_PER_UNIT: i64 = 4;
const FIRST_HT: i64 = 128;
const HT_UNITS: i64 = 8;

/// What a job is doing, as RollCall names it.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum State {
    Preparing,
    Printing,
    Paused,
    Finished,
    Failed,
}

impl State {
    /// The printer's `gcode_state`. Anything else, such as IDLE, is no state.
    fn of(gcode_state: &str) -> Option<Self> {
        Some(match gcode_state {
            "PREPARE" => Self::Preparing,
            "RUNNING" => Self::Printing,
            "PAUSE" => Self::Paused,
            "FINISH" => Self::Finished,
            "FAILED" => Self::Failed,
            _ => return None,
        })
    }

    pub fn runs(self) -> bool {
        matches!(self, Self::Preparing | Self::Printing | Self::Paused)
    }

    pub fn has_ended(self) -> bool {
        matches!(self, Self::Finished | Self::Failed)
    }
}

/// The job as last reported. Any of it may be unknown.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Job {
    pub task_id: Option<String>,
    pub state: Option<State>,
    pub name: Option<String>,
    /// 0 to 100. None before the first layer, when the printer's figure isn't the progress.
    pub percent: Option<i64>,
    pub layer: Option<i64>,
    pub total_layers: Option<i64>,
    pub remaining_minutes: Option<i64>,
    /// The AMS slot that it prints from.
    pub slot: Option<Slot>,
    /// The last percent it reported while it ran, for its end: just after a stop, the printer
    /// says 0. None if nobody heard it run.
    pub progress: Option<i64>,
}

impl Job {
    pub fn runs(&self) -> bool {
        self.state.is_some_and(State::runs)
    }

    pub fn has_ended(&self) -> bool {
        self.state.is_some_and(State::has_ended)
    }
}

/// The job's fields, put together from every report so far.
#[derive(Default)]
pub struct JobView {
    gcode_state: Option<String>,
    task_id: Option<String>,
    name: Option<String>,
    percent: Option<i64>,
    remaining_minutes: Option<i64>,
    layer: Option<i64>,
    total_layers: Option<i64>,
    /// Whether a report said which slot, and which. None in it: no AMS slot.
    slot: Option<Option<Slot>>,
    /// The task last seen running with a progress, and that progress.
    progress: Option<(Option<String>, i64)>,
}

impl JobView {
    /// Add a report to what is known. Whether it changed anything about the job.
    pub fn apply(&mut self, report: &Value) -> bool {
        let Some(print) = report.get("print").and_then(Value::as_object) else {
            return false;
        };
        let mut changed = false;
        changed |= set(&mut self.gcode_state, text_in(print, "gcode_state"));
        changed |= set(&mut self.task_id, text_in(print, "task_id"));
        changed |= set(&mut self.name, text_in(print, "subtask_name"));
        changed |= set(&mut self.percent, number_in(print, "mc_percent"));
        changed |= set(
            &mut self.remaining_minutes,
            number_in(print, "mc_remaining_time"),
        );
        changed |= set(&mut self.layer, number_in(print, "layer_num"));
        changed |= set(&mut self.total_layers, number_in(print, "total_layer_num"));
        if let Some(tray_now) = print.get("ams").and_then(|ams| ams.get("tray_now")) {
            let slot = slot_of(tray_now);
            if self.slot != Some(slot) {
                self.slot = Some(slot);
                changed = true;
            }
        }
        if let Some(job) = self.job()
            && job.runs()
            && let Some(percent) = job.percent
        {
            self.progress = Some((job.task_id, percent));
        }
        changed
    }

    /// The job as last reported. None before any report told of one.
    pub fn job(&self) -> Option<Job> {
        let nothing = self.gcode_state.is_none()
            && self.task_id.is_none()
            && self.name.is_none()
            && self.percent.is_none()
            && self.remaining_minutes.is_none()
            && self.layer.is_none()
            && self.total_layers.is_none()
            && self.slot.is_none();
        if nothing {
            return None;
        }
        let state = self.gcode_state.as_deref().and_then(State::of);
        let before_first_layer = self.layer.is_none_or(|layer| layer == 0);
        let percent = match state {
            Some(State::Preparing) => None,
            Some(state) if state.runs() && before_first_layer => None,
            _ => self.percent.filter(|percent| (0..=100).contains(percent)),
        };
        let task_id = self.task_id.as_deref().map(|id| cut(id, LONGEST_TASK_ID));
        let progress = match &self.progress {
            Some((task, progress)) if *task == task_id => Some(*progress),
            _ => None,
        };
        Some(Job {
            state,
            name: self.name.as_deref().map(|name| cut(name, LONGEST_NAME)),
            percent,
            layer: self.layer,
            total_layers: self.total_layers,
            remaining_minutes: self.remaining_minutes,
            slot: self.slot.flatten(),
            progress,
            task_id,
        })
    }
}

/// Keep a value that a report gave, if it is new. Whether it was.
fn set<T: PartialEq>(known: &mut Option<T>, given: Option<T>) -> bool {
    match given {
        Some(given) if known.as_ref() != Some(&given) => {
            *known = Some(given);
            true
        }
        _ => false,
    }
}

fn cut(text: &str, most: usize) -> String {
    text.chars().take(most).collect()
}

/// A text with something in it besides spaces, without the spaces around it.
fn text_in(print: &Map<String, Value>, name: &str) -> Option<String> {
    let text = print.get(name)?.as_str()?.trim();
    (!text.is_empty()).then(|| text.to_owned())
}

fn number_in(print: &Map<String, Value>, name: &str) -> Option<i64> {
    number(print.get(name)?)
}

/// A whole number from -1 to 10,000,000, or a text of up to eight digits.
fn number(value: &Value) -> Option<i64> {
    match value {
        Value::Number(number) => number
            .as_i64()
            .filter(|number| (-1..=10_000_000).contains(number)),
        Value::String(text) => {
            let digits = text.trim();
            let is_number =
                (1..=8).contains(&digits.len()) && digits.bytes().all(|byte| byte.is_ascii_digit());
            is_number.then(|| digits.parse().ok()).flatten()
        }
        _ => None,
    }
}

/// The AMS slot that `tray_now` points at: 0 to 15 for slots 1 to 4 of AMS 1 to 4, 128 and up for
/// an AMS HT. 254 is the spool outside the AMS, and 255 none.
fn slot_of(tray_now: &Value) -> Option<Slot> {
    let number = number(tray_now)?;
    if (0..AMS_SLOTS).contains(&number) {
        return Some(Slot {
            unit: number / SLOTS_PER_UNIT,
            tray: number % SLOTS_PER_UNIT,
        });
    }
    (FIRST_HT..FIRST_HT + HT_UNITS)
        .contains(&number)
        .then_some(Slot {
            unit: number,
            tray: 0,
        })
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    fn slot(unit: i64, tray: i64) -> Option<Slot> {
        Some(Slot { unit, tray })
    }

    #[test]
    fn tray_now_names_an_ams_slot() {
        let cases = [
            (json!("0"), slot(0, 0)),
            (json!("5"), slot(1, 1)),
            (json!(15), slot(3, 3)),
            (json!("128"), slot(128, 0)),
            // The spool outside the AMS, and none.
            (json!("254"), None),
            (json!("255"), None),
            (json!("16"), None),
            (json!("-1"), None),
            (json!(true), None),
            (json!("abc"), None),
            (json!(null), None),
        ];

        for (tray_now, expected) in cases {
            assert_eq!(slot_of(&tray_now), expected, "{tray_now}");
        }
    }

    #[test]
    fn a_report_without_a_job_changes_nothing() {
        let reports = [
            json!(null),
            json!([]),
            json!("text"),
            json!({"print": "text"}),
            json!({"pushing": {"command": "pushall"}}),
            json!({"print": {}}),
        ];

        for report in reports {
            let mut view = JobView::default();
            assert!(!view.apply(&report), "{report}");
            assert_eq!(view.job(), None, "{report}");
        }
    }

    #[test]
    fn what_makes_no_sense_is_skipped() {
        let mut view = JobView::default();
        view.apply(&json!({"print": {
            "gcode_state": "RUNNING", "task_id": "1503548827", "subtask_name": "Clip",
            "layer_num": "7", "mc_percent": 70, "mc_remaining_time": 3,
        }}));

        let changed = view.apply(&json!({"print": {
            "gcode_state": 7, "task_id": "   ", "subtask_name": ["x"], "layer_num": true,
            "mc_percent": 1_000_000_000, "mc_remaining_time": "lots", "ams": "none",
        }}));

        assert!(!changed);
        let job = view.job().unwrap();
        assert_eq!(job.state, Some(State::Printing));
        assert_eq!(job.task_id.as_deref(), Some("1503548827"));
        assert_eq!(job.name.as_deref(), Some("Clip"));
        let figures = (job.layer, job.percent, job.remaining_minutes);
        assert_eq!(figures, (Some(7), Some(70), Some(3)));
    }

    #[test]
    fn an_unknown_state_is_none_and_a_percent_beyond_100_is_unknown() {
        let mut view = JobView::default();
        view.apply(&json!({"print": {"gcode_state": "IDLE", "mc_percent": 101, "layer_num": 3}}));

        let job = view.job().unwrap();
        let shown = (job.state, job.runs(), job.has_ended(), job.percent);
        assert_eq!(shown, (None, false, false, None));
    }

    #[test]
    fn long_names_and_task_ids_are_cut_to_fit() {
        let mut view = JobView::default();
        let (task, name) = ("9".repeat(100), "n".repeat(300));
        view.apply(&json!({"print": {
            "gcode_state": "RUNNING", "task_id": task, "subtask_name": name,
        }}));

        let job = view.job().unwrap();
        let lengths = (job.task_id.unwrap().len(), job.name.unwrap().len());
        assert_eq!(lengths, (64, 255));
    }

    /// The printer says 0 just after a stop: the job's progress stays where it got to, and a new
    /// task starts with none.
    #[test]
    fn a_job_keeps_the_last_progress_it_reported_while_it_ran() {
        let mut view = JobView::default();
        let reports = [
            json!({"print": {"gcode_state": "RUNNING", "task_id": "1", "layer_num": 20}}),
            json!({"print": {"mc_percent": 80}}),
            json!({"print": {"gcode_state": "FAILED"}}),
            json!({"print": {"mc_percent": 0}}),
        ];
        for report in &reports {
            view.apply(report);
        }
        let stopped = view.job().unwrap();
        view.apply(&json!({"print": {"gcode_state": "PREPARE", "task_id": "2"}}));
        let next = view.job().unwrap();

        assert_eq!((stopped.percent, stopped.progress), (Some(0), Some(80)));
        assert_eq!(next.progress, None);
    }

    #[test]
    fn a_report_of_no_slot_is_still_news() {
        let mut view = JobView::default();

        let changed = view.apply(&json!({"print": {"ams": {"tray_now": "255"}}}));
        let again = view.apply(&json!({"print": {"ams": {"tray_now": "255"}}}));

        assert_eq!((changed, again), (true, false));
        let job = view.job().unwrap();
        assert_eq!((job.slot, job.state, job.task_id), (None, None, None));
    }

    #[test]
    fn numbers_can_be_texts_of_up_to_eight_digits() {
        let numbers = [
            (json!(" 12 "), Some(12)),
            (json!("00000007"), Some(7)),
            (json!("123456789"), None),
            (json!(""), None),
            (json!(-1), Some(-1)),
            (json!(-2), None),
            (json!(10_000_001), None),
            (json!(7.0), None),
        ];

        for (value, expected) in numbers {
            assert_eq!(number(&value), expected, "{value}");
        }
    }
}
