//! The app's run-list reader.
//!
//! The service schedules and runs its own jobs. The pinned client publishes no
//! route that starts one -- its 258-entry route table carries `tasks.list`,
//! `tasks.runs`, `tasks.delete` and `tasks.subscribe`, and nothing else -- so a
//! client cannot fire a schedule, and pretending to would only produce a failed
//! request per due instant. What a desktop client can honestly do is keep the
//! reader's view of the runs current: one read of the account's run list on a
//! cadence, and each read refreshes the Tasks rows, the Upcoming page and an
//! open Tasks page, which is what the listing read has always done.
//!
//! The read happens every minute, and every fifteen seconds while some run is
//! `running`, so a run's result shows promptly without a poll per second.
//!
//! The app posts no notification for a run. It did -- one per finished run,
//! plus one for a run still going long after it came due -- and that alerting
//! was removed on Dec 2, 2026 at the reader's request: the runs' own pages are
//! where their history is read, and nothing here announces them anywhere else.

use std::cell::RefCell;
use std::rc::Weak;
use std::time::Duration;

use muse_account::{TaskRun, TasksSnapshot};

use crate::app::Chat;

/// How often the tick wakes. It only decides whether a read is due.
const TICK: Duration = Duration::from_secs(5);
/// The idle cadence: a run's result is not urgent to the second.
const READ_EVERY_SECS: i64 = 60;
/// The cadence while a run is in flight, so its result arrives promptly.
const RUNNING_READ_SECS: i64 = 15;

fn now_secs() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|elapsed| elapsed.as_secs() as i64)
        .unwrap_or(0)
}

/// A run the service has not finished with yet.
fn in_flight(run: &TaskRun) -> bool {
    run.status.eq_ignore_ascii_case("running")
}

#[derive(Default)]
struct State {
    /// Whether the timer has been installed for this process.
    started: bool,
    /// Whether a read is on the wire.
    busy: bool,
    /// When the last read was taken.
    read_at: i64,
    /// Whether the last read saw a run in flight.
    running: bool,
    /// Whether the current failed streak has been logged.
    logged_failure: bool,
}

thread_local! {
    static STATE: RefCell<State> = RefCell::new(State::default());
}

/// Fold one read's answer into the state and say what it is worth logging.
/// A failed read changes nothing but the streak, and says one line per failed
/// streak; a successful one records whether a run is in flight, which is what
/// sets the next cadence.
fn settle(state: &mut State, answer: Result<&TasksSnapshot, &str>, now: i64) -> Option<String> {
    state.busy = false;
    state.read_at = now;
    let snapshot = match answer {
        Ok(snapshot) => snapshot,
        Err(error) => {
            if state.logged_failure {
                return None;
            }
            state.logged_failure = true;
            return Some(format!("the run list could not be read: {error}"));
        }
    };
    state.logged_failure = false;
    state.running = snapshot.runs.iter().any(in_flight);
    Some(format!("read {} run(s)", snapshot.runs.len()))
}

/// Start the timer once, for the life of the process.
pub(crate) fn start(chat: Weak<Chat>) {
    let already = STATE.with(|state| {
        let mut state = state.borrow_mut();
        let already = state.started;
        state.started = true;
        already
    });
    if already {
        return;
    }
    eprintln!(
        "muse runs: reading the account's runs every {READ_EVERY_SECS}s ({RUNNING_READ_SECS}s while a run is in flight)"
    );
    gtk4::glib::timeout_add_local(TICK, move || tick(&chat));
}

/// The tick decides only whether a read is due: a busy read is left to finish,
/// and the cadence follows what the last read saw.
fn tick(chat: &Weak<Chat>) -> gtk4::glib::ControlFlow {
    let Some(chat) = chat.upgrade() else {
        return gtk4::glib::ControlFlow::Break;
    };
    // Nothing is read before the account link exists.
    if chat.client_handle().is_none() {
        return gtk4::glib::ControlFlow::Continue;
    }
    let now = now_secs();
    let read_now = STATE.with(|state| {
        let state = state.borrow();
        if state.busy {
            return false;
        }
        let cadence = if state.running {
            RUNNING_READ_SECS
        } else {
            READ_EVERY_SECS
        };
        now - state.read_at >= cadence
    });
    if read_now {
        read(&chat);
    }
    gtk4::glib::ControlFlow::Continue
}

