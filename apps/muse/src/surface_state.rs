//! The surfaces' pure state, GTK-free.
//!
//! Everything the pages module held that names no widget and no widget
//! context: page copy, listings, caches, sentences and projections the React
//! pages read through the command layer. `pages` re-exports these names while
//! the renderer is deleted around them.

use crate::app::Chat;
use std::rc::Rc;

use crate::pages::{
    ACTIVITY_STORE, CONNECTOR_DETAIL, CONNECTOR_DISCONNECT_ARMED, CONNECTOR_STORE,
    CONNECTOR_WRITES, CUSTOM_DELETE_ARMED, FEED_SEARCH_STORE, HISTORY_CONTEXT, QUICK_SENDS,
    SETTINGS_VOICE_PAGE,
};
use std::time::Instant;

use muse_account::{ArtifactSummary, ListingItem, Schedule, ServiceListing, TaskRun};

/// The rail glyph for a page, if it has one: the bundled SVG name
/// backing the web-shaped menu. The book stands for Feed, the check
/// for Goals, shapes for Library — the web's glyphs land on the
/// sections they open. The rest live in the sidebar list only.
pub fn rail_glyph(page: &str) -> Option<&'static str> {
    match page {
        "chat" => Some("chat"),
        "search" => Some("search"),
        "feed" => Some("library"),
        "browser" => Some("shapes"),
        "computer" => Some("monitor"),
        "ideas" => Some("ideas"),
        "goals" => Some("tasks"),
        "library" => Some("shapes"),
        "memory" => Some("library"),
        "activity" => Some("monitor"),
        "connectors" => Some("shapes"),
        "calendar" => Some("tasks"),
        "mail" => Some("library"),
        "contacts" => Some("library"),
        "notes" => Some("library"),
        _ => None,
    }
}

/// Page names in sidebar order.
pub const PAGES: &[&str] = &[
    "chat",
    "threads",
    "tasks",
    "upcoming",
    "library",
    "feed",
    "browser",
    "search",
    "memory",
    "activity",
    "connectors",
    "calendar",
    "mail",
    "contacts",
    "notes",
    "ideas",
    "goals",
    "connections",
    "computer",
    "settings",
    "localhost",
];

/// Human titles for the sidebar rows.
pub fn title(name: &str) -> &str {
    match name {
        "chat" => "Chat",
        "threads" => "Threads",
        "tasks" => "Tasks",
        "upcoming" => "Upcoming",
        "library" => "Library",
        "feed" => "Feed",
        "browser" => "Browser",
        "computer" => "Computer",
        "localhost" => "Local host",
        "search" => "Search",
        "memory" => "Memory",
        "activity" => "Activity",
        "connectors" => "Connectors",
        "calendar" => "Calendar",
        "mail" => "Mail",
        "contacts" => "Contacts",
        "notes" => "Notes",
        "ideas" => "Ideas",
        "goals" => "Goals",
        "connections" => "Connections",
        "settings" => "Settings",
        _ => name,
    }
}

/// One row of the drawer's History list, as the native sidebar builds it: the
/// thread's id, the exact words the native row prints, and whether it is the
/// open thread.
#[derive(Clone, Debug, PartialEq, serde::Serialize)]
pub(crate) struct HistoryRow {
    pub id: String,
    pub text: String,
    pub current: bool,
    /// The service's own primary flag: the row the account treats as its
    /// master chat, which a linked launch lands on.
    pub primary: bool,
}

/// The words a History row prints: the untitled placeholder, the pin mark and
/// the unread count, in the native sidebar's own order. The native row and the
/// shell's row both read this, so the two lists cannot word a thread differently.
pub(crate) fn history_text(thread: &muse_account::Thread) -> String {
    let name = if thread.title.is_empty() {
        "(untitled)".to_owned()
    } else {
        thread.title.clone()
    };
    let name = if thread.pinned {
        format!("📌 {name}")
    } else {
        name
    };
    if thread.unread_count > 0 {
        format!("{} ({} unread)", name, thread.unread_count)
    } else {
        name
    }
}

/// The flip a policy row offers, if any: the service's own alternating words,
/// never an invented third. The chat panel's press and the Settings page's
/// press both read this table, so the two surfaces cannot offer different
/// flips or ask the service for different settings.
pub(crate) fn policy_next(label: &str, value: &str) -> Option<&'static str> {
    match (label, value) {
        ("connector_default", "auto_allow") => Some("always_ask"),
        ("connector_default", "always_ask") => Some("auto_allow"),
        ("network_default", "auto_allow") => Some("always_ask"),
        ("network_default", "always_ask") => Some("auto_allow"),
        (name, "ask") if name.starts_with("protocol.") => Some("deny"),
        (name, "deny") if name.starts_with("protocol.") => Some("ask"),
        _ => None,
    }
}

/// The service call a policy row's flip becomes: the defaults carry their own
/// word, and a protocol row's `protocol.<key>` label becomes the bare key the
/// update takes.
pub(crate) fn policy_update_args(
    label: &str,
    next: &str,
) -> (Option<String>, Option<String>, Vec<(String, String)>) {
    match label {
        "connector_default" => (Some(next.to_owned()), None, Vec::new()),
        "network_default" => (None, Some(next.to_owned()), Vec::new()),
        _ => (
            None,
            None,
            vec![(
                label.strip_prefix("protocol.").unwrap_or(label).to_owned(),
                next.to_owned(),
            )],
        ),
    }
}

/// One rail page as the web shell renders it: the name the stack uses and the
/// title the drawer prints.
#[derive(Clone, Debug, PartialEq, serde::Serialize)]
pub(crate) struct ShellPage {
    pub name: String,
    pub title: String,
}

/// The shell's page list, in the rail's order. Built from `PAGES` and
/// `title()` rather than restated, so a page cannot appear in one list and be
/// missing from the other.
pub(crate) fn shell_pages() -> Vec<ShellPage> {
    PAGES
        .iter()
        .map(|name| ShellPage {
            name: (*name).to_owned(),
            title: title(name).to_owned(),
        })
        .collect()
}

/// Whether showing a page needs a sidebar selection change. Selecting
/// the already-selected row re-fires row_selected, whose handler calls
/// straight back into show(): an unconditional select recurses until
/// the stack overflows.
pub fn needs_select(selected: Option<i32>, target: usize) -> bool {
    selected != Some(target as i32)
}

/// Whether a rail press folds the page drawer away instead of
/// navigating: pressing the icon of the page already on screen while
/// the drawer is open closes the drawer, the way muse.ai's rail does.
pub fn rail_closes(current: Option<&str>, page: &str, drawer_open: bool) -> bool {
    drawer_open && current == Some(page)
}

/// Record one Quick Chat hand-off to the app's own send path.
pub(crate) fn record_quick_send(text: &str) {
    QUICK_SENDS.with(|sends| {
        let mut sends = sends.borrow_mut();
        if sends.len() >= 16 {
            sends.remove(0);
        }
        sends.push(text.chars().take(200).collect());
    });
}

/// Take every message Quick Chat has sent since the last read. Test-only:
/// the surface itself never needs the record back.
#[cfg(test)]
pub(crate) fn take_quick_sends() -> Vec<String> {
    QUICK_SENDS.with(|sends| std::mem::take(&mut *sends.borrow_mut()))
}

/// One-line schedule label: title plus state, never the raw id.
pub fn schedule_label(schedule: &Schedule) -> String {
    if schedule.enabled {
        format!("{} (on)", schedule.title)
    } else {
        format!("{} (off)", schedule.title)
    }
}

/// A schedule's next run in the reader's words: due now, in Nh,
/// tomorrow, in Nd, or in Nw. Pure over an explicit now so the
/// phrasing is unit-tested without touching the clock.
pub fn next_run_label(next_utc: Option<i64>, now_utc: i64) -> String {
    let Some(next) = next_utc else {
        return "no run scheduled".to_owned();
    };
    let delta = next - now_utc;
    if delta <= 0 {
        return "due now".to_owned();
    }
    let hours = delta / 3600;
    if hours < 20 {
        return format!("in {hours}h");
    }
    let days = hours / 24;
    if days == 1 {
        return "tomorrow".to_owned();
    }
    if days < 7 {
        return format!("in {days}d");
    }
    format!("in {}w", days / 7)
}

/// The next scheduled run as Upcoming shows it: the schedule's own title and
/// the panel's own word for the distance, so neither surface computes a time.
#[derive(Clone, Debug, Default, PartialEq, Eq, serde::Serialize)]
pub(crate) struct NextRun {
    pub title: String,
    pub when: String,
}

