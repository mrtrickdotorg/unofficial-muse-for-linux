//! The account-listing surfaces' held state, GTK-free.
//!
//! Goals and Ideas rosters, the Local host page's read model, the Feed units
//! and the Tasks listing (with its local-reminder rows): the structs, their
//! stores and the projections the React pages read. No GTK type appears here;
//! `pages` re-exports each name so the widget code and the command layer keep
//! their call sites through the migration.

use crate::pages::{
    FEED_PROMPT_ID, NextRun, feed_body_markup, feed_meta_line, feed_row_cta, feed_status_line,
    next_scheduled, relative_time, reminder_row_text, run_label, schedule_label,
};
use crate::pages::{
    HOST_ACTIVITY_HEAD, HOST_APPROVALS_HEAD, HOST_CONTENT_HEAD, HOST_POLICY_SENTENCE,
    HOST_SEARCH_HEAD, approval_countdown,
};
use muse_account::ListingItem;
use std::time::{SystemTime, UNIX_EPOCH};

/// The Goals page as the web view opens it: the roster and the Tracking
/// section from the last fill, the service's own totals, and the Tracking
/// failure when that section could not be read -- so an unread section is
/// never shown as an empty one.
#[derive(Clone, Debug, Default)]
pub(crate) struct HeldGoals {
    pub goals: Vec<ListingItem>,
    pub goals_total: u64,
    pub tracking: Vec<ListingItem>,
    pub tracking_total: u64,
    pub tracking_error: Option<String>,
}

