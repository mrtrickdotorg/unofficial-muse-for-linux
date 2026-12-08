//! The sign-in page's presses, answered by the app's own sign-in module.
//!
//! The page owns the typing; the rules are [`validate_link`]'s and
//! [`super::session::save_saved_connection_in`]'s, exactly the ones the native
//! form calls. That is the point of the slice: a page cannot accept a link the
//! app would refuse, and the isolated browser flow is the same worker the
//! native form starts, with the same cancellation.
//!
//! The session folder is the page's own choice: its sheet lists one level at a
//! time through [`crate::webui`]'s folder read, and `choose` records the answer
//! in the held state the form's validation and the next snapshot read. No
//! window opens here, so a page that can choose its folder never drops out of
//! the shell for a native dialog.

use std::cell::RefCell;
use std::rc::Rc;
use std::sync::Arc;

use std::path::Path;

use crate::ANSWER_POLL;
use crate::pages::{HeldSignin, signin_update};
use crate::session::{
    SavedConnection, cookie_jar_is_private, effective_config_dir, unsafe_folder_part,
    unsafe_folder_sentence, unsafe_jar_sentence,
};
use crate::webui::{SigninPress, WebSigninPress};

thread_local! {
    /// The browser flow that is running, if any: Cancel names it.
    static CURRENT: RefCell<Option<Arc<super::login::Cancellation>>> =
        const { RefCell::new(None) };
}

/// Build the page's press route. `on_linked` runs on the main thread once a
/// link validates and saves -- the app's own next step after sign-in.
pub(crate) fn routes(on_linked: impl Fn() + 'static) -> WebSigninPress {
    let on_linked: Rc<dyn Fn()> = Rc::new(on_linked);
    Rc::new(move |press: SigninPress| match press.press.as_str() {
        "connect" => connect(&press, &on_linked),
        "browser" => browser(&press, &on_linked),
        "cancel" => {
            CURRENT.with(|current| {
                if let Some(flow) = current.borrow().as_ref() {
                    flow.cancel();
                }
            });
            signin_update(|held| {
                held.status = "Cancelling the browser sign-in…".to_owned();
            });
            Ok(())
        }
        "choose" => choose(&press),
        other => Err(format!("This page has no {other} press.")),
    })
}

/// The manual link: validate with the app's own rules, save through the app's
/// own writer, and only then call the app's next step.
fn connect(press: &SigninPress, on_linked: &Rc<dyn Fn()>) -> Result<(), String> {
    remember(press);
    let link = validate_link(&press.python, &press.folder, press.consent)?;
    let Some(dir) = super::session::account_dir() else {
        return refuse("No config home to save the link into.");
    };
    super::session::save_saved_connection_in(&dir, &link)?;
    signin_update(|held| {
        held.error.clear();
        held.status = "Signed in. The app window takes it from here.".to_owned();
    });
    on_linked();
    Ok(())
}