/// The earliest run the account still has ahead of `now`: an enabled schedule
/// with a time on it. A schedule whose time has gone by but whose run has not
/// been recorded still names the next thing due, however overdue it is, so
/// the page says "due now" rather than going blank. Pure over an explicit
/// now, so the choice and its wording are tested without a clock.
pub fn next_scheduled(schedules: &[Schedule], now_utc: i64) -> Option<NextRun> {
    let timed: Vec<(&Schedule, i64)> = schedules
        .iter()
        .filter(|schedule| schedule.enabled)
        .filter_map(|schedule| schedule.next_run_at_utc.map(|at| (schedule, at)))
        .collect();
    let ahead = timed
        .iter()
        .filter(|(_, at)| *at >= now_utc)
        .min_by_key(|(_, at)| *at);
    let pick = ahead.or_else(|| timed.iter().max_by_key(|(_, at)| *at))?;
    Some(NextRun {
        title: pick.0.title.clone(),
        when: next_run_label(Some(pick.1), now_utc),
    })
}

/// One-line run label: status plus the human summary when one exists.
pub fn run_label(run: &TaskRun) -> String {
    match run.result_summary.as_deref() {
        Some(summary) if !summary.is_empty() => {
            format!("{}: {}", run.status, summary)
        }
        _ => run.status.clone(),
    }
}

/// The local host page's filename search, in the page's own words: one title
/// for both surfaces, so the card cannot be called two things.
pub(crate) const HOST_SEARCH_HEAD: &str = "Find in your folders";

/// The content search's title, in the page's own words: the lines inside the
/// granted files, not their names.
pub(crate) const HOST_CONTENT_HEAD: &str = "Search inside your files";

/// An approval card's countdown, recomputed at every repaint so the
/// reader sees a live deadline, never a stale one.
pub(crate) fn approval_countdown(deadline: Instant) -> String {
    let left = deadline.saturating_duration_since(Instant::now());
    if left.is_zero() {
        return "Expired".to_owned();
    }
    let secs = left.as_secs();
    if secs < 90 {
        format!("Expires in {secs}s")
    } else {
        format!("Expires in {}m", secs / 60)
    }
}

/// One idea row's group: the collection it belongs to, read off the
/// service's category first, then kind, then kicker. `None` means the
/// service named none and the row stands ungrouped.
pub fn idea_group(item: &ListingItem) -> Option<&str> {
    [&item.category, &item.kind, &item.kicker]
        .into_iter()
        .flatten()
        .map(String::as_str)
        .find(|text| !text.is_empty())
}

/// One idea row's second block: the body's first lines joined to a
/// glance, capped at three lines and 240 chars. Pure, so the
/// truncation is unit-tested.
pub fn idea_snippet(body: Option<&str>) -> String {
    const LIMIT: usize = 240;
    let text: String = body
        .unwrap_or("")
        .lines()
        .take(3)
        .map(str::trim)
        .filter(|line| !line.is_empty())
        .collect::<Vec<_>>()
        .join(" ");
    if text.chars().count() <= LIMIT {
        return text;
    }
    format!("{}…", text.chars().take(LIMIT).collect::<String>())
}

/// Held units per idea-laden page: rows carry only their index, so
/// the detail dialog reads the listing (plus cached heroes) from here
/// on selection. Refilled on each visit beside the rows.
pub(crate) struct IdeaStore {
    pub(crate) items: Vec<ListingItem>,
    pub(crate) heroes: Vec<Option<std::path::PathBuf>>,
}

thread_local! {
    pub(crate) static IDEA_STORE: std::cell::RefCell<std::collections::HashMap<String, IdeaStore>> =
        std::cell::RefCell::new(std::collections::HashMap::new());
}

thread_local! {
    pub(crate) static FEED_GEN: std::cell::Cell<u64> = const { std::cell::Cell::new(0) };
}

thread_local! {
    pub(crate) static SEARCH_GEN: std::cell::Cell<u64> = const { std::cell::Cell::new(0) };
}

/// What the reader hears after an idea write: acceptance names what
/// happens next, anything else owns that nothing changed.
pub fn execute_notice(accepted: bool) -> &'static str {
    if accepted {
        "Started — find it under Tasks."
    } else {
        "The service did not start it. Nothing changed."
    }
}

/// What the reader hears after a reaction write: the web answers a
/// reaction inline, never with proof, so the words stay modest.
pub fn react_notice(reaction: &str, accepted: bool) -> String {
    if !accepted {
        return "The service did not record it. Nothing changed.".to_owned();
    }
    if reaction == "👎" {
        "Noted — you will not see this again.".to_owned()
    } else {
        "Noted — more like this.".to_owned()
    }
}

/// Said once above the schedule rows, so a reader learns what the press does
/// before making it: the service starts the schedule, and the history beneath
/// is what confirms it did.
pub(crate) const RUN_NOW_HINT: &str =
    "Run now asks the service to start that schedule once; the history below is what confirms it.";

/// One local reminder row: title, the due words the schedule
/// rows use, status, and whether the runner already notified.
/// Pure over an explicit now so the wording stays unit-tested.
pub(crate) fn reminder_row_text(task: &muse_tasks::Task, now_unix_secs: u64) -> String {
    let due = i64::try_from(task.due_unix_secs).unwrap_or(i64::MAX);
    let now = i64::try_from(now_unix_secs).unwrap_or(i64::MAX);
    let status = match task.status {
        muse_tasks::TaskStatus::Pending => "pending",
        muse_tasks::TaskStatus::Paused => "paused",
        muse_tasks::TaskStatus::Done => "done",
        muse_tasks::TaskStatus::Cancelled => "cancelled",
    };
    let mut line = format!(
        "{} · {} · {}",
        task.title,
        next_run_label(Some(due), now),
        status
    );
    if task.notified {
        line.push_str(" · notified");
    }
    line
}

/// Start exactly one run of a schedule: the ticket makes a double
/// press wait, and the refill proves what actually started.
/// Fill the library page: the artifact listing, pinned first.
/// Tabs the library offers: All, Spaces when any space row rides
/// along, then each file kind in visit order. Buttons exist only for
/// data in hand, never for imagined kinds.
pub fn library_tabs(artifacts: &[ArtifactSummary]) -> Vec<String> {
    let mut tabs = vec!["All".to_owned()];
    if artifacts
        .iter()
        .any(|artifact| artifact.target_kind.as_deref() == Some("space"))
    {
        tabs.push("Spaces".to_owned());
    }
    for artifact in artifacts {
        if artifact.target_kind.as_deref() == Some("space") {
            continue;
        }
        if let Some(kind) = artifact.kind.as_deref().filter(|kind| !kind.is_empty())
            && !tabs.contains(&kind.to_owned())
        {
            tabs.push(kind.to_owned());
        }
    }
    tabs
}

/// Whether a library row survives the active tab and Quick Open query.
pub fn library_visible(artifact: &ArtifactSummary, tab: &str, query: &str) -> bool {
    let tab_ok = match tab {
        "All" => true,
        "Spaces" => artifact.target_kind.as_deref() == Some("space"),
        kind => {
            artifact.target_kind.as_deref() != Some("space")
                && artifact.kind.as_deref() == Some(kind)
        }
    };
    tab_ok
        && (query.is_empty()
            || artifact
                .title
                .to_lowercase()
                .contains(&query.to_lowercase()))
}

/// The quiet meta line under a file row: kind and activity, skipping
/// whatever the service did not send.
pub fn artifact_meta(artifact: &ArtifactSummary, now: i64) -> String {
    let mut parts = Vec::new();
    if let Some(kind) = artifact.kind.as_deref().filter(|kind| !kind.is_empty()) {
        parts.push(kind.to_owned());
    }
    let when = relative_time_ms(artifact.updated_at_ms, now);
    if !when.is_empty() {
        parts.push(when);
    }
    parts.join(" · ")
}

/// One card's fields as the native page prints them: only what the vCard
/// carried, in the reader's own order.
pub(crate) fn contact_card_text(card: &crate::connectors::ContactCard) -> String {
    let mut lines = vec![card.name.clone()];
    if !card.organization.is_empty() {
        lines.push(card.organization.clone());
    }
    if !card.title.is_empty() {
        lines.push(card.title.clone());
    }
    for email in &card.emails {
        lines.push(format!("email: {email}"));
    }
    for phone in &card.phones {
        lines.push(format!("phone: {phone}"));
    }
    if !card.note.is_empty() {
        lines.push(String::new());
        lines.push(card.note.clone());
    }
    lines.join("\n")
}

/// The note id the Notes editor was last filled from. A repaint rewrites the
/// editor only when the selection changed, so an unrelated paint never
/// overwrites what the reader is typing.
pub(crate) static NOTES_EDITOR_ID: std::sync::Mutex<Option<u64>> = std::sync::Mutex::new(None);

/// Whether this process has already started the notes page's own first read.
pub(crate) static NOTES_AUTO_READ: std::sync::atomic::AtomicBool =
    std::sync::atomic::AtomicBool::new(false);

