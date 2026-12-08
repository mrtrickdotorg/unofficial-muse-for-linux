//! The two update presses with no native card to paint.
//!
//! The shell launch holds the updater's state and its own page is the card, so
//! the state, the worker and the cache are shared with the old native card and
//! only the widget repaint is absent. One implementation, so the two surfaces
//! cannot answer differently.

use std::cell::RefCell;
use std::rc::Rc;

use crate::ANSWER_POLL;

type Updates = Rc<RefCell<crate::update::UpdateCheck>>;

/// Write the projected updater state to the cache the React Settings page
/// reads. A headless host has no native card to find, so this is the whole
/// repaint.
fn project(updates: &Updates) {
    let projected = {
        let state = updates.borrow();
        crate::settings_view::updates_view_from(&state, crate::update::running_as_appimage())
    };
    if crate::settings_view::settings_updates_cache(projected) {
        crate::webui::settings_updates_changed();
    }
}

/// The check and install presses the shell's Settings page calls.
pub(crate) fn headless_update_press_routes(
    updates: Updates,
) -> (crate::webui::WebUpdateCheck, crate::webui::WebUpdateInstall) {
    let check_updates = updates.clone();
    let check =
        Rc::new(move || check_for_updates(check_updates.clone())) as crate::webui::WebUpdateCheck;
    let install =
        Rc::new(move || install_update(updates.clone())) as crate::webui::WebUpdateInstall;
    (check, install)
}

fn check_for_updates(updates: Updates) -> Result<(), String> {
    crate::surface_state::updates_here(crate::update::running_as_appimage())?;
    {
        let mut state = updates.borrow_mut();
        if state.busy {
            state.status = crate::surface_state::CHECK_REFUSAL.to_owned();
            drop(state);
            project(&updates);
            return Err(crate::surface_state::CHECK_REFUSAL.to_owned());
        }
        state.busy = true;
        state.status = crate::surface_state::CHECKING_STATUS.to_owned();
    }
    project(&updates);
    let started = std::time::Instant::now();
    let (done_tx, done_rx) =
        std::sync::mpsc::channel::<Result<crate::update::ReleaseInfo, String>>();
    std::thread::spawn(move || {
        let _ = done_tx.send(crate::update::fetch_latest());
    });
    let updates_for_timer = updates;
    gtk4::glib::timeout_add_local(ANSWER_POLL, move || {
        if started.elapsed() > crate::surface_state::CHECK_DEADLINE {
            {
                let mut state = updates_for_timer.borrow_mut();
                state.busy = false;
                state.status = crate::surface_state::CHECK_TIMEOUT_STATUS.to_owned();
                state.info = None;
            }
            project(&updates_for_timer);
            eprintln!(
                "muse: update check answered: {}",
                updates_for_timer.borrow().status
            );
            return gtk4::glib::ControlFlow::Break;
        }
        let answer = match done_rx.try_recv() {
            Ok(answer) => answer,
            Err(std::sync::mpsc::TryRecvError::Empty) => {
                return gtk4::glib::ControlFlow::Continue;
            }
            Err(std::sync::mpsc::TryRecvError::Disconnected) => {
                let mut state = updates_for_timer.borrow_mut();
                state.busy = false;
                state.status = "Update check stopped without an answer.".to_owned();
                drop(state);
                project(&updates_for_timer);
                return gtk4::glib::ControlFlow::Break;
            }
        };
        {
            let mut state = updates_for_timer.borrow_mut();
            state.busy = false;
            match answer {
                Ok(info) => {
                    crate::update::note_check_done(crate::update::now_epoch());
                    let local = crate::update::local_sha();
                    // A harness copy carries no compiled-in commit, so it
                    // follows the feed it was handed instead of calling itself
                    // current.
                    let offered =
                        crate::update::update_available(local, crate::update::local_epoch(), &info)
                            || (local.is_none() && crate::update::harness_feed().is_some());
                    if offered {
                        state.status = crate::update::offered_status(&info);
                        state.info = Some(info);
                    } else {
                        state.status = "This build is up to date.".to_owned();
                        state.info = None;
                    }
                }
                Err(message) => {
                    state.status = message;
                    state.info = None;
                }
            }
        }
        project(&updates_for_timer);
        eprintln!(
            "muse: update check answered: {}",
            updates_for_timer.borrow().status
        );
        gtk4::glib::ControlFlow::Break
    });
    Ok(())
}

