//! The pages' held state, GTK-free.
//!
//! The transcript rows, approvals, composer, model and turn views, the status
//! cache, the Threads listing, Search results and the Memory page's state: the
//! snapshots, stores, projections and sentences the React pages read. No GTK
//! type appears here, so these surfaces outlive the renderer; `pages` re-exports
//! every name, which keeps the widget code and the command layer on the same
//! call sites through the migration.

use crate::listings_view::thread_delete_forget;
use std::collections::VecDeque;

/// One transcript row as the web page draws it: the same three shapes the
/// native list builds (a day divider, a message, a service notice), carried
/// across with the native values so the two renderers cannot disagree on a
/// word.
#[derive(Clone, Debug, Default, serde::Serialize)]
pub(crate) struct ChatRow {
    /// `day`, `message` or `notice`.
    pub kind: &'static str,
    pub id: String,
    /// `user`, `assistant`, or empty for rows that are not a message.
    pub role: String,
    pub text: String,
    pub day: String,
    pub sent_at: Option<String>,
    pub attachments: Vec<String>,
    pub options: Vec<String>,
    pub selected: Option<String>,
    /// The turn this message answers, named the way the transcript shows
    /// it: the quoted text capped to a line, never a bare id.
    pub reply_to: Option<String>,
}

/// One staged picture as the page's chip reads it: the name, the pixel size
/// and the byte count. The bytes never cross -- a page stages a paste by
/// asking the app, which owns the clipboard, the chips and the dispatch, so
/// there is no second copy of a picture anywhere.
#[derive(Clone, Debug, Default, PartialEq, Eq, serde::Serialize)]
pub(crate) struct StagedChip {
    pub name: String,
    pub width: i32,
    pub height: i32,
    pub bytes: usize,
}

/// One outcome word a pending approval offers, as its button reads it: the
/// service's own word plus the native label, so the page cannot invent a
/// sixth outcome or word one of the five differently.
#[derive(Clone, Debug, Default, PartialEq, Eq, serde::Serialize)]
pub(crate) struct ApprovalChoice {
    pub word: String,
    pub label: String,
}

/// One pending approval as the page's card shows it: the native headline,
/// the service's summary, every detail row verbatim, and the outcomes the
/// app's own card offers.
#[derive(Clone, Debug, Default, PartialEq, Eq, serde::Serialize)]
pub(crate) struct ApprovalCard {
    pub id: String,
    pub headline: String,
    pub summary: String,
    pub details: Vec<String>,
    pub choices: Vec<ApprovalChoice>,
}

/// The approvals the native panel last painted, as the page reads them.
/// `loaded` separates "the service reports none waiting" from "nothing has
/// been read yet", and `note` carries the panel's own link-first sentence.
#[derive(Clone, Debug, Default, PartialEq, Eq, serde::Serialize)]
pub(crate) struct ApprovalsView {
    pub cards: Vec<ApprovalCard>,
    pub loaded: bool,
    pub note: Option<String>,
}

/// The Chat surface as the web view opens it: the open thread, the rows the
/// native transcript last built, and the status line the composer is showing.
/// `loaded` separates a thread nobody has read yet from an empty one.
#[derive(Clone, Debug, Default)]
pub(crate) struct HeldChat {
    pub thread: Option<String>,
    pub title: String,
    pub account: String,
    pub status: Option<String>,
    /// Whether the app has a send in flight: the same flag the native card
    /// swaps Send for Stop on.
    pub sending: bool,
    /// Pictures staged in the app's own composer. A page can add one through
    /// `chat.attach` and drop one through `chat.unstage`; the bytes and the
    /// send stay with the app.
    pub staged: Vec<StagedChip>,
    /// The open thread's unread count from the service listing: the number
    /// the native sidebar badges the row with.
    pub unread: u64,
    /// The pending approvals the native panel last painted.
    pub approvals: ApprovalsView,
    pub rows: Vec<ChatRow>,
    pub loaded: bool,
    pub error: Option<String>,
}