pub(crate) fn notes_editor_id() -> Option<u64> {
    NOTES_EDITOR_ID.lock().ok().and_then(|id| *id)
}

pub(crate) fn set_notes_editor_id(id: Option<u64>) {
    if let Ok(mut slot) = NOTES_EDITOR_ID.lock() {
        *slot = id;
    }
}

/// The update, sign-in and first-run surfaces' own words, shared with their
/// pages so a page cannot describe the same step differently from the window
/// that still draws it.
pub(crate) const UPDATE_NOT_APPIMAGE: &str =
    "This copy updates through its own channel (store or checkout), not here.";

pub(crate) const UPDATE_ROLLING: &str = "Updates come from the rolling AppImage release.";

/// The check's running status and the sentence a second press gets instead.
/// One copy each, so the paint that decides what the card offers and the
/// refusal it may show cannot drift apart.
pub(crate) const CHECKING_STATUS: &str = "Checking for updates…";

pub(crate) const CHECK_REFUSAL: &str = "An update check is already running.";

/// The whole check answers within this. The fetch has its own timeouts, but a
/// name lookup or a peer that accepts the connection and never speaks can sit
/// outside them; the cards must report something either way, so the busy step
/// is bounded here rather than by whatever the network does.
pub(crate) const CHECK_DEADLINE: std::time::Duration = std::time::Duration::from_secs(45);

pub(crate) const CHECK_TIMEOUT_STATUS: &str =
    "Update check failed: the feed did not answer within 45 seconds.";

pub(crate) const SIGNIN_TITLE: &str = "Sign in to Muse";

pub(crate) const SIGNIN_HINT: &str = "The app finds your Python automatically; pick a private session folder. The app's own folder already qualifies.";

pub(crate) const SIGNIN_CONSENT: &str =
    "I approve this app using my Muse session from this folder.";

pub(crate) const SIGNIN_CONNECT: &str = "Connect";

pub(crate) const SIGNIN_BROWSER: &str = "Sign in with browser";

pub(crate) const SIGNIN_CANCEL: &str = "Cancel sign-in";

pub(crate) const SIGNIN_CHOOSE: &str = "Choose a session folder…";

pub(crate) const FIRST_RUN_HEAD: &str = "Performing first-run setup";

pub(crate) const FIRST_RUN_SUB: &str = "This may take a few moments.";

/// The sign-in page's state: the two paths, the consent, and the isolated
/// browser flow's own status. The page types into it and presses; the app's
/// sign-in module validates and saves, so the rules cannot fork.
#[derive(Clone, Debug, Default, PartialEq, serde::Serialize)]
pub(crate) struct HeldSignin {
    pub python: String,
    pub folder: String,
    pub consent: bool,
    pub status: String,
    pub error: String,
    /// The browser flow is running: Cancel is offered while it is.
    pub browser_open: bool,
    pub title: String,
    pub hint: String,
    pub consent_sentence: String,
    pub connect_label: String,
    pub browser_label: String,
    pub cancel_label: String,
    pub choose_label: String,
}

thread_local! {
    pub(crate) static SIGNIN_STORE: std::cell::RefCell<HeldSignin> =
        std::cell::RefCell::new(HeldSignin::opening());
}

/// Clear the saved link: the one press behind the native Settings button and a
/// page's Sign out. A link that is already gone is the state sign-out wants,
/// so clearing twice is not a failure.
pub(crate) fn sign_out() -> Result<(), String> {
    let Some(dir) = super::session::account_dir() else {
        return Err("No config home to clear the link from.".to_owned());
    };
    sign_out_in(&dir)
}

/// The clear itself, with explicit inputs so tests never touch the process
/// environment.
pub(crate) fn sign_out_in(dir: &std::path::Path) -> Result<(), String> {
    let path = dir.join("account-connection.json");
    match std::fs::remove_file(&path) {
        Ok(()) => {
            super::session::clear_unsafe_saved_link();
            eprintln!("muse: signed out; cleared {}", path.display());
            Ok(())
        }
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
            super::session::clear_unsafe_saved_link();
            eprintln!("muse: signed out; {} was already clear", path.display());
            Ok(())
        }
        Err(error) => Err(format!("Cannot clear the saved link: {error}")),
    }
}

pub(crate) fn signin_snapshot() -> HeldSignin {
    SIGNIN_STORE.with(|store| store.borrow().clone())
}

pub(crate) fn signin_cache(view: HeldSignin) {
    SIGNIN_STORE.with(|store| *store.borrow_mut() = view);
}

/// Read-modify-write the sign-in state on this thread: one press, one change.
pub(crate) fn signin_update(edit: impl FnOnce(&mut HeldSignin)) {
    SIGNIN_STORE.with(|store| edit(&mut store.borrow_mut()));
}

/// The first-run surface: a progress step with nothing to press. The page shows
/// the same two lines the modal does, and says the file writes are the app's.
#[derive(Clone, Debug, Default, PartialEq, serde::Serialize)]
pub(crate) struct HeldFirstRun {
    pub head: String,
    pub sub: String,
    pub done: bool,
}

thread_local! {
    pub(crate) static FIRST_RUN_STORE: std::cell::RefCell<HeldFirstRun> =
        std::cell::RefCell::new(HeldFirstRun::default());
}

pub(crate) fn first_run_snapshot() -> HeldFirstRun {
    FIRST_RUN_STORE.with(|store| store.borrow().clone())
}

pub(crate) fn first_run_cache(view: HeldFirstRun) {
    FIRST_RUN_STORE.with(|store| *store.borrow_mut() = view);
}

/// The first-run step as the modal shows it: the same two sentences, and
/// `done` once the setup returned.
pub(crate) fn held_first_run(done: bool) -> HeldFirstRun {
    HeldFirstRun {
        head: FIRST_RUN_HEAD.to_owned(),
        sub: FIRST_RUN_SUB.to_owned(),
        done,
    }
}

/// The Local host page's own control words, shared with the web page so the two
/// surfaces cannot describe the same boundary differently.
pub(crate) const HOST_POLICY_SENTENCE: &str = "Allow writes in the folders I grant without a per-write card: a saved permission, re-applied whenever I grant the same folder again. Turning this off ends it; Stop & revoke all does not clear it.";

pub(crate) const HOST_APPROVALS_HEAD: &str =
    "Pending file approvals · review the exact path and content before allowing";

pub(crate) const HOST_ACTIVITY_HEAD: &str = "Session activity · commands and outcomes only";

/// One space row: title plus recency, with the writes the protocol offers.
/// Export reports what came back; unshare and delete report acceptance, and
/// both are gated by one armed press. Open is omitted: its mechanism was
/// never observed.
/// The word and tooltip one row's unshare press wears for the app's arm. One
/// row at a time: a press that arms a new row must take the word off the old
/// one, or two rows would both claim the confirmation.
pub(crate) fn unshare_words(
    armed: Option<&str>,
    slug: &str,
) -> (&'static str, Option<&'static str>) {
    if armed == Some(slug) {
        ("Confirm unshare", Some("Press again to unshare"))
    } else {
        ("Unshare", None)
    }
}

/// The delete press's word and tooltip, on the same one-row rule.
pub(crate) fn delete_words(
    armed: Option<&str>,
    slug: &str,
) -> (&'static str, Option<&'static str>) {
    if armed == Some(slug) {
        ("Confirm delete", Some("Press again to delete this space"))
    } else {
        ("Delete space", None)
    }
}

/// The saved row's delete press's word and tooltip, on the same one-row rule.
pub(crate) fn saved_delete_words(
    armed: Option<&str>,
    slug: &str,
) -> (&'static str, Option<&'static str>) {
    if armed == Some(slug) {
        (
            "Confirm remove",
            Some("Press again to remove this saved space"),
        )
    } else {
        ("Remove saved", None)
    }
}

/// Split the listing into side chats and the main list. Only an
/// explicit non-primary flag files a side chat; order within each
/// half follows the listing (pinned first from the caller).
pub(crate) fn split_side_chats(
    threads: Vec<muse_account::Thread>,
) -> (Vec<muse_account::Thread>, Vec<muse_account::Thread>) {
    let (side, main): (Vec<_>, Vec<_>) = threads.into_iter().partition(|thread| !thread.is_primary);
    (side, main)
}

/// The sidebar's History section: the thread listing, pinned first,
/// with the open thread marked. Refilled on every page visit, so a
/// new or renamed thread appears without a restart. A failed connect
/// writes its own sentence instead of leaving an empty account, and
/// the profile row names the linked identity beside it.
pub(crate) fn refresh_history() {
    HISTORY_CONTEXT.with(|slot| {
        let ctx = slot.borrow().clone();
        if let Some(ctx) = ctx.as_ref() {}
    });
}

