//! The Freebuff handoff.
//!
//! Freebuff's free tier may only be used through Freebuff's own products: its
//! terms forbid reaching the service from a third-party client, and the service
//! refuses such a client outright. So nothing here sends a Muse turn to
//! Freebuff, reads a Freebuff page, or touches a Freebuff credential. The app
//! opens Freebuff's own surface -- the installed Freebuff Desktop when the
//! desktop environment knows it, then an AppImage the reader already has on
//! disk (Freebuff's Linux download registers no desktop entry, so this is the
//! usual case), and `freebuff.com/chat` in the reader's own browser otherwise
//! -- and says which one it opened.
//!
//! The in-app browser window is deliberately not used: it would be a second
//! browser profile with its own sign-in, and Google refuses OAuth in an
//! embedded user agent. The reader's browser already holds their session.

use gio::prelude::AppInfoExt;
use std::path::{Path, PathBuf};

/// Freebuff's own free chat surface.
pub(crate) const CHAT_URL: &str = "https://freebuff.com/chat";

/// The card's words live here, beside the answer they describe, so the native
/// page and the shell print one string rather than two that can drift.
#[cfg(test)]
pub(crate) const CARD_TITLE: &str = "Freebuff";
pub(crate) const CARD_NOTE: &str = "Freebuff's free tier runs inside Freebuff's own product, so this card opens it rather than routing Muse turns to it: Freebuff Desktop when your desktop knows it, a Freebuff AppImage it finds on disk, or freebuff.com/chat. The conversation stays in Freebuff, and Muse's model picker above stays Muse-only.";
#[cfg(test)]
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
    /// An AppImage the reader downloaded but never integrated: the file is its
    /// own launcher, run by the path the search found.
    AppImage(PathBuf),
    /// `freebuff.com/chat` in the reader's own browser.
    Browser,
}

impl Target {
    /// The word the page reads back: which product was opened.
    pub(crate) fn at(&self) -> &'static str {
        match self {
            Self::Desktop(_) => "desktop",
            Self::AppImage(_) => "appimage",
            Self::Browser => "browser",
        }
    }
}