/// Last-known transcripts per thread, so a switch back paints the rows the
/// reader already saw, ahead of the fresh read that replaces them — the way
/// the web keeps the conversations it has opened. Bounded to the most recent
/// few threads; the oldest leaves when the cap is over. A write with no read
/// behind it (loaded false — mid-switch, before the read lands) is never
/// remembered, or a switch back would paint the blank it left behind.
#[derive(Default)]
pub(crate) struct TranscriptMemo {
    pub(crate) entries: VecDeque<(String, HeldChat)>,
}

impl TranscriptMemo {
    pub(crate) const CAP: usize = 6;

    pub fn remember(&mut self, thread: &str, held: HeldChat) {
        if !held.loaded {
            return;
        }
        self.entries.retain(|(id, _)| id != thread);
        self.entries.push_front((thread.to_owned(), held));
        self.entries.truncate(Self::CAP);
    }

    /// The last rows the thread held, if any. The entry stays warm: the fresh
    /// read re-remembers it, and a thread switched to twice in a row still
    /// paints instantly the second time.
    pub fn recall(&self, thread: &str) -> Option<HeldChat> {
        self.entries
            .iter()
            .find(|(id, _)| id == thread)
            .map(|(_, held)| held.clone())
    }
}

/// The chat's turn menu as the page offers it. The label is the native
/// button's own, so the page cannot word the armed press differently -- a page
/// showing "Delete turn" beside an app that is waiting for a confirmation
/// would invite the press that does nothing.
#[derive(Debug, serde::Serialize)]
pub(crate) struct TurnMenu {
    pub delete_label: &'static str,
    pub armed: bool,
}

thread_local! {
    /// The status line the window's notice carries: a send outcome, a
    /// dictation's refusal, the service's limit sentence. Mirrored on its own
    /// because a note is one line: rebuilding the transcript to say it would
    /// make every send, stop and take pay for the whole conversation.
    pub(crate) static STATUS: std::cell::RefCell<Option<String>> = const { std::cell::RefCell::new(None) };
}

/// Publish the notice's line. The window's label is painted from the same
/// value, so the page and the window cannot say different things.
pub(crate) fn status_cache(text: Option<String>) {
    STATUS.with(|cell| *cell.borrow_mut() = text);
}

pub(crate) fn status_view() -> Option<String> {
    STATUS.with(|cell| cell.borrow().clone())
}

thread_local! {
    pub(crate) static CHAT_STORE: std::cell::RefCell<HeldChat> =
        std::cell::RefCell::new(HeldChat::default());
}

thread_local! {
    pub(crate) static APPROVAL_STORE: std::cell::RefCell<ApprovalsView> =
        std::cell::RefCell::new(ApprovalsView::default());
}

/// The composer as both surfaces see it. The draft is the app's own -- typed in
/// the native window's entry or dictated into it -- so the page types into the
/// same draft instead of keeping a second one. `dictating` is the mic's state,
/// which only the app knows (a take also stops itself after thirty seconds).
#[derive(Clone, Debug, Default, serde::Serialize)]
pub(crate) struct ComposerView {
    pub draft: String,
    pub dictating: bool,
}

thread_local! {
    pub(crate) static COMPOSER: std::cell::RefCell<ComposerView> =
        std::cell::RefCell::new(ComposerView::default());
}

/// Publish what the composer holds, wherever it changes: a keystroke in the
/// native window's entry, a page press, a dictation's words.
pub(crate) fn composer_cache(view: ComposerView) {
    COMPOSER.with(|store| *store.borrow_mut() = view);
}

/// The draft the page shows and the mic's state, as the app last published
/// them.
pub(crate) fn composer_view() -> ComposerView {
    COMPOSER.with(|store| store.borrow().clone())
}