/// Whether this copy may press anything in the updater at all. Only the
/// AppImage release updates itself, and a press that arrives on the page's
/// command channel is no exception: the views hide the press, but they are not
/// what decides. The sentence is the card's own, so a refused press shows
/// nothing new -- the card already says where its updates come from.
pub(crate) fn updates_here(appimage: bool) -> Result<(), String> {
    if appimage {
        Ok(())
    } else {
        Err(UPDATE_NOT_APPIMAGE.to_owned())
    }
}

/// One feed card: the title plus whatever framing the service gave
/// (kicker, kind, stamp), each optional.
pub fn feed_item_label(item: &ListingItem) -> String {
    let meta: Vec<&str> = [&item.kicker, &item.kind, &item.stamp]
        .into_iter()
        .flatten()
        .map(String::as_str)
        .filter(|text| !text.is_empty())
        .collect();
    let title = match item.icon.as_deref() {
        Some(icon) if !icon.is_empty() => format!("{icon} {}", item.title),
        _ => item.title.clone(),
    };
    if meta.is_empty() {
        title
    } else {
        format!("{title}\n{}", meta.join(" \u{00b7} "))
    }
}

/// A feed timestamp in the reader's words: minutes and hours ago
/// while fresh, Yesterday across the day line, a short date after
/// that. Pure over an explicit now so the phrasing is unit-tested.
pub fn relative_time(stamp: Option<&str>, now: i64) -> String {
    let epoch = stamp.and_then(|stamp| {
        let (date, time) = stamp.split_once('T')?;
        let (year, rest) = date.split_once('-')?;
        let (month, day) = rest.split_once('-')?;
        let (hour, rest) = time.split_once(':')?;
        let minute = rest.get(..2)?;
        let days = super::app::days_from_civil(
            year.parse::<i32>().ok()?,
            month.parse::<u32>().ok()?,
            day.parse::<u32>().ok()?,
        ) as i64;
        Some(days * 86_400 + hour.parse::<i64>().ok()? * 3600 + minute.parse::<i64>().ok()? * 60)
    });
    relative_time_epoch(epoch, now)
}

/// The shared recency buckets over epoch seconds: minutes, hours,
/// Yesterday, then the web's day naming.
pub(crate) fn relative_time_epoch(epoch: Option<i64>, now: i64) -> String {
    let Some(epoch) = epoch else {
        return String::new();
    };
    let delta = (now - epoch).max(0);
    if delta < 3600 {
        let minutes = (delta / 60).max(1);
        return format!("{minutes}m ago");
    }
    if delta < 86_400 {
        return format!("{}h ago", delta / 3600);
    }
    if delta < 2 * 86_400 {
        return "Yesterday".to_owned();
    }
    // Past yesterday the web names the day; the month table is the
    // only locale-shaped piece, and it is fixed English like the
    // service's own stamps.
    const MONTHS: [&str; 12] = [
        "Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec",
    ];
    let days = epoch.div_euclid(86_400);
    let mut year = 1970;
    let mut remaining = days;
    loop {
        let leap = year % 4 == 0 && (year % 100 != 0 || year % 400 == 0);
        let year_days = if leap { 366 } else { 365 };
        if remaining < year_days {
            break;
        }
        remaining -= year_days;
        year += 1;
    }
    let leap = year % 4 == 0 && (year % 100 != 0 || year % 400 == 0);
    let lengths = [
        31,
        if leap { 29 } else { 28 },
        31,
        30,
        31,
        30,
        31,
        31,
        30,
        31,
        30,
        31,
    ];
    let mut month = 0;
    while remaining >= lengths[month] as i64 {
        remaining -= lengths[month] as i64;
        month += 1;
    }
    format!("{} {}", MONTHS[month], remaining + 1)
}

/// Recency over millisecond epoch stamps (the library's
/// `updated_at_ms`): same buckets as the string stamps, day granularity
/// below.
pub fn relative_time_ms(ms: Option<i64>, now: i64) -> String {
    relative_time_epoch(ms.map(|ms| ms.div_euclid(1000)), now)
}

/// A link address made safe to sit inside the double quotes of an
/// `href`. The body's escape pass has already handled `&`, `<`, `>`
/// before addresses are lifted out of the text, but a `"` inside an
/// address would close the attribute early and let the rest of the
/// address be read as attributes on the anchor -- in the web page,
/// which renders this markup as HTML, that is an injected event
/// handler. Both link passes interpolate through here.
pub(crate) fn escape_href(url: &str) -> String {
    url.replace('"', "&quot;")
}

/// A feed body to Pango markup: escaped, markdown `[text](url)` links
/// and bare URLs linkified, `**bold**` kept. The renderer's markdown
/// pass is transcript-shaped; the feed needs links first, so this
/// stays its own small shaper.
pub fn feed_body_markup(body: &str) -> String {
    let mut escaped = String::with_capacity(body.len());
    for mark in body.chars() {
        match mark {
            '&' => escaped.push_str("&amp;"),
            '<' => escaped.push_str("&lt;"),
            '>' => escaped.push_str("&gt;"),
            _ => escaped.push(mark),
        }
    }
    // Markdown links first: `[text](url)`. An image marker (`![alt]`)
    // stays literal -- bodies carry no inline artwork.
    let mut linked = String::with_capacity(escaped.len());
    let chars: Vec<char> = escaped.chars().collect();
    let mut index = 0;
    while index < chars.len() {
        if chars[index] == '['
            && (index == 0 || chars[index - 1] != '!')
            && let Some(close) = chars[index..].iter().position(|&mark| mark == ']')
            && chars.get(index + close + 1) == Some(&'(')
            && let Some(end) = chars[index + close + 1..]
                .iter()
                .position(|&mark| mark == ')')
        {
            let text: String = chars[index + 1..index + close].iter().collect();
            let url: String = chars[index + close + 2..index + close + 1 + end]
                .iter()
                .collect();
            let url = url.trim();
            if (url.starts_with("https://") || url.starts_with("http://")) && url.len() <= 2048 {
                linked.push_str(&format!("<a href=\"{}\">{text}</a>", escape_href(url)));
            } else {
                linked.push_str(
                    &chars[index..index + close + 1 + end + 1]
                        .iter()
                        .collect::<String>(),
                );
            }
            index += close + 1 + end + 1;
            continue;
        }
        linked.push(chars[index]);
        index += 1;
    }
    // Bare URLs: a whitespace-delimited address becomes a link, with
    // trailing punctuation left outside it.
    let mut out = String::with_capacity(linked.len());
    for token in linked.split_inclusive(char::is_whitespace) {
        let word = token.trim_end_matches(char::is_whitespace);
        let trail = &token[word.len()..];
        // Skip text already inside a link (its href or its label).
        if word.starts_with("<a href=") || word.ends_with("</a>") {
            out.push_str(token);
            continue;
        }
        let bare = word
            .trim_matches(|mark: char| ".,;:!?)]}'\"".contains(mark))
            .trim_start_matches('(');
        if (bare.starts_with("https://") || bare.starts_with("http://")) && bare.len() <= 2048 {
            out.push_str(&format!("<a href=\"{}\">{bare}</a>", escape_href(bare)));
            out.push_str(&word[bare.len().min(word.len())..]);
        } else {
            out.push_str(word);
        }
        out.push_str(trail);
    }
    // Bold survives linkifying because `**` never appears inside an
    // address the service sends; keep the pass dumb and total.
    let mut bolded = String::with_capacity(out.len());
    let mut parts = out.split("**");
    bolded.push_str(parts.next().unwrap_or(""));
    let mut strong = false;
    for part in parts {
        strong = !strong;
        if strong {
            bolded.push_str("<b>");
        } else {
            bolded.push_str("</b>");
        }
        bolded.push_str(part);
    }
    bolded
}

/// The row's quiet meta line: the service's kicker, with the category
/// beside it when both ride along. Nothing renders when neither does.
pub fn feed_meta_line(item: &ListingItem) -> Option<String> {
    match (
        item.kicker.as_deref().filter(|text| !text.is_empty()),
        item.category.as_deref().filter(|text| !text.is_empty()),
    ) {
        (Some(kicker), Some(category)) => Some(format!("{kicker} · {category}")),
        (Some(kicker), None) => Some(kicker.to_owned()),
        (None, Some(category)) => Some(category.to_owned()),
        (None, None) => None,
    }
}

/// The generation state under the prompt card: a sentence while the
/// service builds a fresh edition, nothing the rest of the time.
pub fn feed_status_line(status: Option<&muse_account::FeedStatus>) -> Option<String> {
    status
        .filter(|state| state.refresh_in_progress)
        .map(|_| "Generating a fresh edition…".to_owned())
}