/// The isolated browser flow: the same worker the native form starts, its
/// answer delivered on the main loop.
fn browser(press: &SigninPress, on_linked: &Rc<dyn Fn()>) -> Result<(), String> {
    remember(press);
    if !press.consent {
        return refuse("Tick the consent box first: the app may only use the session you approve.");
    }
    let python = std::path::PathBuf::from(&press.python);
    if !python.is_absolute() || !python.is_file() {
        return refuse("No interpreter at that path. Enter the Python the bridge setup printed.");
    }
    let folder = std::path::PathBuf::from(&press.folder);
    if !folder.is_absolute() {
        return refuse("The session folder path must be absolute.");
    }
    let cancellation = Arc::new(super::login::Cancellation::default());
    CURRENT.with(|current| *current.borrow_mut() = Some(cancellation.clone()));
    signin_update(|held| {
        held.error.clear();
        held.browser_open = true;
        held.status = "Opening the isolated browser — sign in there, then return here.".to_owned();
    });
    let script = super::session::bridge_script("muse_account_login.py");
    let (done_tx, done_rx) =
        std::sync::mpsc::channel::<Result<super::session::SavedConnection, String>>();
    std::thread::spawn(move || {
        let outcome = super::login::run_sign_in(&python, &script, &folder, &cancellation);
        let saved = outcome.map(|()| super::session::SavedConnection {
            python,
            config_dir: folder,
            consent: true,
        });
        let _ = done_tx.send(saved);
    });
    let linked = on_linked.clone();
    // Read on the windows' cadence: an idle source would spin a core.
    gtk4::glib::timeout_add_local(ANSWER_POLL, move || {
        let answer = match done_rx.try_recv() {
            Ok(answer) => answer,
            Err(std::sync::mpsc::TryRecvError::Empty) => {
                return gtk4::glib::ControlFlow::Continue;
            }
            Err(std::sync::mpsc::TryRecvError::Disconnected) => {
                CURRENT.with(|current| *current.borrow_mut() = None);
                signin_update(|held| {
                    held.browser_open = false;
                    held.status.clear();
                    held.error = "The sign-in helper stopped without answering.".to_owned();
                });
                return gtk4::glib::ControlFlow::Break;
            }
        };
        CURRENT.with(|current| *current.borrow_mut() = None);
        signin_update(|held| {
            held.browser_open = false;
            held.status.clear();
        });
        match answer {
            Ok(link) => {
                let Some(dir) = super::session::account_dir() else {
                    signin_update(|held| {
                        held.error = "No config home to save the link into.".to_owned();
                    });
                    return gtk4::glib::ControlFlow::Break;
                };
                match super::session::save_saved_connection_in(&dir, &link) {
                    Ok(()) => {
                        signin_update(|held| {
                            held.error.clear();
                            held.status =
                                "Signed in. The app window takes it from here.".to_owned();
                        });
                        linked();
                    }
                    Err(message) => signin_update(|held| held.error = message),
                }
            }
            Err(message) => signin_update(|held| held.error = message),
        }
        gtk4::glib::ControlFlow::Break
    });
    Ok(())
}

/// The folder the page's sheet returned: recorded in the same held state the
/// native form writes, so the field, the next snapshot and the Connect press's
/// own validation all read one value. The sheet is the page's; this is the
/// app's answer to it, in the app's own words.
fn choose(press: &SigninPress) -> Result<(), String> {
    // The folder is checked before anything is recorded: a refused path must
    // not become the folder the form shows.
    let asked = press.folder.trim();
    if asked.is_empty() {
        return refuse("Choose a folder first.");
    }
    let path = std::path::Path::new(asked);
    if !path.is_absolute() {
        return refuse("The session folder path must be absolute.");
    }
    if !path.is_dir() {
        return refuse("No folder at that path.");
    }
    signin_update(|held| {
        held.python = press.python.clone();
        held.folder = path.display().to_string();
        held.consent = press.consent;
        held.error.clear();
    });
    Ok(())
}

/// Record what was typed, so the next snapshot answers with the values the
/// press used rather than the ones the page opened on.
fn remember(press: &SigninPress) {
    signin_update(|held: &mut HeldSignin| {
        held.python = press.python.clone();
        held.folder = press.folder.clone();
        held.consent = press.consent;
    });
}

