//! Computer control: the XDG RemoteDesktop portal, surfaced.
//!
//! `muse-desktop` owns the protocol -- consent, the session lifecycle, the
//! granted-device mask and the typed input methods. This module owns the one
//! session the app may hold at a time, the sentences the Computer page paints,
//! and nothing else.
//!
//! Consent is the portal's dialog on every grant: the page cannot pre-approve
//! anything, input is refused by the crate until `Start` has succeeded, and a
//! device family the user did not tick stays refused afterwards. There is no
//! capture loop and no persistence; a screenshot is one portal request and is
//! served to the page as a data URL, never written to disk.

use std::cell::RefCell;

use muse_desktop::{
    BusEndpoint, DesktopError, DesktopPortal, REMOTE_DEVICE_KEYBOARD, REMOTE_DEVICE_POINTER,
    RemoteDesktopSession, Screenshot,
};

thread_local! {
    /// The session and what the page last saw. Thread-local because the
    /// session belongs to the window that asked for it, and every command is
    /// answered on that window's loop.
    static HELD: RefCell<Held> = RefCell::new(Held::default());
}

#[derive(Default)]
struct Held {
    /// The live session, if the portal granted one and it has not stopped.
    session: Option<RemoteDesktopSession>,
    /// The device mask `Start` actually granted (0 when there is no session).
    granted: u32,
    /// A portal request is out and its dialog is up: a second press would ask
    /// the desktop for a second session it cannot answer.
    pending: bool,
    /// The sentence the page paints under its controls.
    sentence: String,
    /// The last screenshot, as a `data:` URL the page can paint directly.
    shot: Option<Shot>,
}

#[derive(Default)]
struct Shot {
    width: u32,
    height: u32,
    png: String,
}

/// The session bus this seat exposes, if it has one. A seat without a bus, or
/// with a `XDG_RUNTIME_DIR` that has no `bus` socket, cannot be controlled at
/// all: the page says so instead of offering a button that cannot work.
fn session_bus() -> Option<BusEndpoint> {
    let dir = std::env::var("XDG_RUNTIME_DIR")
        .ok()
        .filter(|dir| !dir.is_empty())?;
    let path = format!("{dir}/bus");
    std::path::Path::new(&path)
        .exists()
        .then(|| BusEndpoint::unix_socket(&path))
}

/// A token the portal accepts: 1-255 chars of `[A-Za-z0-9_]`, embedded in a
/// request path. Time-derived, unique per request; never logged.
fn token(prefix: &str) -> String {
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|elapsed| elapsed.as_nanos())
        .unwrap_or(0);
    format!("{prefix}_{nanos:x}")
}

/// One portal failure as the sentence the page paints. The crate's own words
/// are carried for the transport and refusal cases; a cancel is the user's
/// answer, not an error to shout about.
fn sentence(failure: &DesktopError) -> String {
    match failure {
        DesktopError::Cancelled => {
            "The portal's request was dismissed, so nothing is controlled.".to_string()
        }
        DesktopError::PermissionDenied => {
            "The desktop refused the portal request, so nothing is controlled.".to_string()
        }
        DesktopError::UnsupportedPortal(reason) => {
            format!("This desktop does not offer that portal request: {reason}")
        }
        DesktopError::TooLarge => "That screenshot is larger than the portal budget.".to_string(),
        DesktopError::Transport(reason) => format!("The portal connection failed: {reason}"),
        DesktopError::InvalidArgument(reason) => format!("That input was refused: {reason}"),
    }
}

/// Base64 the page can put in a `data:` URL. The crate has no encoder
/// dependency and this module adds none.
fn base64(bytes: &[u8]) -> String {
    const ALPHABET: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(bytes.len().div_ceil(3) * 4);
    for chunk in bytes.chunks(3) {
        let b = [
            chunk[0],
            *chunk.get(1).unwrap_or(&0),
            *chunk.get(2).unwrap_or(&0),
        ];
        let n = (u32::from(b[0]) << 16) | (u32::from(b[1]) << 8) | u32::from(b[2]);
        for shift in [18u32, 12, 6, 0] {
            out.push(char::from(ALPHABET[((n >> shift) & 0x3f) as usize]));
        }
        // The tail's padding is what tells a decoder those bytes are absent:
        // the characters the missing bytes would have made are dropped, then
        // the same number of `=` are appended.
        let tail = 3 - chunk.len();
        for _ in 0..tail {
            out.pop();
        }
        for _ in 0..tail {
            out.push('=');
        }
    }
    out
}