/// One feed card: the web's shape — source icon, bold title, relative
/// time, linkified body, hero picture, and the unit's widget graphic.
/// A graphic mounts only where `helpers_expected` allows one: the probe
/// has not said the helpers are broken, and `widget_frame` paints the
/// service's extracted text while the answer is still out and rebuilds
/// the frame once it lands, so no press can construct a crashing frame.
/// Pictures never block or fail the card: no bytes, no picture.
/// Which second button a feed row carries: the service's action
/// label on actionable units, Discuss on everything else.
pub fn feed_row_cta(item: &ListingItem) -> Option<String> {
    item.action_label
        .as_deref()
        .filter(|label| !label.is_empty())
        .map(str::to_owned)
}

/// Fill the feed page: the generating prompt card plus the units.
/// The last good feed, kept on disk: a slow service still reads
/// instantly on the next visit, then refreshes behind the paint.
#[derive(serde::Serialize, serde::Deserialize)]
pub(crate) struct FeedCache {
    pub(crate) listing: ServiceListing,
}

pub(crate) fn feed_cache_path() -> Option<std::path::PathBuf> {
    let base = std::env::var_os("XDG_CACHE_HOME")
        .map(std::path::PathBuf::from)
        .filter(|path| path.is_absolute())
        .or_else(|| {
            std::env::var_os("HOME")
                .map(std::path::PathBuf::from)
                .filter(|path| path.is_absolute())
                .map(|home| home.join(".cache"))
        })?;
    Some(base.join("muse-feed.json"))
}

pub(crate) fn read_feed_cache() -> Option<ServiceListing> {
    let path = feed_cache_path()?;
    let bytes = std::fs::read(path).ok()?;
    serde_json::from_slice::<FeedCache>(&bytes)
        .ok()
        .map(|cache| cache.listing)
}

pub(crate) fn write_feed_cache(listing: &ServiceListing) {
    let Some(path) = feed_cache_path() else {
        return;
    };
    let Ok(bytes) = serde_json::to_vec(&FeedCache {
        listing: listing.clone(),
    }) else {
        return;
    };
    if let Some(parent) = path.parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    let _ = std::fs::write(path, bytes);
}

/// A failed listing read says so on the page: a blank list with no
/// sentence is indistinguishable from an empty one, and the reader
/// cannot tell a broken fetch from a quiet service.
pub fn listing_failure_text(context: &str, error: &impl std::fmt::Display) -> String {
    format!("{context} didn't load: {error}")
}

/// The category filters a goals fill offers: the distinct non-empty
/// categories in visit order. Buttons exist only for data in hand,
/// never for imagined kinds.
pub fn goal_categories(items: &[ListingItem]) -> Vec<String> {
    let mut kinds = Vec::new();
    for item in items {
        if let Some(category) = item.category.as_deref().filter(|text| !text.is_empty())
            && !kinds.contains(&category.to_owned())
        {
            kinds.push(category.to_owned());
        }
    }
    kinds
}

/// Whether a roster row survives the active filter. Only goals filter,
/// and only by category; everything else always reads.
pub fn roster_visible(item: &ListingItem, page: &str, filter: Option<&str>) -> bool {
    match (page, filter) {
        ("goals", Some(name)) => item.category.as_deref() == Some(name),
        _ => true,
    }
}

/// App-side page-fill diagnostics, beside the bridge's own
/// op-timing.log in the account dir: one line per visit, skip,
/// paint and failure, so a blank page is explainable after the
/// fact without guessing. Counts, latencies and error codes only —
/// titles, bodies, queries and URLs never land here. Best-effort:
/// logging must never fail a fill.
pub(crate) fn fill_log(page: &str, event: &str, detail: &str) {
    let Some(dir) = super::session::account_dir() else {
        return;
    };
    fill_log_to(&dir, page, event, detail);
}

/// The log writer with an explicit directory, so tests never touch
/// the process environment.
pub(crate) fn fill_log_to(dir: &std::path::Path, page: &str, event: &str, detail: &str) {
    use std::io::Write;
    const PATH: &str = "page-fill.log";
    const CAP_BYTES: u64 = 200 * 1024;
    const KEEP_LINES: usize = 400;
    let path = dir.join(PATH);
    if std::fs::metadata(&path).map(|meta| meta.len()).unwrap_or(0) > CAP_BYTES
        && let Ok(text) = std::fs::read_to_string(&path)
    {
        let lines: Vec<&str> = text.lines().collect();
        if lines.len() > KEEP_LINES {
            let kept = lines[lines.len() - KEEP_LINES..].join("\n") + "\n";
            let _ = std::fs::write(&path, kept);
        }
    }
    let epoch_ms = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|span| span.as_millis())
        .unwrap_or(0);
    if let Ok(mut file) = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(&path)
    {
        let pid = std::process::id();
        let _ = writeln!(
            file,
            "{epoch_ms} pid={pid} page={page} event={event} {detail}"
        );
    }
}

/// The cached file for the first screenful of roster heroes: disk
/// only, never the network. The paint below reads this, so rows
/// appear the moment the listing lands; missing heroes warm up
/// behind the paint instead of holding it.
pub(crate) fn roster_cached_heroes(items: &[ListingItem]) -> Vec<Option<std::path::PathBuf>> {
    items
        .iter()
        .enumerate()
        .map(|(index, item)| {
            if index < super::images::HERO_LANES {
                item.image_url
                    .as_deref()
                    .and_then(super::images::fetch_hero_cached)
            } else {
                None
            }
        })
        .collect()
}

/// Warm a painted roster's dialog store behind the paint: parallel
/// downloads, no page ticket held, so pressing elsewhere still
/// fills at once. The store update lands the artwork for dialogs
/// opened after it; the rows themselves never wait.
pub(crate) fn warm_dialog_heroes(
    chat: &Rc<Chat>,
    store_page: &str,
    items: &[ListingItem],
    heroes: &[Option<std::path::PathBuf>],
) {
    let missing: Vec<(usize, String)> = items
        .iter()
        .enumerate()
        .filter(|(index, _)| *index < super::images::HERO_LANES && heroes[*index].is_none())
        .filter_map(|(index, item)| item.image_url.clone().map(|url| (index, url)))
        .collect();
    if missing.is_empty() {
        return;
    }
    let store_page = store_page.to_owned();
    let log_page = store_page.clone();
    let expect = missing.len();
    super::app::dispatch(
        chat,
        move || {
            let start = Instant::now();
            let landed = super::images::fetch_heroes(missing);
            let warm_ms = start.elapsed().as_millis() as u64;
            (landed, warm_ms)
        },
        move |_chat, (landed, warm_ms)| {
            let warmed = landed.iter().filter(|(_, path)| path.is_some()).count();
            fill_log(
                &log_page,
                "heroes-warmed",
                &format!("expect={expect} warmed={warmed} warm_ms={warm_ms}"),
            );
            IDEA_STORE.with(|store| {
                if let Some(held) = store.borrow_mut().get_mut(&store_page) {
                    for (index, path) in landed {
                        if let Some(slot) = held.heroes.get_mut(index) {
                            *slot = path;
                        }
                    }
                }
            });
        },
    );
}

/// Repaint an open native Settings page's voice section, if the page is up.

/// One activity event, in the page's own row wording.
#[derive(Clone, Debug, Default, PartialEq, Eq, serde::Serialize)]
pub(crate) struct ActivityRow {
    pub timestamp: String,
    pub kind: String,
    pub title: String,
    pub status_title: String,
    pub subtitle: String,
    pub status: String,
    pub task_label: String,
}

/// One day of the held log.
#[derive(Clone, Debug, Default, PartialEq, Eq, serde::Serialize)]
pub(crate) struct ActivityDayView {
    pub date: String,
    pub count: u32,
    pub activities: Vec<ActivityRow>,
}

/// The Activity page as both windows hold it. `loaded` separates an account
/// with no events from a page that has not read the log yet.
#[derive(Clone, Debug, Default, serde::Serialize)]
pub(crate) struct HeldActivity {
    pub loaded: bool,
    pub days: Vec<ActivityDayView>,
    pub note: Option<String>,
    #[serde(skip)]
    pub requested: bool,
}

/// The held activity log. Empty days and `loaded: false` mean unread, never
/// an account without events.
pub(crate) fn activity_snapshot() -> HeldActivity {
    ACTIVITY_STORE.with(|store| store.borrow().clone())
}

pub(crate) fn activity_requested() {
    ACTIVITY_STORE.with(|store| store.borrow_mut().requested = true);
}

/// Replace the held log with one read, keeping the rows already held when the
/// answer is a refusal.
pub(crate) fn activity_cache(held: HeldActivity) {
    ACTIVITY_STORE.with(|store| {
        let mut current = store.borrow_mut();
        let mut next = held;
        if !next.loaded && next.days.is_empty() {
            next.days = std::mem::take(&mut current.days);
        }
        *current = next;
    });
}