thread_local! {
    pub(crate) static GOAL_STORE: std::cell::RefCell<HeldGoals> =
        std::cell::RefCell::new(HeldGoals::default());
    /// Whether a Goals listing was read into the store above: the shell can be
    /// the only surface, and there no native paint fills it.
    pub(crate) static GOAL_LOADED: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// The held Goals rows, for the web UI slice: never a second trip to the
/// wire, and empty rows mean the native page has not loaded yet.
pub(crate) fn goals_snapshot() -> HeldGoals {
    GOAL_STORE.with(|store| store.borrow().clone())
}

/// Replace the held Goals rows with a listing the web view read over the
/// wire, so the native page, the boot payload and the channel agree
/// afterwards. Called on the main loop, from the thread's answer.
pub(crate) fn goals_cache(held: HeldGoals) {
    GOAL_STORE.with(|store| *store.borrow_mut() = held);
    GOAL_LOADED.with(|loaded| loaded.set(true));
}

/// Whether a Goals listing has been read in this process: the shell can be the
/// only surface, and there no native paint fills the held rows, so the page
/// has to tell "not read" from "an account with no goals".
pub(crate) fn goals_loaded() -> bool {
    GOAL_LOADED.with(|loaded| loaded.get())
}

/// The Ideas page as the web view opens it. `loaded` is the difference
/// between an account with no ideas and a page that has not read them, which
/// an empty list alone cannot make.
#[derive(Clone, Debug, Default)]
pub(crate) struct HeldIdeas {
    pub ideas: Vec<ListingItem>,
    pub total: u64,
    pub loaded: bool,
    /// The last read's failure, kept beside whatever rows are held.
    pub error: Option<String>,
}

thread_local! {
    pub(crate) static IDEAS_STORE: std::cell::RefCell<HeldIdeas> =
        std::cell::RefCell::new(HeldIdeas::default());
}

/// The held Ideas rows, for the web UI slice: never a second trip to the
/// wire.
pub(crate) fn ideas_snapshot() -> HeldIdeas {
    IDEAS_STORE.with(|store| store.borrow().clone())
}

/// Replace the held Ideas rows with a listing the web view read over the
/// wire, so the native page, the boot payload and the channel agree
/// afterwards. Called on the main loop, from the thread's answer.
pub(crate) fn ideas_cache(held: HeldIdeas) {
    IDEAS_STORE.with(|store| *store.borrow_mut() = held);
}

/// One granted folder on the local host page, worded by the native row's own
/// helper so the two lists cannot describe a grant differently.
#[derive(Clone, Debug, Default, serde::Serialize)]
pub(crate) struct LocalHostGrantRow {
    pub label: String,
    pub root: String,
    pub writable: bool,
    pub policy: bool,
    pub text: String,
}

/// One pending approval as the page reviews it: the exact operation and path,
/// the move's destination when there is one, the content an edit proposes, and
/// the countdown the native card recomputes on every repaint.
#[derive(Clone, Debug, Default, serde::Serialize)]
pub(crate) struct LocalHostCardRow {
    /// The broker's approval id: what Allow once and Deny name, never the path.
    pub id: String,
    pub operation: String,
    pub path: String,
    pub target: Option<String>,
    pub preview: Option<String>,
    pub deciding: bool,
    pub countdown: String,
}

/// The Local host page as the web view opens it: the host's own read model,
/// projected once. Nothing here is a second source of truth -- the native
/// controller paints the same snapshot, and every press stays with it.
#[derive(Clone, Debug, Default, serde::Serialize)]
pub(crate) struct HeldLocalHost {
    pub identity: String,
    pub phase: String,
    pub notice: String,
    pub device: Option<String>,
    pub grants: Vec<LocalHostGrantRow>,
    pub pending: Vec<LocalHostCardRow>,
    pub log: Vec<String>,
    /// Whether the saved write permission is on, and its own sentence: the
    /// switch's state and words travel as data, like everything else here.
    pub policy_on: bool,
    pub policy_sentence: String,
    pub approvals_head: String,
    pub activity_head: String,
    /// The filename search the page last ran: what was searched, the hits, and
    /// the folders the walk could not read. The app's own state, projected.
    pub search_head: String,
    pub search: Option<super::local_host::FileSearch>,
    pub searching: bool,
    /// The search's one status sentence, worded once for both windows.
    pub search_summary: String,
    /// The content search (the matching lines inside the granted folders), its
    /// one status sentence, and whether a walk is running.
    pub content_head: String,
    pub content: Option<super::local_host::ContentSearch>,
    pub searching_content: bool,
    pub content_summary: String,
}

thread_local! {
    pub(crate) static LOCALHOST_STORE: std::cell::RefCell<HeldLocalHost> =
        std::cell::RefCell::new(HeldLocalHost::default());
}

/// The host's projection, as the native paint last built it.
pub(crate) fn localhost_snapshot() -> HeldLocalHost {
    LOCALHOST_STORE.with(|store| store.borrow().clone())
}

/// Project the host's read model into the page's held cache. One path for both
/// surfaces: the native paint calls it on every tick, and every route that
/// changes the host calls it too -- a page that is the only surface open has no
/// tick of its own, so a press must re-project before the next snapshot read.
pub(crate) fn project_localhost(snapshot: &super::local_host::HostSnapshot) {
    localhost_cache(held_localhost_from(snapshot));
}

/// Run one host press, drain what it set in motion, and re-project the page's
/// held cache from the controller it changed. The press's own outcome comes
/// back untouched, refusals included: a refused press still re-projects, so the
/// page reads the controller's notice rather than the state it pressed against.
pub(crate) fn press_localhost<T>(
    controller: &mut super::local_host::Controller,
    press: impl FnOnce(&mut super::local_host::Controller) -> T,
) -> T {
    let outcome = press(controller);
    controller.poll();
    project_localhost(&controller.snapshot());
    outcome
}

/// Replace the projection with what a paint just produced.
pub(crate) fn localhost_cache(view: HeldLocalHost) {
    LOCALHOST_STORE.with(|store| *store.borrow_mut() = view);
}

/// Project the host's read model into the page's own shapes. Pure, so the
/// wording (a grant's line, a card's preview, the countdown) is unit-tested
/// beside the native helpers it borrows.
pub(crate) fn held_localhost_from(snapshot: &super::local_host::HostSnapshot) -> HeldLocalHost {
    HeldLocalHost {
        identity: super::local_host::identity_copy().to_owned(),
        phase: match snapshot.phase {
            super::local_host::Phase::Disconnected => "disconnected",
            super::local_host::Phase::Connecting => "connecting",
            super::local_host::Phase::Registered => "registered",
        }
        .to_owned(),
        notice: snapshot.notice.clone(),
        device: snapshot.node_id.clone(),
        grants: snapshot
            .grants
            .iter()
            .map(|grant| LocalHostGrantRow {
                label: grant.label.clone(),
                root: grant.root.display().to_string(),
                writable: grant.writable,
                policy: snapshot.policies.iter().any(|root| root == &grant.root),
                text: grant_row_text(
                    &grant.label,
                    &grant.root,
                    grant.writable,
                    snapshot.policies.iter().any(|root| root == &grant.root),
                ),
            })
            .collect(),
        pending: snapshot
            .cards
            .iter()
            .map(|card| LocalHostCardRow {
                id: card.request.approval_id.clone(),
                operation: card.request.operation.clone(),
                path: card.request.path.clone(),
                target: card.request.target_path.clone(),
                preview: (!card.request.content.is_empty())
                    .then(|| preview_content(&card.request.content)),
                deciding: card.deciding,
                countdown: approval_countdown(card.deadline),
            })
            .collect(),
        log: snapshot.log.iter().rev().take(20).cloned().collect(),
        policy_on: !snapshot.policies.is_empty(),
        policy_sentence: HOST_POLICY_SENTENCE.to_owned(),
        approvals_head: HOST_APPROVALS_HEAD.to_owned(),
        activity_head: HOST_ACTIVITY_HEAD.to_owned(),
        search_head: HOST_SEARCH_HEAD.to_owned(),
        search: snapshot.search.clone(),
        searching: snapshot.searching,
        search_summary: search_summary(&snapshot.search, snapshot.searching),
        content_head: HOST_CONTENT_HEAD.to_owned(),
        content: snapshot.content.clone(),
        searching_content: snapshot.searching_content,
        content_summary: content_summary(&snapshot.content, snapshot.searching_content),
    }
}

/// What a content search has to say for itself, worded once for both windows:
/// the query, how many lines matched, how many names were looked at, a bound
/// that was reached, and every folder the broker refused.
pub(crate) fn content_summary(
    search: &Option<super::local_host::ContentSearch>,
    searching: bool,
) -> String {
    if searching {
        return "Searching inside your files…".to_owned();
    }
    let Some(search) = search else {
        return "No content search yet. Text is matched inside the folders you granted, in UTF-8 files only."
            .to_owned();
    };
    let mut line = format!(
        "{} matching line(s) for \u{201c}{}\u{201d} in {} name(s) scanned.",
        search.hits.len(),
        search.query,
        search.scanned
    );
    if search.truncated {
        line.push_str(" The walk stopped at its own bound, so more lines may match.");
    }
    if !search.refused.is_empty() {
        let folders: Vec<String> = search
            .refused
            .iter()
            .map(|refusal| format!("{} ({})", refusal.folder, refusal.code))
            .collect();
        line.push_str(&format!(" Not searched: {}.", folders.join(", ")));
    }
    line
}

/// What the search has to say for itself: the query, how many names matched,
/// how many the walk looked at, and any folder it could not read. One sentence,
/// so the native page and the web page report the same walk.
pub(crate) fn search_summary(
    search: &Option<super::local_host::FileSearch>,
    searching: bool,
) -> String {
    if searching {
        return "Searching your folders…".to_owned();
    }
    let Some(search) = search else {
        return "No search yet. Names are matched inside the folders you granted, never outside them."
            .to_owned();
    };
    let mut line = format!(
        "{} match(es) for \u{201c}{}\u{201d} in {} name(s) scanned.",
        search.hits.len(),
        search.query,
        search.scanned
    );
    if search.truncated {
        line.push_str(" The walk stopped at its own bound, so more names may match.");
    }
    if !search.refused.is_empty() {
        let folders: Vec<String> = search
            .refused
            .iter()
            .map(|refusal| format!("{} ({})", refusal.folder, refusal.code))
            .collect();
        line.push_str(&format!(" Not searched: {}.", folders.join(", ")));
    }
    line
}

pub(crate) use crate::listings_view::*;
pub(crate) use crate::page_state::*;
/// Project one search listing into the page's rows, with the native wording.
pub(crate) use crate::settings_view::*;

pub(crate) fn held_search_from(query: &str, listing: &muse_account::ServiceListing) -> HeldSearch {
    let rows = listing
        .items
        .iter()
        .filter_map(|item| {
            let id = item.id.clone().filter(|id| !id.is_empty())?;
            let meta: Vec<&str> = [&item.kicker, &item.kind, &item.stamp]
                .into_iter()
                .flatten()
                .map(String::as_str)
                .filter(|text| !text.is_empty())
                .collect();
            Some(SearchRow {
                id,
                icon: item
                    .icon
                    .as_deref()
                    .filter(|icon| !icon.is_empty())
                    .unwrap_or("🔎")
                    .to_owned(),
                title: item.title.clone(),
                meta: meta.join(" \u{00b7} "),
                image_url: item.image_url.clone().unwrap_or_default(),
            })
        })
        .collect();
    HeldSearch {
        query: query.to_owned(),
        rows,
        total: listing.total,
        loaded: true,
        error: None,
    }
}

/// One Feed card as the web view shows it. The meta line, the relative
/// time, the action label and the first-screenful rule for live graphics
/// are the native page's own, so the two renderers cannot drift.
#[derive(Clone, Debug, Default, serde::Serialize)]
pub(crate) struct FeedCard {
    pub id: String,
    pub icon: String,
    pub meta: String,
    pub title: String,
    pub when: String,
    pub body: String,
    /// The service's own action label on actionable units.
    pub action: String,
    /// Why the service showed this unit, for the card's own line.
    pub why: String,
    /// The hero's address; the page asks `feed.hero` for its bytes rather
    /// than carrying megabytes in the boot payload.
    pub image_url: String,
    /// Service markup for the card's graphic, and the extracted text the
    /// native page falls back to when the markup cannot render.
    pub widget_html: String,
    pub widget_text: String,
    /// True for the first two graphical cards, which the native paint
    /// renders live; the rest read as their extracted text.
    pub live: bool,
}

/// The Feed page as the web view opens it.
#[derive(Clone, Debug, Default)]
pub(crate) struct HeldFeed {
    pub cards: Vec<FeedCard>,
    pub prompt: String,
    pub prompt_id: String,
    pub status: String,
    pub total: u64,
    pub loaded: bool,
    /// The last read's failure, kept beside whatever cards are held.
    pub error: Option<String>,
}

thread_local! {
    pub(crate) static FEED_STORE: std::cell::RefCell<HeldFeed> =
        std::cell::RefCell::new(HeldFeed::default());
}

/// The held Feed cards, for the web UI slice: never a second trip to the
/// wire, and never a second download of a hero.
pub(crate) fn feed_snapshot() -> HeldFeed {
    FEED_STORE.with(|store| store.borrow().clone())
}

/// Replace the held Feed cards with a listing the native paint produced.
/// The prompt and the generation line travel with the cards, as they do on
/// the native page.
pub(crate) fn feed_cache(held: HeldFeed) {
    FEED_PROMPT_ID.with(|slot| *slot.borrow_mut() = held.prompt_id.clone());
    FEED_STORE.with(|store| *store.borrow_mut() = held);
}

/// Project a feed listing into the page's cards, with the native wording.
/// `now` is the caller's clock, so the relative times are testable.
pub(crate) fn held_feed_from(
    listing: &muse_account::ServiceListing,
    now: i64,
    graphics: bool,
) -> HeldFeed {
    let mut live = 0;
    let cards = listing
        .items
        .iter()
        .map(|item| {
            let frame = item
                .widget_html
                .as_deref()
                .is_some_and(|html| !html.is_empty());
            if graphics && frame {
                live += 1;
            }
            FeedCard {
                id: item.id.clone().unwrap_or_default(),
                icon: item
                    .icon
                    .as_deref()
                    .filter(|icon| !icon.is_empty())
                    .unwrap_or("📰")
                    .to_owned(),
                meta: feed_meta_line(item).unwrap_or_default(),
                title: item.title.clone(),
                when: relative_time(item.stamp.as_deref(), now),
                // The native body markup: escaped text with its links
                // (and bold) already resolved, so both renderers show
                // the same words and the page needs no Markdown parser.
                body: feed_body_markup(item.body.as_deref().unwrap_or_default()),
                action: feed_row_cta(item).unwrap_or_default(),
                why: item.why.clone().unwrap_or_default(),
                image_url: item.image_url.clone().unwrap_or_default(),
                widget_html: item.widget_html.clone().unwrap_or_default(),
                widget_text: item.widget_text.clone().unwrap_or_default(),
                live: graphics && frame && live <= 2,
            }
        })
        .collect();
    HeldFeed {
        cards,
        prompt: listing
            .feed_prompt
            .as_ref()
            .and_then(|prompt| prompt.text.clone())
            .unwrap_or_default(),
        prompt_id: listing
            .feed_prompt
            .as_ref()
            .map(|prompt| prompt.prompt_id.clone())
            .unwrap_or_default(),
        status: feed_status_line(listing.feed_status.as_ref()).unwrap_or_default(),
        total: listing.total,
        loaded: true,
        error: None,
    }
}

/// Fill the web cache from a listing the native page just painted.
pub(crate) fn cache_feed_for_web(listing: &muse_account::ServiceListing) {
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|span| span.as_secs() as i64)
        .unwrap_or(0);
    feed_cache(held_feed_from(
        listing,
        now,
        super::widget::helpers_expected(),
    ));
}

