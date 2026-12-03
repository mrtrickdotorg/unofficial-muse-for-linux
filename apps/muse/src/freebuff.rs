//! The Freebuff handoff.
//!
//! Freebuff's free tier may only be used through Freebuff's own products: its
//! terms forbid reaching the service from a third-party client, and the service
//! refuses such a client outright. So nothing here sends a Muse turn to
//! Freebuff, reads a Freebuff page, or touches a Freebuff credential. The app
//! opens Freebuff's own surface -- the installed Freebuff Desktop when the
//! desktop environment knows it, and `freebuff.com/chat` in the reader's own
//! browser otherwise -- and says which one it opened.
//!
//! The in-app browser window is deliberately not used: it would be a second
//! browser profile with its own sign-in, and Google refuses OAuth in an
//! embedded user agent. The reader's browser already holds their session.

use gtk4::gio;
use gtk4::gio::prelude::AppInfoExt;

/// Freebuff's own free chat surface.
pub(crate) const CHAT_URL: &str = "https://freebuff.com/chat";

/// The card's words live here, beside the answer they describe, so the native
/// page and the shell print one string rather than two that can drift.
pub(crate) const CARD_TITLE: &str = "Freebuff";
pub(crate) const CARD_NOTE: &str = "Freebuff's free tier runs inside Freebuff's own product, so this card opens it rather than routing Muse turns to it. The conversation stays in Freebuff, and Muse's model picker above stays Muse-only.";
pub(crate) const BUTTON_LABEL: &str = "Open Freebuff chat";

/// One application the desktop environment offers, as the choice needs it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Candidate {
    pub desktop_id: String,
    pub name: String,
}

/// Where the handoff goes.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Target {
    /// The installed Freebuff Desktop, named by the desktop entry that carries
    /// it: the press launches that entry, never a guessed executable path.
    Desktop(String),
    /// `freebuff.com/chat` in the reader's own browser.
    Browser,
}

impl Target {
    /// The word the page reads back: which product was opened.
    pub(crate) fn at(&self) -> &'static str {
        match self {
            Self::Desktop(_) => "desktop",
            Self::Browser => "browser",
        }
    }
}

/// The installed Freebuff Desktop's entry, or the browser.
///
/// The rule is the desktop entry's own identity: an id or name that carries
/// `freebuff` in the shape its installer writes (`@codebuff/freebuff-desktop`
/// and the name `Freebuff`), sorted so two installs answer the same way every
/// time. This app's own entry, and anything merely mentioning a model, is never
/// a candidate.
pub(crate) fn choose(candidates: &[Candidate]) -> Target {
    let mut matches: Vec<&Candidate> = candidates
        .iter()
        .filter(|candidate| candidate.desktop_id.ends_with(".desktop"))
        .filter(|candidate| {
            let id = candidate.desktop_id.to_ascii_lowercase();
            let name = candidate.name.to_ascii_lowercase();
            !id.contains("muse")
                && (id.contains("freebuff-desktop")
                    || name == "freebuff"
                    || name.starts_with("freebuff desktop"))
        })
        .collect();
    matches.sort_by(|left, right| left.desktop_id.cmp(&right.desktop_id));
    match matches.first() {
        Some(candidate) => Target::Desktop(candidate.desktop_id.clone()),
        None => Target::Browser,
    }
}

/// The card's press: pick the product, open it, and answer with what happened.
///
/// The answer is the whole reply the page paints -- `ok`, which product
/// (`where`), and the app's own sentence -- so neither surface invents words.
/// Under `cfg(test)` the press records its choice and launches nothing: a test
/// round must never open a browser on the seat running it.
pub(crate) fn open() -> serde_json::Value {
    let target = choose(&candidates());
    let (target, opened) = if cfg!(test) {
        (target, true)
    } else {
        launch(target)
    };
    reply(&target, opened)
}

/// Every application the desktop environment would show, as the choice needs it.
fn candidates() -> Vec<Candidate> {
    gio::AppInfo::all()
        .into_iter()
        .filter(|app| app.should_show())
        .filter_map(|app| {
            Some(Candidate {
                // `id` is the desktop entry's id ("/usr/share/applications/
                // x.desktop" minus the prefix), the handle the press launches.
                desktop_id: app.id()?.to_string(),
                name: app.name().to_string(),
            })
        })
        .collect()
}