/// The service's log in the page's own rows, read-only.
pub(crate) fn held_activity_from(snapshot: &muse_account::ActivitySnapshot) -> HeldActivity {
    HeldActivity {
        loaded: true,
        days: snapshot
            .days
            .iter()
            .map(|day| ActivityDayView {
                date: day.date.clone(),
                count: day.count,
                activities: day
                    .activities
                    .iter()
                    .map(|entry| ActivityRow {
                        timestamp: entry.timestamp.clone(),
                        kind: entry.r#type.clone(),
                        title: entry.title.clone(),
                        status_title: entry.status_title.clone(),
                        subtitle: entry.subtitle.clone(),
                        status: entry.status.clone(),
                        task_label: entry.task_label.clone(),
                    })
                    .collect(),
            })
            .collect(),
        note: None,
        requested: true,
    }
}

/// One event's row, the words the service sent.
pub(crate) fn activity_row_text(entry: &ActivityRow) -> String {
    let head = if entry.status_title.is_empty() {
        entry.title.clone()
    } else {
        entry.status_title.clone()
    };
    let mut line = head;
    if !entry.status.is_empty() {
        line.push_str(&format!(" \u{00b7} {}", entry.status));
    }
    if !entry.task_label.is_empty() {
        line.push_str(&format!(" \u{00b7} {}", entry.task_label));
    }
    if !entry.subtitle.is_empty() {
        line.push_str(&format!("\n{}", entry.subtitle));
    }
    line
}

/// One sentence for the Activity page: how many days and events the held read
/// carries, a refusal's own words, or the unread state.
pub(crate) fn activity_sentence(held: &HeldActivity) -> String {
    if let Some(note) = &held.note {
        return note.clone();
    }
    if !held.loaded {
        return "The app has not read the activity log yet.".to_owned();
    }
    let events: u32 = held.days.iter().map(|day| day.count).sum();
    if held.days.is_empty() {
        return "The service's activity log holds no events.".to_owned();
    }
    format!("{} day(s) and {} event(s) read.", held.days.len(), events)
}

/// One connector as the native page prints it.
#[derive(Clone, Debug, Default, PartialEq, Eq, serde::Serialize)]
pub(crate) struct ConnectorRowView {
    pub id: String,
    pub name: String,
    pub description: String,
    pub management_kind: String,
    pub state: String,
    pub needs_reauth: bool,
    pub is_custom: bool,
    pub supports_multiple_accounts: bool,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, serde::Serialize)]
pub(crate) struct CustomConnectorView {
    pub name: String,
    pub hosts: Vec<String>,
    pub schema: String,
    pub mode: String,
    pub connected: bool,
    pub disabled: bool,
}

/// The connector catalog as both windows hold it.
#[derive(Clone, Debug, Default, serde::Serialize)]
pub(crate) struct HeldConnectors {
    pub loaded: bool,
    pub connectors: Vec<ConnectorRowView>,
    pub custom: Vec<CustomConnectorView>,
    pub note: Option<String>,
    #[serde(skip)]
    pub requested: bool,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, serde::Serialize)]
pub(crate) struct ConnectorMethodView {
    pub key: String,
    pub label: String,
    pub mode: String,
    pub mode_options: Vec<String>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, serde::Serialize)]
pub(crate) struct ConnectorGroupView {
    pub label: String,
    pub methods: Vec<ConnectorMethodView>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, serde::Serialize)]
pub(crate) struct ConnectorSectionView {
    pub label: String,
    pub groups: Vec<ConnectorGroupView>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, serde::Serialize)]
pub(crate) struct ConnectorActionView {
    pub r#type: String,
    pub url: String,
}

/// One connector's detail as the page shows it.
#[derive(Clone, Debug, Default, serde::Serialize)]
pub(crate) struct HeldConnectorDetail {
    pub connector: Option<ConnectorRowView>,
    pub action: Option<ConnectorActionView>,
    pub sections: Vec<ConnectorSectionView>,
    pub note: Option<String>,
}

/// One Connectors write the native page sends: the exact argument the bridge
/// op takes, recorded so a widget test can assert what a press emitted
/// without a live account.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum ConnectorWrite {
    Disconnect { connector_id: String },
    DeleteCustom { name: String },
}

/// One account-signal read the native pages send: the exact bridge op,
/// recorded so a widget test can count presses without a live account.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum SignalRead {
    AccountIdentity,
    ActivityLog,
    Models,
    Spaces,
    Voices,
    Channels,
    Billing,
    InviteBadge,
    Training,
    OnboardingState,
    OnboardingIdentity,
    OnboardingQuestions,
    OnboardingTasks,
    OnboardingVariants,
    ChatThemes,
    ChatUnread,
    System(&'static str),
}

/// The reason the four route-less Settings panes give, word for word on both
/// surfaces. It is the pinned table's answer, not the port's guess: that table
/// carries no route for them, so there is nothing to read and nothing to flip.
pub(crate) const SETTINGS_PANE_NO_ROUTE: &str =
    "No route in the pinned 258-route table: the service exposes no account setting for this pane.";

/// Each route-backed Settings pane's sentence: the native read closures paint
/// these, and so do the shell's workers, so one sentence cannot exist in two
/// versions. The voice line once did -- with a trailing period in the shell
/// only.
pub(crate) fn settings_account_line(identity: &muse_account::AccountIdentity) -> String {
    format!("Signed in as {}", identity.identity_name)
}

pub(crate) fn settings_activity_line(activity: &muse_account::ActivitySnapshot) -> String {
    let events: u32 = activity.days.iter().map(|day| day.count).sum();
    format!(
        "{} day(s) of activity, {} event(s)",
        activity.days.len(),
        events
    )
}

pub(crate) fn settings_identity_line(identity: &muse_account::OnboardingIdentity) -> String {
    format!(
        "{} names, e.g. {}",
        identity.name_count,
        identity
            .assistant_names
            .first()
            .map(String::as_str)
            .unwrap_or("none")
    )
}

pub(crate) fn settings_models_line(info: &muse_account::ModelInfo) -> String {
    let selected = info
        .selected_model
        .clone()
        .unwrap_or_else(|| "none".to_owned());
    let name = info
        .display_name
        .clone()
        .unwrap_or_else(|| selected.clone());
    format!(
        "Selected {name} ({selected}); {} listed",
        info.available_models.len()
    )
}

pub(crate) fn settings_spaces_line(list: &muse_account::ArtifactList) -> String {
    let spaces = list
        .artifacts
        .iter()
        .filter(|row| row.target_kind.as_deref() == Some("space"))
        .count();
    format!("{spaces} space(s) in the listing")
}

pub(crate) fn settings_voices_line(count: usize) -> String {
    format!("{count} voice(s) listed")
}

/// The desktop/agent-VM reads the port can reach, in the order the
/// Settings picker offers them.
pub(crate) const SYSTEM_READ_ROUTES: [&str; 13] = [
    "chat.history",
    "config.get",
    "vm.health",
    "vm.enrollment_health",
    "messenger.fb-check",
    "messenger.pin_status",
    "podcasts.episodes.list",
    "podcasts.feed.get",
    "feed.infinite",
    "redteam.mocks.get",
    "redteam.sidecar.tail",
    "check",
    "wallet.get",
];

thread_local! {
    pub(crate) static SIGNAL_READS: std::cell::RefCell<Vec<SignalRead>> =
        const { std::cell::RefCell::new(Vec::new()) };
}

/// One Settings write the native page sends: the exact argument the bridge
/// op takes, recorded so a widget test can assert the press without a live
/// account.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum SettingsWrite {
    Theme { theme_id: String },
    BadgeSeen { badge_version: i64 },
    Training { training_enabled: bool },
    IdeasReset,
    OnboardingReset,
    OnboardingComplete,
    MemoryConsolidate,
    MemoryReindex,
}