/// Put a refusal where every surface reads it (the page's error line and the
/// app's own notice) and answer it to the press that caused it.
fn refuse(message: &str) -> Result<(), String> {
    signin_update(|held| {
        held.error = message.to_owned();
        held.status.clear();
    });
    Err(message.to_owned())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The folder press is the page's own sheet answer, recorded in the state
    /// the form reads: no window opens, and the next snapshot carries the
    /// folder the Connect press will validate.
    #[test]
    fn a_chosen_folder_lands_in_the_state_the_form_reads() {
        let dir = std::env::temp_dir().join(format!("muse-signin-choose-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).expect("probe folder");
        crate::pages::signin_cache(crate::pages::HeldSignin::opening());

        let press = routes(|| {});
        let chosen = press(SigninPress {
            press: "choose".to_owned(),
            folder: dir.display().to_string(),
            ..SigninPress::default()
        });

        assert_eq!(chosen, Ok(()));
        let held = crate::pages::signin_snapshot();
        assert_eq!(held.folder, dir.display().to_string());

        // A folder the app cannot use is refused in its own words, and the
        // field keeps the folder that was there.
        let refused = press(SigninPress {
            press: "choose".to_owned(),
            folder: "relative/folder".to_owned(),
            ..SigninPress::default()
        });
        assert_eq!(
            refused,
            Err("The session folder path must be absolute.".to_owned())
        );
        let held = crate::pages::signin_snapshot();
        assert_eq!(held.folder, dir.display().to_string());
        let _ = std::fs::remove_dir_all(&dir);
    }
}

/// Validate a link the reader typed. Returns the normalized link: the
/// session folder relocated out of fragile roots when needed. A folder or
/// cookie jar the bridge would refuse is refused here, before the save,
/// with the sentence that says which part to make private.
fn validate_link(python: &str, config_dir: &str, consent: bool) -> Result<SavedConnection, String> {
    if !consent {
        return Err(
            "Tick the consent box: the app may only use the session you approve.".to_owned(),
        );
    }
    if python.is_empty() || python.len() > 4096 || python.contains('\0') {
        return Err("Enter the Python interpreter path.".to_owned());
    }
    let python_path = Path::new(python);
    if !python_path.is_absolute() {
        return Err("The interpreter path must be absolute.".to_owned());
    }
    if !python_path.is_file() {
        return Err(
            "No interpreter at that path. Enter the Python the bridge setup printed.".to_owned(),
        );
    }
    if config_dir.is_empty() || config_dir.len() > 4096 || config_dir.contains('\0') {
        return Err("Enter a session folder.".to_owned());
    }
    let config_path = Path::new(config_dir);
    if !config_path.is_absolute() {
        return Err("The session folder path must be absolute.".to_owned());
    }
    let folder = effective_config_dir(python_path, config_path, true);
    // The bridge's rule, asked before the link is saved. A folder the app's own
    // sign-in created is already 0700, and the sheet's Create press makes a new
    // one private; an existing folder a person picked must already qualify.
    if let Some(part) = unsafe_folder_part(&folder).filter(|part| !part.is_missing()) {
        // The sentence names the part that failed, which can be a folder
        // above the one picked -- a group-writable `~/.config`, for one --
        // rather than the session folder inside it.
        return Err(unsafe_folder_sentence(&part));
    }
    // The bridge's other rule, asked at the same point: a private folder can
    // still hold a cookie jar the bridge refuses at connect, and a link saved
    // with one would load nothing until the next launch skipped it.
    if !cookie_jar_is_private(&folder) {
        return Err(unsafe_jar_sentence(&folder.join("cookies.txt")));
    }
    Ok(SavedConnection {
        python: python_path.to_owned(),
        config_dir: folder,
        consent: true,
    })
}

#[cfg(test)]
mod link_rules {
    use super::*;

    fn real_interpreter() -> String {
        // The test harness itself: always an absolute path to a real file.
        std::env::current_exe().unwrap().display().to_string()
    }

    #[test]
    fn link_needs_consent_absolute_paths_and_a_real_interpreter() {
        assert!(validate_link(&real_interpreter(), "/tmp/x", false).is_err());
        assert!(validate_link("relative/python", "/tmp/x", true).is_err());
        assert!(validate_link("/nonexistent/python", "/tmp/x", true).is_err());
        assert!(validate_link(&real_interpreter(), "relative/dir", true).is_err());
        assert!(validate_link(&real_interpreter(), "", true).is_err());
    }

    #[test]
    fn valid_link_normalizes_through_the_session_rules() {
        let interpreter = real_interpreter();
        let link =
            validate_link(&interpreter, "/home/test/.config/muse", true).expect("valid link");
        assert!(link.consent);
        assert_eq!(link.python, std::path::PathBuf::from(&interpreter));
    }

    /// A fresh private session folder outside the temp/cache roots, which
    /// sign-in relocates into the app's own folder: the test's custom folder
    /// has to stay where it put it for the jar beside it to be the one read.
    #[cfg(unix)]
    fn private_custom_folder(tag: &str) -> Option<std::path::PathBuf> {
        use std::os::unix::fs::PermissionsExt;
        let home = std::env::var_os("HOME").map(std::path::PathBuf::from)?;
        if !home.is_absolute()
            || crate::session::is_fragile_session_dir(&home, &crate::session::fragile_roots())
        {
            return None;
        }
        let folder = home.join(format!(
            "muse-signin-{tag}-{}",
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        std::fs::create_dir_all(&folder).ok()?;
        std::fs::set_permissions(&folder, std::fs::Permissions::from_mode(0o700)).ok()?;
        Some(folder)
    }

    #[cfg(unix)]
    #[test]
    fn a_link_into_a_private_folder_whose_cookie_jar_is_not_private_is_refused() {
        use std::os::unix::fs::PermissionsExt;
        let Some(folder) = private_custom_folder("jar") else {
            return;
        };
        let jar = folder.join("cookies.txt");
        std::fs::write(&jar, "jar").expect("jar");
        std::fs::set_permissions(&jar, std::fs::Permissions::from_mode(0o644)).expect("jar mode");
        let refusal = validate_link(&real_interpreter(), &folder.display().to_string(), true)
            .expect_err("the form refuses the jar the bridge would refuse");
        assert!(
            refusal.contains(&jar.display().to_string()),
            "the sentence names the jar to fix: {refusal}"
        );
        assert!(
            refusal.contains("0600"),
            "the sentence says which mode the jar needs: {refusal}"
        );
        // The form never repairs a custom folder's jar; once the person
        // makes it private, the same link validates.
        std::fs::set_permissions(&jar, std::fs::Permissions::from_mode(0o600)).expect("jar mode");
        let link = validate_link(&real_interpreter(), &folder.display().to_string(), true)
            .expect("the private jar no longer refuses the link");
        assert_eq!(link.config_dir, folder);
        std::fs::remove_dir_all(&folder).ok();
    }

    #[cfg(unix)]
    #[test]
    fn a_group_writable_folder_above_the_session_folder_is_the_one_refused() {
        use std::os::unix::fs::PermissionsExt;
        let Some(root) = private_custom_folder("above") else {
            return;
        };
        let above = root.join("config");
        std::fs::create_dir_all(&above).expect("above");
        std::fs::set_permissions(&above, std::fs::Permissions::from_mode(0o775)).expect("mode");
        let folder = above.join("account");
        std::fs::create_dir_all(&folder).expect("folder");
        std::fs::set_permissions(&folder, std::fs::Permissions::from_mode(0o700))
            .expect("folder mode");
        let refusal = validate_link(&real_interpreter(), &folder.display().to_string(), true)
            .expect_err("the form refuses the folder above");
        assert!(
            refusal.contains(&above.display().to_string()),
            "the sentence names the folder above: {refusal}"
        );
        assert!(refusal.contains("0775"), "and the mode it saw: {refusal}");
        assert!(
            !refusal.contains(&folder.display().to_string()),
            "not the private session folder inside it: {refusal}"
        );
        // The form never repairs a folder above the session folder: the
        // person has to make it group/other-unwritable.
        let mode = std::fs::metadata(&above)
            .expect("stat")
            .permissions()
            .mode()
            & 0o777;
        assert_eq!(mode, 0o775);
        std::fs::remove_dir_all(&root).ok();
    }
}
