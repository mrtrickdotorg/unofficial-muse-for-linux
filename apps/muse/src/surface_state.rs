//! The surfaces' pure state, GTK-free.
//!
//! Everything the pages module held that names no widget and no widget
//! context: page copy, listings, caches, sentences and projections the React
//! pages read through the command layer. `pages` re-exports these names while
//! the renderer is deleted around them.

use crate::pages::{ACTIVITY_STORE, CONNECTOR_DETAIL, CONNECTOR_STORE, FEED_SEARCH_STORE};
use std::time::Instant;

use muse_account::{ListingItem, Schedule, TaskRun};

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
    "shared_agents",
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
        "shared_agents" => "Shared Agents",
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

thread_local! {}

thread_local! {}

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

/// The update, sign-in and first-run surfaces' own words, shared with their
/// pages so a page cannot describe the same step differently from the window
/// that still draws it.
pub(crate) const UPDATE_NOT_APPIMAGE: &str =
    "This copy updates through its own channel (store or checkout), not here.";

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

#[cfg(test)]
pub(crate) const FIRST_RUN_HEAD: &str = "Performing first-run setup";

#[cfg(test)]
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

#[cfg(test)]
pub(crate) fn first_run_cache(view: HeldFirstRun) {
    FIRST_RUN_STORE.with(|store| *store.borrow_mut() = view);
}

/// The first-run step as the modal shows it: the same two sentences, and
/// `done` once the setup returned.
#[cfg(test)]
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
}

/// The held activity log. Empty days and `loaded: false` mean unread, never
/// an account without events.
pub(crate) fn activity_snapshot() -> HeldActivity {
    ACTIVITY_STORE.with(|store| store.borrow().clone())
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
    }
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

pub(crate) fn connectors_snapshot() -> HeldConnectors {
    CONNECTOR_STORE.with(|store| store.borrow().clone())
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
    #[cfg(test)]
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
        #[cfg(test)]
        requested: true,
    }
}

/// The search section's one sentence: what it read, that it is searching,
/// that no query was typed, or the refusal's own words.
#[cfg(test)]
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

/// One feed unit's detail as both windows print it.
#[derive(Clone, Debug, Default, serde::Serialize)]
pub(crate) struct HeldFeedUnitDetail {
    pub unit: Option<muse_account::FeedUnitDetail>,
    pub note: Option<String>,
}

thread_local! {
    pub(crate) static FEED_UNIT_STORE: std::cell::RefCell<HeldFeedUnitDetail> =
        std::cell::RefCell::new(HeldFeedUnitDetail::default());
}

pub(crate) fn feed_unit_snapshot() -> HeldFeedUnitDetail {
    FEED_UNIT_STORE.with(|store| store.borrow().clone())
}

thread_local! {
    pub(crate) static FEED_PROMPT_ID: std::cell::RefCell<String> =
        const { std::cell::RefCell::new(String::new()) };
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
#[cfg(test)]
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