/// What the Computer page paints: whether a session is held, which device
/// families the portal granted, the last sentence, and the last screenshot.
pub(crate) fn snapshot() -> serde_json::Value {
    HELD.with(|held| {
        let held = held.borrow();
        serde_json::json!({
            "ok": true,
            "granted": held.session.is_some(),
            "pending": held.pending,
            "devices": held.granted,
            "pointer": held.granted & REMOTE_DEVICE_POINTER != 0,
            "keyboard": held.granted & REMOTE_DEVICE_KEYBOARD != 0,
            "bus": session_bus().is_some(),
            "sentence": held.sentence,
            "shot": held.shot.as_ref().map(|shot| serde_json::json!({
                "width": shot.width,
                "height": shot.height,
                "png": shot.png,
            })),
        })
    })
}

/// Grant, through the portal's own dialog, one session with pointer and
/// keyboard. The command answers at once with "asking": the portal's dialog
/// is the user's to answer, and the window must keep painting while it is up.
/// The request runs on a worker, and its answer lands back on the app's loop
/// (see `land`), where the session lives and where the page is told to read
/// again.
pub(crate) fn start() -> serde_json::Value {
    let Some(bus) = session_bus() else {
        let line = "This session has no desktop bus, so the portal cannot be asked.".to_string();
        HELD.with(|held| held.borrow_mut().sentence = line);
        return snapshot();
    };
    if !begin() {
        return snapshot();
    }
    std::thread::spawn(move || {
        // The page has no window handle to hand the portal; an empty parent is
        // the documented way to say "no parent". The dialog is the portal's own.
        let started = DesktopPortal::start_remote_desktop_via(
            &bus,
            &token("muse_handle"),
            &token("muse_session"),
            "",
            REMOTE_DEVICE_KEYBOARD | REMOTE_DEVICE_POINTER,
        );
        // The session and the held state belong to the app's loop: hand the
        // answer there rather than touching either from this worker. The page
        // is told in the same breath, so its repaint is the decision arriving.
        let _ = gtk4::glib::MainContext::default().invoke(move || {
            land(started);
            crate::web_shell::page_changed("computer");
        });
    });
    snapshot()
}

/// Mark the request as out. `false` means one is already asking: a second
/// press is refused in words rather than answered with a second dialog.
fn begin() -> bool {
    HELD.with(|held| {
        let mut held = held.borrow_mut();
        if held.pending {
            held.sentence = "The portal is already asking for permission.".to_string();
            return false;
        }
        held.pending = true;
        held.sentence = "The portal is asking for permission…".to_string();
        true
    })
}

/// The portal's answer, applied on the app's loop: it clears the pending flag
/// either way, stops a session it replaces, and keeps the app's own sentence
/// for the page.
fn land(started: Result<RemoteDesktopSession, DesktopError>) {
    HELD.with(|held| {
        let mut held = held.borrow_mut();
        held.pending = false;
        if let Some(mut previous) = held.session.take() {
            let _ = previous.stop();
        }
        held.granted = 0;
        match started {
            Ok(session) => {
                held.granted = session.granted_devices();
                let mut parts = Vec::new();
                if held.granted & REMOTE_DEVICE_POINTER != 0 {
                    parts.push("pointer");
                }
                if held.granted & REMOTE_DEVICE_KEYBOARD != 0 {
                    parts.push("keyboard");
                }
                held.sentence = if parts.is_empty() {
                    "The portal granted a session with no devices.".to_string()
                } else {
                    format!("The portal granted {}.", parts.join(" and "))
                };
                held.session = Some(session);
            }
            Err(failure) => held.sentence = sentence(&failure),
        }
    });
}

/// One input call against the held session, or the sentence saying why there
/// is none. Every portal failure lands in `sentence`, so the page repeats the
/// app's words rather than inventing its own.
fn apply(what: &str, run: impl FnOnce(&mut RemoteDesktopSession) -> Result<(), DesktopError>) {
    HELD.with(|held| {
        let mut held = held.borrow_mut();
        let Some(session) = held.session.as_mut() else {
            held.sentence = "No computer-control session is granted yet.".to_string();
            return;
        };
        match run(session) {
            Ok(()) => held.sentence = format!("Sent {what}."),
            Err(failure) => held.sentence = sentence(&failure),
        }
    });
}

/// Pointer motion, relative to where the pointer is now, as the portal's
/// RemoteDesktop semantics define it.
pub(crate) fn pointer(dx: f64, dy: f64) -> serde_json::Value {
    apply("a pointer motion", |session| session.pointer_motion(dx, dy));
    snapshot()
}

/// A pointer button press or release: `state` 1 is pressed, anything else is
/// released, which is the portal's own boolean.
pub(crate) fn button(button: i32, state: u32) -> serde_json::Value {
    apply("a pointer button", |session| {
        session.pointer_button(button, state)
    });
    snapshot()
}

