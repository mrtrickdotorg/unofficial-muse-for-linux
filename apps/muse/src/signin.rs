//! Sign-in surface for the rewrite: the manual link form (interpreter
//! plus session folder plus standing consent). Browser-based sign-in
//! stays a later milestone; this is the same Advanced path the shipped
//! client offers, and it reads and writes the same saved link.
//!
//! The form validates before it saves: absolute paths only, the
//! interpreter must exist, consent must be ticked. A fragile session
//! folder relocates through the session module so a working sign-in
//! is never stranded by a cache sweep.

use std::path::Path;

use adw::prelude::*;

use super::session::{
    SavedConnection, account_dir, cookie_jar_is_private, effective_config_dir,
    save_saved_connection_in, unsafe_folder_part, unsafe_folder_sentence, unsafe_jar_sentence,
};
use crate::ANSWER_POLL;

/// Validate a link the reader typed. Returns the normalized link: the
/// session folder relocated out of fragile roots when needed. A folder or
/// cookie jar the bridge would refuse is refused here, before the save,
/// with the sentence that says which part to make private.
pub fn validate_link(
    python: &str,
    config_dir: &str,
    consent: bool,
) -> Result<SavedConnection, String> {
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

/// The sign-in form. `on_linked` runs on the main thread with the saved
/// link after the form validates and persists it -- manually or through
/// the isolated browser flow.
pub struct SignIn {
    page: gtk4::Box,
    python_entry: gtk4::Entry,
    folder_entry: gtk4::Entry,
    consent: gtk4::CheckButton,
    connect: gtk4::Button,
    browser: gtk4::Button,
    cancel: gtk4::Button,
    status: gtk4::Label,
    error: gtk4::Label,
}

impl SignIn {
    pub fn build(on_linked: impl Fn(SavedConnection) + 'static) -> Self {
        let page = gtk4::Box::new(gtk4::Orientation::Vertical, 12);
        page.set_margin_start(24);
        page.set_margin_end(24);
        page.set_margin_top(24);
        page.set_halign(gtk4::Align::Center);
        page.set_valign(gtk4::Align::Center);

        let title = gtk4::Label::new(Some("Sign in to Muse"));
        title.add_css_class("title-1");
        page.append(&title);

        let hint = gtk4::Label::new(Some(
            "The app finds your Python automatically; pick a private session folder. The app's own folder already qualifies.",
        ));
        hint.set_wrap(true);
        page.append(&hint);

        let python_entry = gtk4::Entry::new();
        if let Some(detected) = super::session::detect_python() {
            python_entry.set_text(&detected.display().to_string());
        }
        python_entry.set_placeholder_text(Some("Python interpreter"));
        crate::widget::describe(&python_entry, "Python interpreter");
        page.append(&python_entry);

        let folder_entry = gtk4::Entry::new();
        folder_entry.set_placeholder_text(Some("Session folder"));
        crate::widget::describe(&folder_entry, "Session folder");
        if let Some(default) = account_dir() {
            folder_entry.set_text(&default.display().to_string());
        }
        page.append(&folder_entry);

        let consent = gtk4::CheckButton::with_label(
            "I approve this app using my Muse session from this folder.",
        );
        page.append(&consent);

        let connect = gtk4::Button::with_label("Connect");
        connect.add_css_class("suggested-action");
        page.append(&connect);

        let browser = gtk4::Button::with_label("Sign in with browser");
        page.append(&browser);

        let status = gtk4::Label::new(None);
        status.set_wrap(true);
        page.append(&status);

        let cancel = gtk4::Button::with_label("Cancel sign-in");
        cancel.set_visible(false);
        page.append(&cancel);

        let error = gtk4::Label::new(None);
        error.set_wrap(true);
        error.add_css_class("error");
        page.append(&error);

        let form = Self {
            page,
            python_entry,
            folder_entry,
            consent,
            connect,
            browser: browser.clone(),
            cancel: cancel.clone(),
            status: status.clone(),
            error,
        };
        let on_linked = std::rc::Rc::new(on_linked);
        let python = form.python_entry.clone();
        let folder = form.folder_entry.clone();
        let consent_box = form.consent.clone();
        let error_label = form.error.clone();
        let browser_btn = form.browser.clone();
        let cancel_btn = form.cancel.clone();
        let status_label = form.status.clone();
        let linked = on_linked.clone();
        let current: std::rc::Rc<
            std::cell::RefCell<Option<std::sync::Arc<super::login::Cancellation>>>,
        > = std::rc::Rc::new(std::cell::RefCell::new(None));
        cancel_btn.connect_clicked({
            let current = current.clone();
            move |_| {
                if let Some(flow) = current.borrow().as_ref() {
                    flow.cancel();
                }
            }
        });
        browser_btn.connect_clicked({
            let consent_box = consent_box.clone();
            let error_label = error_label.clone();
            let browser_btn = browser_btn.clone();
            let cancel_btn = cancel_btn.clone();
            let status_label = status_label.clone();
            let linked = linked.clone();
            let current = current.clone();
            move |_| {
                if !consent_box.is_active() {
                    error_label.set_text(
                        "Tick the consent box first: the app may only use the session you approve.",
                    );
                    return;
                }
                let python_path = std::path::PathBuf::from(python.text().to_string());
                if !python_path.is_absolute() || !python_path.is_file() {
                    error_label.set_text(
                        "No interpreter at that path. Enter the Python the bridge setup printed.",
                    );
                    return;
                }
                let folder_path = std::path::PathBuf::from(folder.text().to_string());
                if !folder_path.is_absolute() {
                    error_label.set_text("The session folder path must be absolute.");
                    return;
                }
                error_label.set_text("");
                status_label
                    .set_text("Opening the isolated browser — sign in there, then return here.");
                browser_btn.set_sensitive(false);
                cancel_btn.set_visible(true);
                let cancellation = std::sync::Arc::new(super::login::Cancellation::default());
                *current.borrow_mut() = Some(cancellation.clone());
                let script = super::session::bridge_script("muse_account_login.py");
                // The worker owns only Send data (paths, the script, the
                // cancellation); every widget stays on the main thread and
                // is touched only from the poll callback below.
                let (done_tx, done_rx) =
                    std::sync::mpsc::channel::<Result<super::session::SavedConnection, String>>();
                std::thread::spawn(move || {
                    let outcome = super::login::run_sign_in(
                        &python_path,
                        &script,
                        &folder_path,
                        &cancellation,
                    );
                    let saved = outcome.map(|()| super::session::SavedConnection {
                        python: python_path,
                        config_dir: folder_path,
                        consent: true,
                    });
                    let _ = done_tx.send(saved);
                });
                // Read on the windows' cadence: an idle source would spin a
                // core.
                gtk4::glib::timeout_add_local(ANSWER_POLL, {
                    let browser_btn = browser_btn.clone();
                    let cancel_btn = cancel_btn.clone();
                    let status_label = status_label.clone();
                    let error_label = error_label.clone();
                    let linked = linked.clone();
                    move || {
                        let answer = match done_rx.try_recv() {
                            Ok(answer) => answer,
                            Err(std::sync::mpsc::TryRecvError::Empty) => {
                                return gtk4::glib::ControlFlow::Continue;
                            }
                            Err(std::sync::mpsc::TryRecvError::Disconnected) => {
                                browser_btn.set_sensitive(true);
                                cancel_btn.set_visible(false);
                                status_label.set_text("");
                                error_label
                                    .set_text("The sign-in helper stopped without answering.");
                                return gtk4::glib::ControlFlow::Break;
                            }
                        };
                        browser_btn.set_sensitive(true);
                        cancel_btn.set_visible(false);
                        status_label.set_text("");
                        match answer {
                            Ok(link) => {
                                let Some(dir) = super::session::account_dir() else {
                                    error_label.set_text("No config home to save the link into.");
                                    return gtk4::glib::ControlFlow::Break;
                                };
                                match super::session::save_saved_connection_in(&dir, &link) {
                                    Ok(()) => linked(link),
                                    Err(message) => error_label.set_text(&message),
                                }
                            }
                            Err(message) => error_label.set_text(&message),
                        }
                        gtk4::glib::ControlFlow::Break
                    }
                });
            }
        });
        let python = form.python_entry.clone();
        let folder = form.folder_entry.clone();
        let consent_box = form.consent.clone();
        let error_label = form.error.clone();
        let linked = on_linked.clone();
        form.connect.connect_clicked(move |_| {
            match validate_link(&python.text(), &folder.text(), consent_box.is_active()) {
                Ok(link) => {
                    let Some(dir) = account_dir() else {
                        error_label.set_text("No config home to save the link into.");
                        return;
                    };
                    match save_saved_connection_in(&dir, &link) {
                        Ok(()) => linked(link),
                        Err(message) => error_label.set_text(&message),
                    }
                }
                Err(message) => error_label.set_text(&message),
            }
        });
        form
    }

    pub fn widget(&self) -> &gtk4::Box {
        &self.page
    }

    /// The sentence the form opens with, when a saved link's folder was
    /// skipped because it is not private: the same sentence the page paints,
    /// set once the labels exist rather than in the constructor.
    pub fn show_error(&self, message: &str) {
        self.error.set_text(message);
    }
}

#[cfg(test)]
mod tests {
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