thread_local! {
    pub(crate) static IDEAS_RESET_ARMED: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
    pub(crate) static ONBOARD_RESET_ARMED: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

thread_local! {
    pub(crate) static SETTINGS_WRITES: std::cell::RefCell<Vec<SettingsWrite>> =
        const { std::cell::RefCell::new(Vec::new()) };
}

pub(crate) fn record_settings_write(write: SettingsWrite) {
    SETTINGS_WRITES.with(|slot| slot.borrow_mut().push(write));
}

#[cfg(test)]
pub(crate) fn take_settings_writes() -> Vec<SettingsWrite> {
    SETTINGS_WRITES.with(|slot| slot.borrow_mut().drain(..).collect())
}

pub(crate) fn record_signal_read(read: SignalRead) {
    SIGNAL_READS.with(|slot| slot.borrow_mut().push(read));
}

#[cfg(test)]
pub(crate) fn take_signal_reads() -> Vec<SignalRead> {
    SIGNAL_READS.with(|slot| slot.borrow_mut().drain(..).collect())
}

/// The sentence the billing read paints: one line per payment method, never
/// the raw wallet payload. An empty answer says so instead of claiming an
/// unread wallet.
pub(crate) fn billing_sentence(methods: &[muse_account::PaymentMethod]) -> String {
    if methods.is_empty() {
        return "No payment methods on file.".to_owned();
    }
    let mut lines = vec![format!("{} payment method(s)", methods.len())];
    for row in methods {
        let label = if row.name.is_empty() {
            row.method.as_str()
        } else {
            row.name.as_str()
        };
        if row.credentials.is_empty() {
            lines.push(format!("{label} ({})", row.method));
        } else {
            lines.push(format!(
                "{label} ({}): {}",
                row.method,
                row.credentials.join(", ")
            ));
        }
    }
    lines.join("\n")
}

/// The sentence a channel inventory paints: one line per provider, never
/// the raw payload.
pub(crate) fn channels_sentence(channels: &[muse_account::ChannelStatus]) -> String {
    if channels.is_empty() {
        return "No channels read yet.".to_owned();
    }
    let linked = channels.iter().filter(|row| row.linked).count();
    let mut lines = vec![format!("{} channels, {linked} linked", channels.len())];
    for row in channels {
        lines.push(format!(
            "{}: {} ({}), via {}{}",
            row.provider,
            row.status,
            if row.enabled { "enabled" } else { "disabled" },
            row.next_action,
            if row.token_configured {
                ", token configured"
            } else {
                ""
            }
        ));
    }
    lines.join("\n")
}

pub(crate) fn record_connector_write(write: ConnectorWrite) {
    CONNECTOR_WRITES.with(|slot| slot.borrow_mut().push(write));
}

#[cfg(test)]
pub(crate) fn take_connector_writes() -> Vec<ConnectorWrite> {
    CONNECTOR_WRITES.with(|slot| slot.borrow_mut().drain(..).collect())
}

/// The word and tooltip one row's Disconnect press wears for the arm. One
/// row at a time: arming a new row takes the word off the old one.
pub(crate) fn connector_disconnect_words(
    armed: Option<&str>,
    id: &str,
) -> (&'static str, Option<&'static str>) {
    if armed == Some(id) {
        (
            "Confirm disconnect",
            Some("Press again to disconnect this connector"),
        )
    } else {
        ("Disconnect", None)
    }
}

/// What one Disconnect press means: the first press arms that connector and
/// sends nothing, the second on the same connector confirms. Its own arm.
pub(crate) fn connector_disconnect_press(id: &str) -> bool {
    CONNECTOR_DISCONNECT_ARMED.with(|armed| {
        let mut armed = armed.borrow_mut();
        if armed.as_deref() == Some(id) {
            *armed = None;
            true
        } else {
            *armed = Some(id.to_owned());
            false
        }
    })
}

pub(crate) fn connector_disconnect_armed() -> Option<String> {
    CONNECTOR_DISCONNECT_ARMED.with(|armed| armed.borrow().clone())
}

/// The catalog was painted again: an arm does not survive a repaint.
pub(crate) fn connector_disconnect_forget() {
    CONNECTOR_DISCONNECT_ARMED.with(|armed| *armed.borrow_mut() = None);
}

/// The word and tooltip one custom row's Delete press wears for the arm.
pub(crate) fn custom_delete_words(
    armed: Option<&str>,
    name: &str,
) -> (&'static str, Option<&'static str>) {
    if armed == Some(name) {
        (
            "Confirm delete",
            Some("Press again to delete this custom connector"),
        )
    } else {
        ("Delete custom", None)
    }
}

/// What one custom Delete press means: the first press arms that custom
/// connector and sends nothing, the second on the same one confirms. Its own
/// arm, separate from the connector disconnect arm.
pub(crate) fn custom_delete_press(name: &str) -> bool {
    CUSTOM_DELETE_ARMED.with(|armed| {
        let mut armed = armed.borrow_mut();
        if armed.as_deref() == Some(name) {
            *armed = None;
            true
        } else {
            *armed = Some(name.to_owned());
            false
        }
    })
}

pub(crate) fn custom_delete_armed() -> Option<String> {
    CUSTOM_DELETE_ARMED.with(|armed| armed.borrow().clone())
}

pub(crate) fn custom_delete_forget() {
    CUSTOM_DELETE_ARMED.with(|armed| *armed.borrow_mut() = None);
}

pub(crate) fn connectors_snapshot() -> HeldConnectors {
    CONNECTOR_STORE.with(|store| store.borrow().clone())
}

pub(crate) fn connectors_requested() {
    CONNECTOR_STORE.with(|store| store.borrow_mut().requested = true);
}

pub(crate) fn connector_detail_snapshot() -> HeldConnectorDetail {
    CONNECTOR_DETAIL.with(|store| store.borrow().clone())
}

pub(crate) fn connectors_cache(held: HeldConnectors) {
    CONNECTOR_STORE.with(|store| {
        let mut current = store.borrow_mut();
        let mut next = held;
        if !next.loaded && next.connectors.is_empty() {
            next.connectors = std::mem::take(&mut current.connectors);
            next.custom = std::mem::take(&mut current.custom);
        }
        *current = next;
    });
}

pub(crate) fn connector_detail_cache(held: HeldConnectorDetail) {
    CONNECTOR_DETAIL.with(|store| *store.borrow_mut() = held);
}

pub(crate) fn connector_row_view(row: &muse_account::ConnectorRow) -> ConnectorRowView {
    ConnectorRowView {
        id: row.id.clone(),
        name: row.name.clone(),
        description: row.description.clone(),
        management_kind: row.management_kind.clone(),
        state: row.state.clone(),
        needs_reauth: row.needs_reauth,
        is_custom: row.is_custom,
        supports_multiple_accounts: row.supports_multiple_accounts,
    }
}

pub(crate) fn held_connectors_from(snapshot: &muse_account::ConnectorsSnapshot) -> HeldConnectors {
    HeldConnectors {
        loaded: true,
        connectors: snapshot.connectors.iter().map(connector_row_view).collect(),
        custom: snapshot
            .custom
            .iter()
            .map(|row| CustomConnectorView {
                name: row.name.clone(),
                hosts: row.hosts.clone(),
                schema: row.schema.clone(),
                mode: row.mode.clone(),
                connected: row.connected,
                disabled: row.disabled,
            })
            .collect(),
        note: None,
        requested: true,
    }
}

pub(crate) fn held_connector_detail_from(
    detail: &muse_account::ConnectorDetail,
) -> HeldConnectorDetail {
    HeldConnectorDetail {
        connector: Some(connector_row_view(&detail.connector)),
        action: detail.action.as_ref().map(|action| ConnectorActionView {
            r#type: action.r#type.clone(),
            url: action.url.clone(),
        }),
        sections: detail
            .sections
            .iter()
            .map(|section| ConnectorSectionView {
                label: section.label.clone(),
                groups: section
                    .groups
                    .iter()
                    .map(|group| ConnectorGroupView {
                        label: group.label.clone(),
                        methods: group
                            .methods
                            .iter()
                            .map(|method| ConnectorMethodView {
                                key: method.key.clone(),
                                label: method.label.clone(),
                                mode: method.mode.clone(),
                                mode_options: method.mode_options.clone(),
                            })
                            .collect(),
                    })
                    .collect(),
            })
            .collect(),
        note: None,
    }
}

pub(crate) fn connector_row_text(row: &ConnectorRowView) -> String {
    let mut line = format!("{} \u{00b7} {}", row.name, row.state);
    if row.needs_reauth {
        line.push_str(" \u{00b7} needs reauth");
    }
    if row.is_custom {
        line.push_str(" \u{00b7} custom");
    }
    if !row.description.is_empty() {
        line.push_str(&format!("\n{}", row.description));
    }
    line
}

/// One sentence for the Connectors page: the count, the connected tally, the
/// unread state or a refusal's own words.
pub(crate) fn connectors_sentence(held: &HeldConnectors) -> String {
    if let Some(note) = &held.note {
        return note.clone();
    }
    if !held.loaded {
        return "The app has not read the connectors yet.".to_owned();
    }
    let connected = held
        .connectors
        .iter()
        .filter(|row| row.state == "connected")
        .count();
    format!(
        "{} connector(s) read, {} connected, {} custom.",
        held.connectors.len(),
        connected,
        held.custom.len()
    )
}

pub(crate) fn connector_detail_text(detail: &HeldConnectorDetail) -> String {
    if let Some(note) = &detail.note {
        return note.clone();
    }
    let Some(row) = &detail.connector else {
        return String::new();
    };
    let mut lines = vec![format!("{}\n{}", row.name, row.description)];
    lines.push(format!(
        "State: {} \u{00b7} kind: {}",
        row.state, row.management_kind
    ));
    if let Some(action) = &detail.action {
        if action.url.is_empty() {
            lines.push(format!("Connect action: {}", action.r#type));
        } else {
            lines.push(format!(
                "Connect action: {} ({})",
                action.r#type, action.url
            ));
        }
    }
    for section in &detail.sections {
        if !section.label.is_empty() {
            lines.push(section.label.clone());
        }
        for group in &section.groups {
            lines.push(format!("{}:", group.label));
            for method in &group.methods {
                lines.push(format!("  {} \u{00b7} {}", method.label, method.mode));
            }
        }
    }
    lines.join("\n")
}

/// Forget the detail when the catalog is repainted: a row press names a
/// connector the stale detail may not belong to.
pub(crate) fn connector_detail_forget() {
    CONNECTOR_DETAIL.with(|store| *store.borrow_mut() = HeldConnectorDetail::default());
}

/// One feed-search row as both windows print it.
#[derive(Clone, Debug, Default, PartialEq, Eq, serde::Serialize)]
pub(crate) struct FeedSearchUnitView {
    pub unit_id: String,
    pub title: String,
    pub kicker: String,
    pub body_md: String,
    pub category: String,
    pub emoji: String,
    pub edition_kind: String,
    pub edition_local_date: String,
    pub seen: bool,
    pub origin: String,
}

#[derive(Clone, Debug, Default, serde::Serialize)]
pub(crate) struct HeldFeedSearch {
    pub query: String,
    pub units: Vec<FeedSearchUnitView>,
    pub note: Option<String>,
    #[serde(skip)]
    pub requested: bool,
}

pub(crate) fn feed_search_snapshot() -> HeldFeedSearch {
    FEED_SEARCH_STORE.with(|store| store.borrow().clone())
}

pub(crate) fn feed_search_cache(held: HeldFeedSearch) {
    FEED_SEARCH_STORE.with(|store| *store.borrow_mut() = held);
}

pub(crate) fn held_feed_search_from(answer: &muse_account::FeedSearchAnswer) -> HeldFeedSearch {
    HeldFeedSearch {
        query: answer.query.clone(),
        units: answer
            .units
            .iter()
            .map(|unit| FeedSearchUnitView {
                unit_id: unit.unit_id.clone(),
                title: unit.title.clone(),
                kicker: unit.kicker.clone(),
                body_md: unit.body_md.clone(),
                category: unit.category.clone(),
                emoji: unit.emoji.clone(),
                edition_kind: unit.edition_kind.clone(),
                edition_local_date: unit.edition_local_date.clone(),
                seen: unit.seen,
                origin: unit.origin.clone(),
            })
            .collect(),
        note: None,
        requested: true,
    }
}

/// The search section's one sentence: what it read, that it is searching,
/// that no query was typed, or the refusal's own words.
pub(crate) fn feed_search_sentence(held: &HeldFeedSearch) -> String {
    if let Some(note) = &held.note {
        return note.clone();
    }
    if held.query.is_empty() {
        return String::new();
    }
    if !held.requested {
        return format!("Searching the feed for \u{201c}{}\u{201d}…", held.query);
    }
    format!(
        "{} unit(s) matching \u{201c}{}\u{201d}.",
        held.units.len(),
        held.query
    )
}

pub(crate) fn feed_search_row_text(unit: &FeedSearchUnitView) -> String {
    let mut lines = Vec::new();
    let mut meta = String::new();
    if !unit.emoji.is_empty() {
        meta.push_str(&unit.emoji);
        meta.push(' ');
    }
    if !unit.kicker.is_empty() {
        meta.push_str(&unit.kicker);
    }
    if !unit.category.is_empty() {
        if !meta.is_empty() {
            meta.push_str(" \u{00b7} ");
        }
        meta.push_str(&unit.category);
    }
    if !unit.edition_local_date.is_empty() {
        if !meta.is_empty() {
            meta.push_str(" \u{00b7} ");
        }
        meta.push_str(&unit.edition_local_date);
    }
    if unit.seen {
        meta.push_str(" \u{00b7} seen");
    }
    if !meta.is_empty() {
        lines.push(meta);
    }
    lines.push(unit.title.clone());
    if !unit.body_md.is_empty() {
        lines.push(unit.body_md.clone());
    }
    lines.join("\n")
}

/// One feed unit's detail as both windows print it.
#[derive(Clone, Debug, Default, serde::Serialize)]
pub(crate) struct HeldFeedUnitDetail {
    pub unit: Option<muse_account::FeedUnitDetail>,
    pub note: Option<String>,
}

thread_local! {
    pub(crate) static FEED_UNIT_STORE: std::cell::RefCell<HeldFeedUnitDetail> =
        std::cell::RefCell::new(HeldFeedUnitDetail::default());
    pub(crate) static FEED_SEARCH_CHAT: std::cell::RefCell<Option<std::rc::Weak<crate::app::Chat>>> =
        const { std::cell::RefCell::new(None) };
}

pub(crate) fn feed_unit_snapshot() -> HeldFeedUnitDetail {
    FEED_UNIT_STORE.with(|store| store.borrow().clone())
}

/// One Feed write the native page sends: the exact argument the bridge op
/// takes, recorded so a widget test can assert what a press emitted without
/// a live account.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum FeedWrite {
    Seen { unit_id: String },
    Tap { unit_id: String, kind: String },
    Regenerate,
    Reorder { unit_id: String, position: i64 },
    DeletePrompt { prompt_id: String },
}

thread_local! {
    pub(crate) static FEED_WRITES: std::cell::RefCell<Vec<FeedWrite>> =
        const { std::cell::RefCell::new(Vec::new()) };
    pub(crate) static FEED_PROMPT_ID: std::cell::RefCell<String> =
        const { std::cell::RefCell::new(String::new()) };
}

/// The native controls' one exit: the request is recorded, then the chat
/// panel sends it through the bridge exactly once. The web page's read-only
/// slice never reaches this.
pub(crate) fn send_feed_write(chat: &std::rc::Rc<crate::app::Chat>, write: FeedWrite) {
    FEED_WRITES.with(|slot| slot.borrow_mut().push(write.clone()));
    match write {
        FeedWrite::Seen { unit_id } => chat.feed_seen(unit_id),
        FeedWrite::Tap { unit_id, kind } => chat.feed_tap(unit_id, kind),
        FeedWrite::Regenerate => chat.feed_regenerate(),
        FeedWrite::Reorder { unit_id, position } => chat.feed_reorder(unit_id, position),
        FeedWrite::DeletePrompt { prompt_id } => chat.feed_prompt_delete(prompt_id),
    }
}

#[cfg(test)]
pub(crate) fn take_feed_writes() -> Vec<FeedWrite> {
    FEED_WRITES.with(|slot| slot.borrow_mut().drain(..).collect())
}

pub(crate) fn feed_unit_cache(held: HeldFeedUnitDetail) {
    FEED_UNIT_STORE.with(|store| *store.borrow_mut() = held);
}

pub(crate) fn held_feed_unit_from(answer: &muse_account::FeedUnitAnswer) -> HeldFeedUnitDetail {
    HeldFeedUnitDetail {
        unit: Some(answer.unit.clone()),
        note: None,
    }
}

/// The detail section's text: the projected scalars, the body as plain text,
/// the service's own "why", and the graphic's kind rather than its markup.
pub(crate) fn feed_unit_text(held: &HeldFeedUnitDetail) -> String {
    if let Some(note) = &held.note {
        return note.clone();
    }
    let Some(unit) = &held.unit else {
        return String::new();
    };
    let mut meta = Vec::new();
    if !unit.kicker.is_empty() {
        meta.push(unit.kicker.clone());
    }
    if !unit.category.is_empty() {
        meta.push(unit.category.clone());
    }
    if !unit.edition_local_date.is_empty() {
        meta.push(unit.edition_local_date.clone());
    }
    if unit.seen {
        meta.push("seen".to_owned());
    }
    let mut lines = Vec::new();
    if !unit.emoji.is_empty() {
        lines.push(unit.emoji.clone());
    }
    lines.push(unit.title.clone());
    if !meta.is_empty() {
        lines.push(meta.join(" \u{00b7} "));
    }
    if !unit.body_md.is_empty() {
        lines.push(unit.body_md.clone());
    }
    if !unit.why.is_empty() {
        lines.push(format!("Why this: {}", unit.why));
    }
    if !unit.attachment_kind.is_empty() {
        lines.push(format!("Graphic: {}", unit.attachment_kind));
    }
    if !unit.image_url.is_empty() {
        lines.push(format!("Image: {}", unit.image_url));
    }
    if !unit.social_source_name.is_empty() {
        lines.push(format!("Source: {}", unit.social_source_name));
    }
    lines.join("\n")
}