/// One Tasks row as the web view shows it: the native page's own words, so
/// the two renderers cannot drift on state, status or due wording.
#[derive(Clone, Debug, Default, serde::Serialize)]
pub(crate) struct TaskRow {
    pub id: String,
    pub label: String,
}

/// The Tasks page as the web view opens it. `loaded` is the difference
/// between an empty account and a page that has not read it yet, which an
/// empty list alone cannot make.
#[derive(Clone, Debug, Default)]
pub(crate) struct HeldTasks {
    pub schedules: Vec<TaskRow>,
    pub runs: Vec<TaskRow>,
    pub local: Vec<TaskRow>,
    /// The run the account has next, projected from the same read: Upcoming's
    /// row, so both windows read one answer.
    pub next_run: Option<NextRun>,
    pub loaded: bool,
    /// The last read's failure, kept beside whatever rows are held.
    pub error: Option<String>,
}

thread_local! {
    pub(crate) static TASK_STORE: std::cell::RefCell<HeldTasks> =
        std::cell::RefCell::new(HeldTasks::default());
}

/// The service rows in the native paint's own labels: schedule title plus
/// its on/off word, run status plus its summary.
pub(crate) fn held_tasks_from(snapshot: &muse_account::TasksSnapshot) -> HeldTasks {
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|elapsed| elapsed.as_secs() as i64)
        .unwrap_or(0);
    HeldTasks {
        schedules: snapshot
            .schedules
            .iter()
            .map(|schedule| TaskRow {
                id: schedule.id.clone(),
                label: schedule_label(schedule),
            })
            .collect(),
        runs: snapshot
            .runs
            .iter()
            .map(|run| TaskRow {
                id: run.run_id.clone(),
                label: run_label(run),
            })
            .collect(),
        local: Vec::new(),
        next_run: next_scheduled(&snapshot.schedules, now),
        loaded: true,
        error: None,
    }
}