/// Open the chosen product; a Desktop entry that will not launch falls back to
/// the browser rather than leaving the press with nothing.
fn launch(target: Target) -> (Target, bool) {
    if let Target::Desktop(id) = &target {
        let entry = gio::AppInfo::all()
            .into_iter()
            .find(|app| app.id().as_deref() == Some(id.as_str()));
        if let Some(entry) = entry
            && entry.launch(&[], None::<&gio::AppLaunchContext>).is_ok()
        {
            return (target, true);
        }
    }
    let opened =
        gio::AppInfo::launch_default_for_uri(CHAT_URL, None::<&gio::AppLaunchContext>).is_ok();
    (Target::Browser, opened)
}

/// The sentence the page paints, and the refusal it paints when nothing opened.
fn reply(target: &Target, opened: bool) -> serde_json::Value {
    let sentence = sentence(target, opened);
    serde_json::json!({
        "ok": opened,
        "where": target.at(),
        "sentence": sentence,
        "error": sentence,
    })
}

fn sentence(target: &Target, opened: bool) -> &'static str {
    match (target, opened) {
        (Target::Desktop(_), true) => "Opened Freebuff Desktop.",
        (Target::Desktop(_), false) => {
            "Freebuff Desktop would not open; freebuff.com/chat is in your browser."
        }
        (Target::Browser, true) => "Opened freebuff.com/chat in your browser.",
        (Target::Browser, false) => "No browser would open; freebuff.com/chat is the address.",
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn candidate(desktop_id: &str, name: &str) -> Candidate {
        Candidate {
            desktop_id: desktop_id.to_owned(),
            name: name.to_owned(),
        }
    }

    #[test]
    fn prefers_the_installed_freebuff_desktop() {
        let entries = [
            candidate("firefox.desktop", "Firefox"),
            candidate("@codebuff/freebuff-desktop.desktop", "Freebuff"),
            candidate("org.gnome.Nautilus.desktop", "Files"),
        ];
        assert_eq!(
            choose(&entries),
            Target::Desktop("@codebuff/freebuff-desktop.desktop".into())
        );
    }

    #[test]
    fn falls_back_to_the_browser_without_an_entry() {
        assert_eq!(choose(&[]), Target::Browser);
        let entries = [
            candidate("firefox.desktop", "Firefox"),
            candidate("chromium.desktop", "Chromium"),
        ];
        assert_eq!(choose(&entries), Target::Browser);
    }

    #[test]
    fn never_takes_this_app_or_a_name_without_its_entry() {
        let entries = [
            candidate("org.kythos.MuseLinux.desktop", "Freebuff Muse"),
            candidate("freebuff", "Freebuff"),
        ];
        assert_eq!(choose(&entries), Target::Browser);
    }

    #[test]
    fn the_card_names_freebuff_and_the_official_address() {
        assert_eq!(CHAT_URL, "https://freebuff.com/chat");
        assert!(CARD_NOTE.contains("Freebuff"));
        assert!(CARD_NOTE.contains("stays in Freebuff"));
        assert_eq!(CARD_TITLE, "Freebuff");
        assert!(BUTTON_LABEL.contains("Freebuff"));
    }

    #[test]
    fn the_press_answers_which_product_it_opened() {
        let reply = open();
        assert_eq!(reply["ok"], serde_json::json!(true));
        assert!(
            matches!(reply["where"].as_str(), Some("desktop") | Some("browser")),
            "the answer names the product, got {reply}"
        );
        // The sentence names the product it opened: the Desktop app by name,
        // or the address when the reader's browser took it.
        assert!(
            reply["sentence"].as_str().is_some_and(
                |line| line.contains("Freebuff Desktop") || line.contains("freebuff.com/chat")
            ),
            "the answer carries the app's own sentence, got {reply}"
        );
        // A test round must never have launched anything: `open` records under
        // cfg(test), and the sentence still describes what it would have done.
        assert!(sentence(&Target::Browser, true).contains("freebuff.com/chat"));
        assert!(sentence(&Target::Desktop("x.desktop".into()), false).contains("would not open"));
    }
}