/// The installed Freebuff Desktop, then an AppImage on disk, then the browser.
///
/// The first rule is the desktop entry's own identity: an id or name that
/// carries `freebuff` in the shape its installer writes
/// (`@codebuff/freebuff-desktop` and the name `Freebuff`), sorted so two
/// installs answer the same way every time. This app's own entry, and anything
/// merely mentioning a model, is never a candidate. Only when no entry exists
/// is an unintegrated AppImage taken -- Freebuff ships on Linux as one, and a
/// downloaded file registers no entry at all.
pub(crate) fn choose(candidates: &[Candidate], appimage: Option<&Path>) -> Target {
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
    if let Some(candidate) = matches.first() {
        return Target::Desktop(candidate.desktop_id.clone());
    }
    match appimage {
        Some(path) => Target::AppImage(path.to_path_buf()),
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
    let target = choose(&candidates(), find_appimage().as_deref());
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

/// Freebuff's Linux download is an AppImage, and running one from the browser's
/// download folder registers no entry anywhere -- so the search looks in the two
/// folders a download lands in. It is a short, flat check on purpose: guessing
/// further afield is how a press opens a copy nobody asked it to.
/// `$FREEBUFF_APPIMAGE` answers first when the reader keeps theirs elsewhere.
fn find_appimage() -> Option<PathBuf> {
    if let Some(named) = std::env::var_os("FREEBUFF_APPIMAGE") {
        let named = PathBuf::from(named);
        if is_appimage(&named) {
            return Some(named);
        }
    }
    let mut found = Vec::new();
    for dir in appimage_dirs() {
        scan_dir(&dir, &mut found);
    }
    pick_appimage(found)
}

/// The folders a download lands in: the file manager's default target and the
/// folder a reader files a portable app under. Nothing else -- a copy kept
/// somewhere unusual is named in `$FREEBUFF_APPIMAGE` instead of guessed at.
fn appimage_dirs() -> Vec<PathBuf> {
    let Some(home) = std::env::var_os("HOME") else {
        return Vec::new();
    };
    let home = PathBuf::from(home);
    vec![home.join("Applications"), home.join("Downloads")]
}

/// Collect the Freebuff AppImages sitting directly in `dir`. Flat on purpose:
/// a download lands here, and walking deeper guesses at installs nobody
/// described.
fn scan_dir(dir: &Path, found: &mut Vec<(PathBuf, std::time::SystemTime)>) {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        let Ok(meta) = entry.metadata() else {
            continue;
        };
        if !meta.is_file() {
            continue;
        }
        // The same rule the named path gets: named like Freebuff's AppImage,
        // a regular file, and executable. A file without its executable bit is
        // not a launcher, however it is named.
        if !is_appimage(&path) {
            continue;
        }
        let Ok(seen) = meta.modified() else {
            continue;
        };
        found.push((path, seen));
    }
}

/// A file name an unintegrated Freebuff Desktop ships under: an AppImage whose
/// name carries the product, case aside.
fn looks_like_freebuff_appimage(name: &str) -> bool {
    let lower = name.to_ascii_lowercase();
    lower.ends_with(".appimage") && lower.contains("freebuff")
}

/// A file the press can actually run: named like Freebuff's AppImage, a regular
/// file, and executable.
fn is_appimage(path: &Path) -> bool {
    let Some(name) = path.file_name().and_then(|name| name.to_str()) else {
        return false;
    };
    if !looks_like_freebuff_appimage(name) {
        return false;
    }
    let Ok(meta) = std::fs::metadata(path) else {
        return false;
    };
    if !meta.is_file() {
        return false;
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        meta.permissions().mode() & 0o111 != 0
    }
    #[cfg(not(unix))]
    {
        true
    }
}

/// The newest AppImage found, with the path as the tie-break so two files
/// stamped in the same second still answer the same way every time.
fn pick_appimage(mut found: Vec<(PathBuf, std::time::SystemTime)>) -> Option<PathBuf> {
    found.sort_by(|left, right| right.1.cmp(&left.1).then_with(|| left.0.cmp(&right.0)));
    found.into_iter().next().map(|(path, _)| path)
}

/// Open the chosen product; a Desktop entry or AppImage that will not launch
/// falls back to the browser rather than leaving the press with nothing.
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
    if let Target::AppImage(path) = &target {
        // The AppImage file is its own launcher: FUSE mounts it and runs the
        // app inside. It is spawned by path, never through a command string --
        // a name with a space is one path here, not two words -- with null
        // stdio so the child never inherits this process's pipes. The AppImage
        // variables are cleared for the same reason the updater clears them: a
        // child started from inside this bundle would otherwise load this
        // mount's libraries and die on startup. A copy with no FUSE, or one
        // that lost its executable bit after a copy, simply fails here and
        // falls through to the browser below.
        let started = std::process::Command::new(path)
            .stdin(std::process::Stdio::null())
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .env_remove("APPDIR")
            .env_remove("APPIMAGE")
            .env_remove("LD_LIBRARY_PATH")
            .spawn()
            .is_ok();
        if started {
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
        "sentence": sentence.clone(),
        "error": sentence,
    })
}

fn sentence(target: &Target, opened: bool) -> String {
    match (target, opened) {
        (Target::Desktop(_), true) => "Opened Freebuff Desktop.".to_owned(),
        (Target::Desktop(_), false) => {
            "Freebuff Desktop would not open; freebuff.com/chat is in your browser.".to_owned()
        }
        // The path is the point: a stale download reads as one in the answer,
        // instead of looking like the app ignored the reader.
        (Target::AppImage(path), true) => format!("Opened Freebuff from {}.", shown(path)),
        (Target::AppImage(path), false) => format!(
            "The Freebuff AppImage at {} would not open; freebuff.com/chat is in your browser.",
            shown(path)
        ),
        (Target::Browser, true) => "Opened freebuff.com/chat in your browser.".to_owned(),
        (Target::Browser, false) => {
            "No browser would open; freebuff.com/chat is the address.".to_owned()
        }
    }
}