/// A keyboard keysym, pressed then released: a keypress, not a held key.
pub(crate) fn key(keysym: i32) -> serde_json::Value {
    apply("a key press", |session| {
        session.keyboard_keysym(keysym, 1)?;
        session.keyboard_keysym(keysym, 0)
    });
    snapshot()
}

/// One screenshot through the portal's Screenshot request, painted as a data
/// URL. The bytes are the portal's PNG; the crate has already refused anything
/// over its budget or with a non-`file:` URI.
pub(crate) fn screenshot() -> serde_json::Value {
    let Some(bus) = session_bus() else {
        HELD.with(|held| {
            held.borrow_mut().sentence =
                "This session has no desktop bus, so no screenshot can be taken.".to_string()
        });
        return snapshot();
    };
    match DesktopPortal::screenshot_via(&bus, &token("muse_shot")) {
        Ok(Screenshot {
            width,
            height,
            bytes,
            ..
        }) => {
            let png = format!("data:image/png;base64,{}", base64(&bytes));
            HELD.with(|held| {
                let mut held = held.borrow_mut();
                held.shot = Some(Shot { width, height, png });
                held.sentence = format!("Screen captured at {width}×{height}.");
            });
        }
        Err(failure) => HELD.with(|held| held.borrow_mut().sentence = sentence(&failure)),
    }
    snapshot()
}

/// End the session: the portal's `Session.Close`, then the page's note.
pub(crate) fn stop() -> serde_json::Value {
    HELD.with(|held| {
        let mut held = held.borrow_mut();
        match held.session.take() {
            Some(mut session) => {
                held.granted = 0;
                held.sentence = match session.stop() {
                    Ok(()) => "The session is closed; no input can be sent.".to_string(),
                    Err(failure) => sentence(&failure),
                };
            }
            None => held.sentence = "No computer-control session is granted.".to_string(),
        }
    });
    snapshot()
}

#[cfg(test)]
mod tests {
    use super::{base64, begin, button, key, land, pointer, snapshot, stop, token};

    /// Without a grant the page is told so, and nothing is sent: the input
    /// commands answer with the held state instead of dialing.
    #[test]
    fn input_before_a_grant_is_refused_in_words() {
        let answer = pointer(10.0, 0.0);
        assert_eq!(answer["ok"], true);
        assert_eq!(answer["granted"], false);
        assert_eq!(answer["pointer"], false);
        assert_eq!(
            answer["sentence"],
            "No computer-control session is granted yet."
        );
        assert_eq!(button(1, 1)["granted"], false);
        assert_eq!(key(0xff0d)["granted"], false);
    }

    /// A snapshot is answerable at any time: it carries the bus question, not a
    /// portal call.
    #[test]
    fn a_snapshot_is_pure_state() {
        let held = snapshot();
        assert_eq!(held["ok"], true);
        assert_eq!(held["devices"], 0);
        assert!(held["shot"].is_null());
        assert!(held["bus"].is_boolean());
    }

    /// One request at a time: while the dialog is up a second press is refused
    /// in words, and the answer clears the wait however it ends.
    #[test]
    fn a_request_waits_and_its_answer_clears_the_wait() {
        assert!(begin());
        let asking = snapshot();
        assert_eq!(asking["pending"], true);
        assert_eq!(asking["sentence"], "The portal is asking for permission…");

        assert!(!begin());
        assert_eq!(
            snapshot()["sentence"],
            "The portal is already asking for permission."
        );

        land(Err(muse_desktop::DesktopError::Cancelled));
        let answered = snapshot();
        assert_eq!(answered["pending"], false);
        assert_eq!(answered["granted"], false);
        assert_eq!(
            answered["sentence"],
            "The portal's request was dismissed, so nothing is controlled."
        );
    }

    /// Stopping what was never granted is a sentence, not a failure.
    #[test]
    fn stopping_nothing_says_so() {
        let answer = stop();
        assert_eq!(answer["granted"], false);
        assert_eq!(
            answer["sentence"],
            "No computer-control session is granted."
        );
    }

    #[test]
    fn base64_pads_the_tail() {
        assert_eq!(base64(b""), "");
        assert_eq!(base64(b"f"), "Zg==");
        assert_eq!(base64(b"fo"), "Zm8=");
        assert_eq!(base64(b"foo"), "Zm9v");
        assert_eq!(base64(b"foobar"), "Zm9vYmFy");
    }

    /// The portal accepts only `[A-Za-z0-9_]` in a request path, and tokens
    /// differ between requests on the same seat.
    #[test]
    fn tokens_are_portal_legal_and_distinct() {
        let first = token("muse_handle");
        let second = token("muse_handle");
        assert!(first.starts_with("muse_handle_"));
        assert!(first.chars().all(|c| c.is_ascii_alphanumeric() || c == '_'));
        assert_ne!(first, second);
        assert!(first.len() <= 255);
    }
}