/// Read the account's run list on a worker, then put it in the app's caches.
fn read(chat: &Chat) {
    let Some(client) = chat.client_handle() else {
        return;
    };
    STATE.with(|state| state.borrow_mut().busy = true);
    let context = gtk4::glib::MainContext::default();
    std::thread::spawn(move || {
        let answer = client.tasks().map_err(|error| error.to_string());
        context.invoke(move || {
            if let Ok(snapshot) = &answer {
                publish(snapshot);
            }
            let line = STATE.with(|state| {
                settle(
                    &mut state.borrow_mut(),
                    answer.as_ref().map_err(String::as_str),
                    now_secs(),
                )
            });
            if let Some(line) = line {
                eprintln!("muse runs: {line}");
            }
        });
    });
}

/// Put a fresh listing in the app's caches: the Tasks rows, the Upcoming page,
/// and an open Tasks page, so a run shows in its history without the reader
/// touching anything.
fn publish(snapshot: &TasksSnapshot) {
    let held = crate::pages::held_tasks_from(snapshot);
    crate::pages::tasks_cache(held);
    crate::webui::upcoming_changed();
    crate::web_shell::page_changed("tasks");
}

#[cfg(test)]
mod tests {
    use super::*;
    use muse_account::{AgentActivity, Schedule, TaskRun};

    fn run(run_id: &str, job: &str, status: &str) -> TaskRun {
        TaskRun {
            run_id: run_id.to_owned(),
            job_id: job.to_owned(),
            status: status.to_owned(),
            result_summary: None,
            error_text: None,
            scheduled_for_utc: None,
        }
    }

    fn snapshot(runs: Vec<TaskRun>) -> TasksSnapshot {
        TasksSnapshot {
            schedules: Vec::<Schedule>::new(),
            runs,
            agents: Vec::<AgentActivity>::new(),
        }
    }

    /// A read records whether any run is still in flight, because that is
    /// what tightens the next read's cadence; a listing with none leaves the
    /// idle cadence in place.
    #[test]
    fn a_read_records_whether_a_run_is_in_flight() {
        let mut state = State::default();
        let line = settle(
            &mut state,
            Ok(&snapshot(vec![
                run("run-1", "guard", "succeeded"),
                run("run-2", "guard", "running"),
            ])),
            1_000,
        );
        assert!(state.running);
        assert!(!state.busy, "a settled read releases the slot");
        assert_eq!(line.as_deref(), Some("read 2 run(s)"));

        let line = settle(
            &mut state,
            Ok(&snapshot(vec![run("run-2", "guard", "succeeded")])),
            1_060,
        );
        assert!(!state.running);
        assert_eq!(line.as_deref(), Some("read 1 run(s)"));
    }

    /// A read that failed says so in the log once rather than on every tick
    /// of an outage, and the next good read resets the streak.
    #[test]
    fn a_failed_read_logs_once_per_streak() {
        let mut state = State {
            busy: true,
            ..State::default()
        };
        let first = settle(&mut state, Err("the gateway is down"), 3_000);
        assert!(first.is_some_and(|line| line.contains("gateway")));
        assert!(!state.busy, "a failed read releases the slot");
        let second = settle(&mut state, Err("the gateway is down"), 3_060);
        assert!(second.is_none(), "the outage is logged once");

        let good = settle(&mut state, Ok(&snapshot(Vec::new())), 3_120);
        assert!(!state.logged_failure);
        assert_eq!(good.as_deref(), Some("read 0 run(s)"));
    }
}