/// A path as the sentence shows it: under the home directory it reads `~/…`, so
/// the answer names the file without a wall of directories.
fn shown(path: &Path) -> String {
    if let Some(home) = std::env::var_os("HOME") {
        let home = PathBuf::from(home);
        if let Ok(rest) = path.strip_prefix(&home) {
            return format!("~/{}", rest.display());
        }
    }
    path.display().to_string()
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
            choose(&entries, None),
            Target::Desktop("@codebuff/freebuff-desktop.desktop".into())
        );
    }

    #[test]
    fn falls_back_to_the_browser_without_an_entry() {
        assert_eq!(choose(&[], None), Target::Browser);
        let entries = [
            candidate("firefox.desktop", "Firefox"),
            candidate("chromium.desktop", "Chromium"),
        ];
        assert_eq!(choose(&entries, None), Target::Browser);
    }

    #[test]
    fn never_takes_this_app_or_a_name_without_its_entry() {
        let entries = [
            candidate("org.kythos.MuseLinux.desktop", "Freebuff Muse"),
            candidate("freebuff", "Freebuff"),
        ];
        assert_eq!(choose(&entries, None), Target::Browser);
    }

    /// The rule the download path needs: an AppImage with no desktop entry is
    /// still Freebuff Desktop, and the entry -- when there is one -- outranks it.
    #[test]
    fn an_unintegrated_appimage_is_taken_after_the_desktop_entry() {
        let image = Path::new("/home/reader/Downloads/Freebuff-Desktop-0.9.4.AppImage");
        assert_eq!(
            choose(&[], Some(image)),
            Target::AppImage(image.to_path_buf())
        );
        let entries = [candidate("@codebuff/freebuff-desktop.desktop", "Freebuff")];
        assert_eq!(
            choose(&entries, Some(image)),
            Target::Desktop("@codebuff/freebuff-desktop.desktop".into())
        );
        // The press names the product it opened, and the AppImage has a word.
        assert_eq!(Target::AppImage(image.to_path_buf()).at(), "appimage");
        assert!(
            sentence(&Target::AppImage(image.to_path_buf()), true)
                .contains("Freebuff-Desktop-0.9.4.AppImage")
        );
        assert!(
            sentence(&Target::AppImage(image.to_path_buf()), false).contains("freebuff.com/chat")
        );
    }

    #[test]
    fn only_the_product_s_own_appimage_name_counts() {
        assert!(looks_like_freebuff_appimage(
            "Freebuff-Desktop-0.9.4.AppImage"
        ));
        assert!(looks_like_freebuff_appimage("freebuff.appimage"));
        assert!(!looks_like_freebuff_appimage(
            "unofficial-muse-for-linux-x86_64.AppImage"
        ));
        assert!(!looks_like_freebuff_appimage("Freebuff.desktop"));
        assert!(!looks_like_freebuff_appimage("Freebuff.AppImage.part"));
        assert!(!looks_like_freebuff_appimage("freebuff-notes.txt"));
    }

    #[test]
    fn the_newest_appimage_wins_and_ties_answer_the_same_way() {
        let old = (
            PathBuf::from("/home/reader/Downloads/Freebuff-0.8.AppImage"),
            std::time::SystemTime::UNIX_EPOCH + std::time::Duration::from_secs(10),
        );
        let new = (
            PathBuf::from("/home/reader/Applications/Freebuff-0.9.AppImage"),
            std::time::SystemTime::UNIX_EPOCH + std::time::Duration::from_secs(20),
        );
        assert_eq!(
            pick_appimage(vec![old.clone(), new.clone()]),
            Some(new.0.clone())
        );
        let b = (
            PathBuf::from("/home/reader/Downloads/b-Freebuff.AppImage"),
            std::time::SystemTime::UNIX_EPOCH,
        );
        let a = (
            PathBuf::from("/home/reader/Downloads/a-Freebuff.AppImage"),
            std::time::SystemTime::UNIX_EPOCH,
        );
        assert_eq!(pick_appimage(vec![b, a.clone()]), Some(a.0.clone()));
        assert_eq!(pick_appimage(vec![]), None);
    }

    /// The scan applies the same rule as the named path: a file without its
    /// executable bit is not a launcher, and a name with a space is still one
    /// file.
    #[cfg(unix)]
    #[test]
    fn the_scan_skips_an_appimage_that_is_not_executable() {
        use std::os::unix::fs::PermissionsExt;
        let dir = std::env::temp_dir().join(format!("muse-freebuff-scan-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).expect("a temp dir to scan");
        let image = dir.join("Freebuff Desktop.AppImage");
        std::fs::write(&image, b"not really an appimage").expect("a file to judge");
        std::fs::set_permissions(&image, std::fs::Permissions::from_mode(0o644)).expect("chmod");
        assert!(!is_appimage(&image), "a plain file is not a launcher");
        let mut found = Vec::new();
        scan_dir(&dir, &mut found);
        assert!(
            found.is_empty(),
            "the scan took a file with no executable bit: {found:?}"
        );
        std::fs::set_permissions(&image, std::fs::Permissions::from_mode(0o755)).expect("chmod");
        assert!(is_appimage(&image));
        let mut found = Vec::new();
        scan_dir(&dir, &mut found);
        assert_eq!(found.len(), 1, "{found:?}");
        assert_eq!(found[0].0, image);
        // Flat: a copy in a subfolder is not this scan's business, however
        // executable it is.
        let nested = dir.join("old");
        std::fs::create_dir_all(&nested).expect("a subfolder");
        let nested_image = nested.join("Freebuff-0.1.AppImage");
        std::fs::write(&nested_image, b"an older copy").expect("write");
        std::fs::set_permissions(&nested_image, std::fs::Permissions::from_mode(0o755))
            .expect("chmod");
        let mut found = Vec::new();
        scan_dir(&dir, &mut found);
        assert_eq!(found.len(), 1, "the scan walked a subfolder: {found:?}");
        assert_eq!(found[0].0, image);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// The folder list is the contract the README documents: two folders, both
    /// where a download lands, and nothing guessed beyond them.
    #[test]
    fn the_search_stays_in_the_folders_a_download_lands_in() {
        let dirs = appimage_dirs();
        let named: Vec<String> = dirs
            .iter()
            .map(|dir| dir.to_string_lossy().into_owned())
            .collect();
        assert_eq!(dirs.len(), 2, "{named:?}");
        assert!(named.iter().any(|dir| dir.ends_with("Applications")));
        assert!(named.iter().any(|dir| dir.ends_with("Downloads")));
        for refused in ["/bin", "/.local/bin", "/AppImages", "/Desktop"] {
            assert!(
                !named.iter().any(|dir| dir.ends_with(refused)),
                "the search still looks in {refused}: {named:?}"
            );
        }
        assert!(!named.iter().any(|dir| dir == "/opt"), "{named:?}");
    }

    /// The answer names the file it opened, so a stale download reads as one
    /// instead of looking like the press was ignored.
    #[test]
    fn the_answer_names_the_file_it_opened() {
        let image = Path::new("/home/reader/Downloads/Freebuff-0.8.AppImage");
        let line = sentence(&Target::AppImage(image.to_path_buf()), true);
        assert!(line.contains("Freebuff-0.8.AppImage"), "got {line}");
        let missed = sentence(&Target::AppImage(image.to_path_buf()), false);
        assert!(missed.contains("Freebuff-0.8.AppImage"), "got {missed}");
        assert!(missed.contains("freebuff.com/chat"), "got {missed}");
        // Under the home directory the sentence reads `~/…`; elsewhere the
        // whole path, unchanged.
        if let Some(home) = std::env::var_os("HOME") {
            let under = PathBuf::from(home).join("Downloads/Freebuff-0.9.AppImage");
            assert_eq!(shown(&under), "~/Downloads/Freebuff-0.9.AppImage");
        }
        assert_eq!(
            shown(Path::new("/srv/apps/Freebuff.AppImage")),
            "/srv/apps/Freebuff.AppImage"
        );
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
            matches!(
                reply["where"].as_str(),
                Some("desktop") | Some("appimage") | Some("browser")
            ),
            "the answer names the product, got {reply}"
        );
        // The sentence names the product it opened: the Desktop app by name,
        // an AppImage, or the address when the reader's browser took it.
        assert!(
            reply["sentence"]
                .as_str()
                .is_some_and(|line| line.contains("Freebuff Desktop")
                    || line.contains("AppImage")
                    || line.contains("freebuff.com/chat")),
            "the answer carries the app's own sentence, got {reply}"
        );
        // A test round must never have launched anything: `open` records under
        // cfg(test), and the sentence still describes what it would have done.
        assert!(sentence(&Target::Browser, true).contains("freebuff.com/chat"));
        assert!(sentence(&Target::Desktop("x.desktop".into()), false).contains("would not open"));
    }
}