fn install_update(updates: Updates) -> Result<(), String> {
    // The action is gated like the check: the card offers neither press on a
    // copy that updates through its own channel, and the app agrees.
    crate::surface_state::updates_here(crate::update::running_as_appimage())?;
    let (info, staged) = {
        let state = updates.borrow();
        (state.info.clone(), state.staged.clone())
    };
    if let Some(staged) = staged {
        // The harness can drive the card to Restart; a relaunch there would
        // replace the copy under test, so the press is refused before any
        // worker starts.
        if crate::update::harness_feed().is_some() && !crate::update::restart_allowed() {
            const REFUSAL: &str = "Restart is disabled in this harness copy.";
            updates.borrow_mut().status = REFUSAL.to_owned();
            project(&updates);
            return Err(REFUSAL.to_owned());
        }
        {
            let mut state = updates.borrow_mut();
            if state.busy {
                return Err("The updater is already working.".to_owned());
            }
            state.busy = true;
            state.status = "Restarting into the update…".to_owned();
        }
        project(&updates);
        let (done_tx, done_rx) = std::sync::mpsc::channel::<Result<(), String>>();
        let staged_for_worker = staged.clone();
        std::thread::spawn(move || {
            let _ = done_tx.send(
                crate::update::relaunch_verified(&staged_for_worker)
                    .map_err(|message| {
                        format!("{message} Staged file: {}", staged_for_worker.display())
                    })
                    .and_then(|()| {
                        // The new copy is verified alive: refresh the launched
                        // file so the launcher opens it next time.
                        crate::update::refresh_launcher_copy(&staged_for_worker)
                            .map(|_| ())
                            .map_err(|message| {
                                format!(
                                    "The update is running, but the launcher copy kept its old build: {message}"
                                )
                            })
                    }),
            );
        });
        let updates_for_restart = updates.clone();
        gtk4::glib::timeout_add_local(ANSWER_POLL, move || {
            let answer = match done_rx.try_recv() {
                Ok(answer) => answer,
                Err(std::sync::mpsc::TryRecvError::Empty) => {
                    return gtk4::glib::ControlFlow::Continue;
                }
                Err(std::sync::mpsc::TryRecvError::Disconnected) => {
                    let mut state = updates_for_restart.borrow_mut();
                    state.busy = false;
                    state.status = "Restart check stopped without an answer.".to_owned();
                    drop(state);
                    project(&updates_for_restart);
                    return gtk4::glib::ControlFlow::Break;
                }
            };
            match answer {
                // The new copy proved it stays up: this one goes.
                Ok(()) => std::process::exit(0),
                Err(message) => {
                    let mut state = updates_for_restart.borrow_mut();
                    state.busy = false;
                    state.status = message;
                    drop(state);
                    project(&updates_for_restart);
                }
            }
            gtk4::glib::ControlFlow::Break
        });
        return Ok(());
    }
    let Some(info) = info else {
        return Err("Nothing to install yet: check for updates first.".to_owned());
    };
    {
        let mut state = updates.borrow_mut();
        if state.busy {
            return Err("The updater is already working.".to_owned());
        }
        state.busy = true;
        state.status = "Downloading the update…".to_owned();
    }
    project(&updates);
    let (done_tx, done_rx) = std::sync::mpsc::channel::<Result<std::path::PathBuf, String>>();
    std::thread::spawn(move || {
        let _ = done_tx.send(crate::update::download_staged(&info));
    });
    let updates_for_download = updates.clone();
    gtk4::glib::timeout_add_local(ANSWER_POLL, move || {
        let answer = match done_rx.try_recv() {
            Ok(answer) => answer,
            Err(std::sync::mpsc::TryRecvError::Empty) => {
                return gtk4::glib::ControlFlow::Continue;
            }
            Err(std::sync::mpsc::TryRecvError::Disconnected) => {
                let mut state = updates_for_download.borrow_mut();
                state.busy = false;
                state.status = "Update download stopped without an answer.".to_owned();
                drop(state);
                project(&updates_for_download);
                return gtk4::glib::ControlFlow::Break;
            }
        };
        {
            let mut state = updates_for_download.borrow_mut();
            state.busy = false;
            match answer {
                Ok(staged) => {
                    state.status = format!(
                        "Update downloaded to {}. Restart to switch to it.",
                        staged.display()
                    );
                    state.staged = Some(staged);
                }
                Err(message) => {
                    state.status = message;
                }
            }
        }
        project(&updates_for_download);
        gtk4::glib::ControlFlow::Break
    });
    Ok(())
}