/// The composer's model picker as the service last answered it: the selection
/// the app holds, the alternatives the listing carried, and whether that answer
/// has arrived. A shell launch has no native paint to copy, so this cache is the
/// chat page's only source for the picker.
#[derive(Clone, Debug, Default, PartialEq, Eq, serde::Serialize)]
pub(crate) struct ModelView {
    /// The service's id for the selected model (this account answers
    /// `auto/auto`): the id a pick names and the one the change guard compares.
    pub selected: Option<String>,
    /// The name the service gives that selection ("Auto"); the composer prints
    /// this, the way the shipped client's own picker does.
    pub display_name: Option<String>,
    /// The alternatives the listing carried, each with the name to print. An
    /// empty list is a real answer: the picker then shows the one selection it
    /// holds.
    pub available: Vec<muse_account::ModelOption>,
    pub loaded: bool,
}

thread_local! {
    pub(crate) static MODEL: std::cell::RefCell<ModelView> = std::cell::RefCell::new(ModelView::default());
}

/// Publish the model listing wherever the app learns it or changes it, so the
/// page and the native composer cannot name different models.
pub(crate) fn model_cache(view: ModelView) {
    MODEL.with(|store| *store.borrow_mut() = view);
}

/// The model state the chat page reads on every snapshot.
pub(crate) fn model_view() -> ModelView {
    MODEL.with(|store| store.borrow().clone())
}