/// The held Tasks rows. Empty rows and `loaded: false` mean the native page
/// has not read the service yet, never that the account has no schedules.
pub(crate) fn tasks_snapshot() -> HeldTasks {
    TASK_STORE.with(|store| store.borrow().clone())
}

/// Replace the held Tasks rows with a read of the service, keeping the local
/// reminders the answer did not carry: those are local state, not the wire's.
pub(crate) fn tasks_cache(held: HeldTasks) {
    TASK_STORE.with(|store| {
        let mut current = store.borrow_mut();
        let local = std::mem::take(&mut current.local);
        *current = held;
        if current.local.is_empty() {
            current.local = local;
        }
    });
}

/// The local reminders in the native page's own words, earliest due first.
pub(crate) fn local_task_rows() -> Vec<TaskRow> {
    let Some(dir) = muse_tasks::default_store_dir() else {
        return Vec::new();
    };
    let Ok(store) = muse_tasks::TaskStore::open(&dir) else {
        return Vec::new();
    };
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);
    let mut tasks = store.list();
    tasks.sort_by_key(|task| task.due_unix_secs);
    tasks
        .iter()
        .map(|task| TaskRow {
            id: task.id.to_string(),
            label: reminder_row_text(task, now),
        })
        .collect()
}

/// Re-read the local reminders into the held Tasks rows. Local state, so no
/// wire trip: a page open shows the store as it is now.
pub(crate) fn tasks_local_refresh() {
    let local = local_task_rows();
    TASK_STORE.with(|store| store.borrow_mut().local = local);
}

/// One grant row's line: the broker's label, the folder, and the
/// promise the person set at grant time, plus whether writes ride
/// without a card. Capability tokens never render.
pub(crate) fn grant_row_text(
    label: &str,
    root: &std::path::Path,
    writable: bool,
    policy: bool,
) -> String {
    let mut line = format!(
        "{} · {} · {}",
        label,
        root.display(),
        if writable { "read-write" } else { "read-only" }
    );
    if policy {
        line.push_str(" · writes without a card");
    }
    line
}

/// Approval content for the card: the exact proposal text the
/// person reviews, capped for the card with the cap named.
/// Wrapping the whole result in one scrollable view would let a
/// megabyte proposal set the row height; the cap keeps the card
/// a card.
pub(crate) fn preview_content(content: &str) -> String {
    const LIMIT: usize = 2000;
    if content.chars().count() <= LIMIT {
        return content.to_owned();
    }
    let shown: String = content.chars().take(LIMIT).collect();
    format!("{shown}\n…(showing the first {LIMIT} characters)")
}