thread_local! {
    /// Whether the latest turn is armed for its confirming delete press: the
    /// app's state, mirrored so a page press shows the app's own label without
    /// waiting for an unrelated render.
    pub(crate) static TURN_ARMED: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// Publish the app's arming for the page, wherever the native label changes.
pub(crate) fn turn_cache(armed: bool) {
    TURN_ARMED.with(|cell| cell.set(armed));
}

/// The turn menu the page prints, in the app's own words.
pub(crate) fn turn_view() -> TurnMenu {
    let armed = TURN_ARMED.with(std::cell::Cell::get);
    TurnMenu {
        delete_label: super::app::delete_label(armed),
        armed,
    }
}

/// The pending approvals the native panel last painted. A cache read like the
/// transcript: the page follows the app's own read, so the two surfaces can
/// never offer different requests.
pub(crate) fn approvals_view() -> ApprovalsView {
    APPROVAL_STORE.with(|store| store.borrow().clone())
}

/// Replace the pending list the page shows. Called from the native paint --
/// and from its unlinked state -- so the page and the panel read one list. A
/// failed read calls nothing, which keeps the rows already held.
pub(crate) fn approvals_cache(view: ApprovalsView) {
    APPROVAL_STORE.with(|store| *store.borrow_mut() = view);
}

/// Project one pending list into the page's cards, reusing the native
/// headline and the native labels for the five outcome words.
pub(crate) fn held_approvals_from(list: &muse_account::PendingApprovals) -> Vec<ApprovalCard> {
    list.pending
        .iter()
        .map(|approval| ApprovalCard {
            id: approval.approval_id.clone(),
            headline: super::app::approval_headline(approval),
            summary: approval.summary.clone(),
            details: approval
                .details
                .iter()
                .map(|detail| format!("{}: {}", detail.label, detail.value))
                .collect(),
            choices: muse_account::Decision::all()
                .into_iter()
                .map(|decision| ApprovalChoice {
                    word: decision.as_str().to_owned(),
                    label: super::app::decision_label(decision).to_owned(),
                })
                .collect(),
        })
        .collect()
}

/// The transcript the native list last painted. A cache read by construction:
/// the page follows the app's own reads, so the two can never show different
/// conversations. The approvals and the status line are merged in from their
/// own stores, which the panel and the notice paint, so a render never has to
/// know about them -- and a note costs one line instead of a rebuild.
pub(crate) fn chat_snapshot() -> HeldChat {
    let held = CHAT_STORE.with(|store| store.borrow().clone());
    HeldChat {
        approvals: approvals_view(),
        status: status_view(),
        ..held
    }
}

/// Replace the held transcript. Called on every native render, including the
/// in-place rewrite of a growing reply, so a page following `chat.snapshot`
/// sees the words arrive instead of the first chunk.
pub(crate) fn chat_cache(held: HeldChat) {
    CHAT_STORE.with(|store| *store.borrow_mut() = held);
}

/// Project the rows `chat::build_rows` produced into the page's rows. Pure, so
/// the day dividers, notices and option pills can be checked without a window.
pub(crate) fn held_chat_from(rows: &[super::chat::TranscriptRow]) -> Vec<ChatRow> {
    use super::chat::{Role, TranscriptRow};
    rows.iter()
        .map(|row| match row {
            TranscriptRow::DayDivider { label } => ChatRow {
                kind: "day",
                day: label.clone(),
                ..ChatRow::default()
            },
            TranscriptRow::Notice { text } => ChatRow {
                kind: "notice",
                text: text.clone(),
                ..ChatRow::default()
            },
            TranscriptRow::Message {
                id,
                role,
                text,
                attachments,
                options,
                selected_option,
                sent_at,
                reply_to,
            } => ChatRow {
                kind: "message",
                id: id.clone(),
                role: match role {
                    Role::User => "user",
                    _ => "assistant",
                }
                .to_owned(),
                text: text.clone(),
                sent_at: sent_at.clone(),
                attachments: attachments
                    .iter()
                    .map(|file| match file.kind.as_deref() {
                        Some(kind) if !kind.is_empty() => {
                            format!("{} · {kind}", file.filename)
                        }
                        _ => file.filename.clone(),
                    })
                    .collect(),
                options: options.clone(),
                selected: selected_option.clone(),
                reply_to: reply_to.clone(),
                day: String::new(),
            },
        })
        .collect()
}

/// One Threads row as the web view shows it. The group header, the
/// snippet-and-clock line, the pin order and the side-chat split are all
/// computed here by the helpers the native rows use, so the web page cannot
/// word a row differently from the list beside it.
#[derive(Clone, Debug, Default, PartialEq, serde::Serialize)]
pub(crate) struct ThreadRow {
    pub id: String,
    pub title: String,
    /// The listing's snippet and its clock time, or empty when it named
    /// neither; the day itself lives in the group header.
    pub meta: String,
    pub group: String,
    pub unread: u64,
    pub pinned: bool,
    /// A side chat files under its own header instead of a day group.
    pub side: bool,
    /// This row is archived: the service stopped listing it and the app's own
    /// memory put it back, so the row paints under "Archived" and its menu
    /// offers Unarchive.
    pub archived: bool,
}

/// The Threads page as the web view opens it. `loaded` separates an account
/// with no conversations from a page that has not read the listing yet.
#[derive(Clone, Debug, Default)]
pub(crate) struct HeldThreads {
    pub threads: Vec<ThreadRow>,
    pub total: u64,
    pub loaded: bool,
    /// The last read's failure, kept beside whatever rows are held.
    pub error: Option<String>,
}

thread_local! {
    pub(crate) static THREAD_STORE: std::cell::RefCell<HeldThreads> =
        std::cell::RefCell::new(HeldThreads::default());
}

/// The held Threads rows, for the web UI slice: never a second trip to the
/// wire.
pub(crate) fn threads_snapshot() -> HeldThreads {
    THREAD_STORE.with(|store| store.borrow().clone())
}

/// Replace the held Threads rows with a listing the native paint or a wire
/// read produced, so the page, the boot payload and the channel agree.
pub(crate) fn threads_cache(held: HeldThreads) {
    THREAD_STORE.with(|store| *store.borrow_mut() = held);
    // A listing painted again is a new set of rows: an arm that pointed at
    // one of the old ones is spent by the repaint, not by a press.
    thread_delete_forget();
}

/// Project a thread listing into the page's rows: pinned first (the listing's
/// own order inside each half), day groups for the main list, side chats
/// apart. `today` is the caller's, so the labels are testable.
pub(crate) fn held_threads_from(threads: &[muse_account::Thread], today: &str) -> HeldThreads {
    let mut rows: Vec<ThreadRow> = threads
        .iter()
        .map(|thread| ThreadRow {
            id: thread.session_id.clone(),
            title: if thread.title.is_empty() {
                "(untitled)".to_owned()
            } else {
                thread.title.clone()
            },
            meta: thread_meta(thread.snippet.as_deref(), thread.updated_at.as_deref()),
            group: if thread.archived {
                crate::archived::GROUP.to_owned()
            } else {
                thread_group_label(thread.updated_at.as_deref(), today)
            },
            unread: thread.unread_count,
            pinned: thread.pinned,
            side: !thread.is_primary,
            archived: thread.archived,
        })
        .collect();
    // Stable: a pinned row keeps the listing's order among its peers, and the
    // archived ones file last under their own header.
    rows.sort_by_key(|row| (row.archived, !row.pinned));
    HeldThreads {
        total: rows.len() as u64,
        threads: rows,
        loaded: true,
        error: None,
    }
}

/// The rows the pages paint for a listing that was just read from the service:
/// fresh evidence settles the archive memory first, then the memory's rows join
/// the listing. The order is the point -- painting an old listing must not sweep
/// it -- so it is written once here rather than at each read.
pub(crate) fn listed_rows(threads: &[muse_account::Thread]) -> HeldThreads {
    crate::archived::sweep(threads);
    held_threads_from(
        &crate::archived::with_archived(threads),
        &super::app::local_today(),
    )
}

/// One Search result as the web view shows it: the conversation's id (the
/// native row opens it in Chat), and the native label's parts - icon, title,
/// then the kicker/kind/stamp line `feed_item_label` joins. Rows without an
/// id are dropped, exactly as the native paint drops them.
#[derive(Clone, Debug, Default, serde::Serialize)]
pub(crate) struct SearchRow {
    pub id: String,
    pub icon: String,
    pub title: String,
    pub meta: String,
    pub image_url: String,
}

/// The Search page as the web view opens it: the last query the native page
/// ran, and the rows it painted.
#[derive(Clone, Debug, Default)]
pub(crate) struct HeldSearch {
    pub query: String,
    pub rows: Vec<SearchRow>,
    pub total: u64,
    pub loaded: bool,
    pub error: Option<String>,
}

thread_local! {
    pub(crate) static SEARCH_STORE: std::cell::RefCell<HeldSearch> =
        std::cell::RefCell::new(HeldSearch::default());
}

/// The held search results, for the web UI slice: the query travels with
/// them, so the page shows what was searched, not just what came back.
pub(crate) fn search_snapshot() -> HeldSearch {
    SEARCH_STORE.with(|store| store.borrow().clone())
}

/// Replace the held search with what a paint just produced.
pub(crate) fn search_cache(held: HeldSearch) {
    SEARCH_STORE.with(|store| *store.borrow_mut() = held);
}

/// One memory hit as a page paints it: the service's own address (the only
/// string `memory.get` accepts, kept verbatim rather than rebuilt from the
/// path), the passage's words, and the source the hit named.
#[derive(Clone, Debug, Default, PartialEq, serde::Serialize)]
pub(crate) struct MemoryRow {
    pub memory_uri: String,
    pub text: String,
    pub source: String,
}

/// One opened passage. `found: false` is the service's answer about an address
/// it no longer holds, not a failed read, so the reason is data the page prints
/// instead of an error it reports.
#[derive(Clone, Debug, Default, PartialEq, serde::Serialize)]
pub(crate) struct MemoryEntryView {
    pub memory_uri: String,
    pub found: bool,
    pub text: String,
    pub source: String,
    pub reason: Option<String>,
}

/// The memory page's own state: the query, the hits the last read returned, and
/// the one passage that was opened. `skipped` travels with the hits because the
/// sentence has to say how many returned rows this build could not read.
#[derive(Clone, Debug, Default, serde::Serialize)]
pub(crate) struct HeldMemory {
    pub query: String,
    pub rows: Vec<MemoryRow>,
    pub recognized: u64,
    pub skipped: u64,
    pub loaded: bool,
    pub searching: bool,
    pub error: Option<String>,
    pub entry: Option<MemoryEntryView>,
}

thread_local! {
    pub(crate) static MEMORY_STORE: std::cell::RefCell<HeldMemory> =
        std::cell::RefCell::new(HeldMemory::default());
    // A search replacement or a newer open invalidates an in-flight open.
    static MEMORY_OPEN_TICKET: std::cell::Cell<u64> = const { std::cell::Cell::new(0) };
}

/// The held memory state, for the web UI slice: the query and the opened entry
/// travel with the rows, so neither page shows rows without the words that
/// found them.
pub(crate) fn memory_snapshot() -> HeldMemory {
    MEMORY_STORE.with(|store| store.borrow().clone())
}

/// Replace the held memory state with the results of a search.
pub(crate) fn memory_cache(held: HeldMemory) {
    next_memory_open_ticket();
    MEMORY_STORE.with(|store| *store.borrow_mut() = held);
}

fn next_memory_open_ticket() -> u64 {
    MEMORY_OPEN_TICKET.with(|current| {
        let ticket = current.get().wrapping_add(1);
        current.set(ticket);
        ticket
    })
}

/// Only the service addresses published by the current search can be opened.
pub(crate) fn memory_begin_open(memory_uri: &str) -> Option<u64> {
    if !memory_uri.starts_with("memory://") {
        return None;
    }
    let known = MEMORY_STORE.with(|store| {
        store
            .borrow()
            .rows
            .iter()
            .any(|row| row.memory_uri == memory_uri)
    });
    known.then(next_memory_open_ticket)
}

/// Apply only the passage from the latest open in the current search. A
/// superseded answer returns the current snapshot without touching it.
pub(crate) fn memory_finish_open(
    ticket: u64,
    result: Result<MemoryEntryView, String>,
) -> Result<HeldMemory, String> {
    if !MEMORY_OPEN_TICKET.with(|current| current.get() == ticket) {
        return Ok(memory_snapshot());
    }
    let entry = result?;
    MEMORY_STORE.with(|store| {
        let mut held = store.borrow_mut();
        held.entry = Some(entry);
        Ok(held.clone())
    })
}

/// The source line a hit or an entry names: the path with its line range and
/// the service's own kind/status words, in that order -- or `remembered` when
/// the row named nothing, because a page never invents a location.
pub(crate) fn memory_source(
    path: Option<&str>,
    line_start: Option<u64>,
    line_end: Option<u64>,
    kind: Option<&str>,
    status: Option<&str>,
) -> String {
    let mut parts: Vec<String> = Vec::new();
    if let Some(path) = path.map(str::trim).filter(|path| !path.is_empty()) {
        let lines = match (line_start, line_end) {
            (Some(start), Some(end)) if end != start => format!(":{start}-{end}"),
            (Some(start), _) => format!(":{start}"),
            _ => String::new(),
        };
        parts.push(format!("{path}{lines}"));
    }
    for word in [kind, status] {
        if let Some(word) = word.map(str::trim).filter(|word| !word.is_empty()) {
            parts.push(word.to_owned());
        }
    }
    if parts.is_empty() {
        "remembered".to_owned()
    } else {
        parts.join(" \u{00b7} ")
    }
}

/// The rows a memory search paints: the crate's own `MemorySearch` hits, in the
/// order the service ranked them.
pub(crate) fn memory_rows_from(found: &muse_account::MemorySearch) -> Vec<MemoryRow> {
    found
        .hits
        .iter()
        .map(|hit| MemoryRow {
            memory_uri: hit.memory_uri.clone(),
            text: hit.text.clone(),
            source: memory_source(
                hit.path.as_deref(),
                hit.line_start,
                hit.line_end,
                hit.source_kind.as_deref(),
                hit.status.as_deref(),
            ),
        })
        .collect()
}

/// One resolved entry in the page's own words. A refused address keeps the
/// reason the service gave rather than a sentence invented here.
pub(crate) fn memory_entry_view(entry: &muse_account::MemoryEntry) -> MemoryEntryView {
    MemoryEntryView {
        memory_uri: entry.memory_uri.clone().unwrap_or_default(),
        found: entry.found,
        text: entry.text.clone().unwrap_or_default(),
        source: memory_source(
            entry.path.as_deref(),
            entry.line_start,
            entry.line_end,
            None,
            None,
        ),
        reason: entry.reason.clone(),
    }
}

/// What the memory page has to say for itself: the query, how many hits came
/// back, and any returned row this build could not read. One sentence, so the
/// native page and the web page cannot report the same read differently.
pub(crate) fn memory_sentence(held: &HeldMemory) -> String {
    if held.searching {
        return "Searching memory\u{2026}".to_owned();
    }
    if let Some(error) = &held.error {
        return format!("The memory search did not finish: {error}");
    }
    if !held.loaded {
        return "No memory search yet. Type words and press Search memory -- reading memory writes nothing."
            .to_owned();
    }
    let mut line = if held.rows.is_empty() {
        format!("No memories matched \u{201c}{}\u{201d}.", held.query)
    } else {
        format!(
            "{} hit(s) for \u{201c}{}\u{201d}.",
            held.rows.len(),
            held.query
        )
    };
    if held.skipped > 0 {
        line.push_str(&format!(
            " {} returned row(s) could not be read and are not shown.",
            held.skipped
        ));
    }
    line
}

/// A thread row's group header against the local today: Today,
/// Yesterday, the date itself for older days, Earlier when undated.
/// Reuses the panel's calendar buckets, so the two lists agree.
pub(crate) fn thread_group_label(updated_at: Option<&str>, today: &str) -> String {
    match thread_day(updated_at) {
        None => "Earlier".to_owned(),
        Some(day) => match super::app::activity_bucket(Some(&day), today) {
            "Today" => "Today".to_owned(),
            "Yesterday" => "Yesterday".to_owned(),
            _ => day,
        },
    }
}

/// A thread row's second line: the service's snippet plus the clock
/// time when the stamp carries one. The day lives in the header, so
/// it never repeats per row.
pub(crate) fn thread_meta(snippet: Option<&str>, updated_at: Option<&str>) -> String {
    let snippet = snippet.map(str::trim).filter(|text| !text.is_empty());
    match (snippet, thread_time(updated_at)) {
        (Some(text), Some(time)) => format!("{text} · {time}"),
        (Some(text), None) => text.to_owned(),
        (None, Some(time)) => time,
        (None, None) => String::new(),
    }
}

/// A thread row's day (`YYYY-MM-DD`) from its update stamp, when the
/// stamp carries one. Pure, so malformed stamps group as undated.
pub(crate) fn thread_day(updated_at: Option<&str>) -> Option<String> {
    let stamp = updated_at?;
    if stamp.len() >= 10 && stamp.as_bytes()[4] == b'-' && stamp.as_bytes()[7] == b'-' {
        Some(stamp.chars().take(10).collect())
    } else {
        None
    }
}

/// A thread row's clock time (`HH:MM`) from an ISO update stamp, when
/// the stamp carries one. The day itself lives in the group header.
pub(crate) fn thread_time(updated_at: Option<&str>) -> Option<String> {
    let stamp = updated_at?;
    let bytes = stamp.as_bytes();
    if stamp.len() >= 16
        && bytes[10] == b'T'
        && bytes[11..13].iter().all(u8::is_ascii_digit)
        && bytes[13] == b':'
        && bytes[14..16].iter().all(u8::is_ascii_digit)
    {
        Some(stamp.chars().skip(11).take(5).collect())
    } else {
        None
    }
}
