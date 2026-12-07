//! The listing surfaces' held state, GTK-free.
//!
//! The Library rows and totals, the one-at-a-time confirm arms each destructive
//! row press uses (unshare, space delete, saved-space delete, conversation
//! delete, schedule delete), and the writes and reads the native page recorded
//! for its widget tests. None of it names a GTK type: the React page reads the
//! same accessors the native rows called, and `pages` re-exports the names so
//! call sites did not have to move in this commit.

use muse_account::ArtifactSummary;

thread_local! {
    pub(crate) static ART_STORE: std::cell::RefCell<Vec<ArtifactSummary>> =
        const { std::cell::RefCell::new(Vec::new()) };
    /// The service's own total for the listing, not this page's length:
    /// the web view must say "50 of 76", never "50 items".
    pub(crate) static ART_TOTAL: std::cell::Cell<u64> = const { std::cell::Cell::new(0) };
    /// The space whose unshare press is armed, by the handle the listing
    /// gave. At most one row is ever armed, and a paint of the listing
    /// clears it, so a repaint cannot leave a live confirm behind.
    pub(crate) static UNSHARE_ARMED: std::cell::RefCell<Option<String>> =
        const { std::cell::RefCell::new(None) };
    /// The space whose delete press is armed. Its own arm, on the same rule:
    /// deleting and unsharing are two different writes and neither may
    /// confirm the other.
    pub(crate) static SPACE_DELETE_ARMED: std::cell::RefCell<Option<String>> =
        const { std::cell::RefCell::new(None) };
    /// The *saved* space whose delete press is armed. A saved space
    /// is a different row class with its own route, so it gets its
    /// own arm: a press on one class never confirms the other.
    pub(crate) static SAVED_DELETE_ARMED: std::cell::RefCell<Option<String>> =
        const { std::cell::RefCell::new(None) };
    /// The conversation whose delete press is armed. A conversation goes for
    /// good -- the service keeps no Trash for one -- so it gets its own arm,
    /// spent only by a second press on the same row.
    pub(crate) static THREAD_DELETE_ARMED: std::cell::RefCell<Option<String>> =
        const { std::cell::RefCell::new(None) };
    /// The schedule whose delete press is armed. A schedule goes for good, so
    /// it gets the same two-press rule the conversation rows have, in its own
    /// arm: a conversation's delete press never spends a schedule's.
    pub(crate) static TASK_DELETE_ARMED: std::cell::RefCell<Option<String>> =
        const { std::cell::RefCell::new(None) };
    /// Whether a listing has been read into the store above. The shell can be
    /// the only surface, and there no native paint fills it, so a page has to
    /// tell "nothing has been read" from "the account is empty" -- the split
    /// `loaded` makes on the other pages.
    pub(crate) static LIBRARY_LOADED: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// The held Library rows and the service's total, for the web UI slice: it
/// renders exactly what the native page last read, never a second trip to
/// the wire. Empty rows means the native page has not loaded yet -- the
/// web view shows that state, never an empty library.
pub(crate) fn library_snapshot() -> (Vec<ArtifactSummary>, u64) {
    (
        ART_STORE.with(|store| store.borrow().clone()),
        ART_TOTAL.with(|total| total.get()),
    )
}

/// Replace the held rows with a fresher listing the web view read over the
/// wire, so the native page, the boot payload and the channel all agree
/// afterwards. Called on the main loop, from the thread's answer.
pub(crate) fn library_cache(artifacts: Vec<ArtifactSummary>, total: u64) {
    ART_STORE.with(|store| *store.borrow_mut() = artifacts);
    ART_TOTAL.with(|total_cell| total_cell.set(total));
    LIBRARY_LOADED.set(true);
}

/// Whether a Library listing has been read in this process. The shell can be
/// the only surface, and there no native paint ever fills the held rows, so a
/// page has to be able to tell "nothing has been read" from "the account is
/// empty" -- the same split `loaded` makes on the other pages.
pub(crate) fn library_loaded() -> bool {
    LIBRARY_LOADED.with(|loaded| loaded.get())
}

/// What one unshare press means against the armed row: the first press arms
/// that row and sends nothing, the second press on the same row confirms, and
/// a press on another row only re-arms that one. The one-armed-press rule the
/// chat's delete turn uses, on the space's own handle.
pub(crate) fn unshare_press(slug: &str) -> bool {
    UNSHARE_ARMED.with(|armed| {
        let mut armed = armed.borrow_mut();
        if armed.as_deref() == Some(slug) {
            *armed = None;
            true
        } else {
            *armed = Some(slug.to_owned());
            false
        }
    })
}

/// The row both surfaces paint as armed, if any: the page reads this from its
/// snapshot instead of keeping a copy that could drift from the app's.
pub(crate) fn unshare_armed() -> Option<String> {
    UNSHARE_ARMED.with(|armed| armed.borrow().clone())
}

/// The listing was painted again: an arm does not survive a repaint.
pub(crate) fn unshare_forget() {
    UNSHARE_ARMED.with(|armed| *armed.borrow_mut() = None);
}

/// What one delete press means against the armed row: the first press arms
/// that row and sends nothing, the second on the same row confirms. Same rule
/// and same state as the unshare gate, on its own arm.
pub(crate) fn space_delete_press(slug: &str) -> bool {
    SPACE_DELETE_ARMED.with(|armed| {
        let mut armed = armed.borrow_mut();
        if armed.as_deref() == Some(slug) {
            *armed = None;
            true
        } else {
            *armed = Some(slug.to_owned());
            false
        }
    })
}

/// The row both surfaces paint as delete-armed, if any.
pub(crate) fn space_delete_armed() -> Option<String> {
    SPACE_DELETE_ARMED.with(|armed| armed.borrow().clone())
}

/// The listing was painted again: the delete arm does not survive it either.
pub(crate) fn space_delete_forget() {
    SPACE_DELETE_ARMED.with(|armed| *armed.borrow_mut() = None);
}

/// What one Remove saved press means: the first press arms that row and
/// sends nothing, the second on the same row confirms. Same one-press rule
/// as the other destructive rows, on the saved row's own arm.
pub(crate) fn saved_delete_press(slug: &str) -> bool {
    SAVED_DELETE_ARMED.with(|armed| {
        let mut armed = armed.borrow_mut();
        if armed.as_deref() == Some(slug) {
            *armed = None;
            true
        } else {
            *armed = Some(slug.to_owned());
            false
        }
    })
}

/// The saved row both surfaces paint as armed, if any.
pub(crate) fn saved_delete_armed() -> Option<String> {
    SAVED_DELETE_ARMED.with(|armed| armed.borrow().clone())
}

/// The listing was painted again: the saved-delete arm does not survive it.
pub(crate) fn saved_delete_forget() {
    SAVED_DELETE_ARMED.with(|armed| *armed.borrow_mut() = None);
}

/// One Library write the native page sends: the exact argument the bridge op
/// takes, recorded so a widget test can assert what a press emitted without
/// a live account. The same split the Feed controls use.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum SpaceWrite {
    Save { slug: String },
    SavedDelete { slug: String },
    FixShare { slug: String },
}

thread_local! {
    pub(crate) static SPACE_WRITES: std::cell::RefCell<Vec<SpaceWrite>> =
        const { std::cell::RefCell::new(Vec::new()) };
}

/// Record one press's request before it is sent; the widget test reads these.
pub(crate) fn record_space_write(write: SpaceWrite) {
    SPACE_WRITES.with(|slot| slot.borrow_mut().push(write));
}

#[cfg(test)]
pub(crate) fn take_space_writes() -> Vec<SpaceWrite> {
    SPACE_WRITES.with(|slot| slot.borrow_mut().drain(..).collect())
}

/// One Library read the native page sends. It is not a write, but it is
/// recorded the same way so a widget test can assert the exact request a
/// press emitted.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum SpaceRead {
    ShareStatus { slug: String },
    ShareReview { slug: String },
    CvmRender { slug: String },
}

thread_local! {
    pub(crate) static SPACE_READS: std::cell::RefCell<Vec<SpaceRead>> =
        const { std::cell::RefCell::new(Vec::new()) };
}

pub(crate) fn record_space_read(read: SpaceRead) {
    SPACE_READS.with(|slot| slot.borrow_mut().push(read));
}

#[cfg(test)]
pub(crate) fn take_space_reads() -> Vec<SpaceRead> {
    SPACE_READS.with(|slot| slot.borrow_mut().drain(..).collect())
}

/// A share-status answer in one sentence: the address when there is one,
/// otherwise the service's own state, never a guess.
pub(crate) fn space_share_status_text(status: &muse_account::SpaceShareStatus) -> String {
    if let Some(url) = status.url.as_deref() {
        let mut line = format!("Shared at {url}");
        if let Some(audience) = status.audience_shortcode.as_deref() {
            line.push_str(&format!(" \u{00b7} audience {audience}"));
        }
        if let Some(source) = status.audience_policy_source.as_deref() {
            line.push_str(&format!(" \u{00b7} policy {source}"));
        }
        line
    } else if status.serve_published_version {
        "Published, but the service returned no address.".to_owned()
    } else {
        "Not published at a share address.".to_owned()
    }
}

/// A content review in one sentence: status, counts and the disclosure
/// flags that are true. Nothing raw is printed.
pub(crate) fn space_share_review_text(review: &muse_account::SpaceShareReview) -> String {
    let mut line = format!(
        "Review: {} \u{00b7} {} file(s) \u{00b7} {} bytes \u{00b7} {} finding(s)",
        if review.status.is_empty() {
            "unknown"
        } else {
            review.status.as_str()
        },
        review.checked_files,
        review.scanned_bytes,
        review.findings_count
    );
    let mut flags = Vec::new();
    if review.contains_personal_information {
        flags.push("personal information");
    }
    if review.contains_chat_history {
        flags.push("chat history");
    }
    if review.contains_user_shared_media {
        flags.push("shared media");
    }
    if review.contains_secrets_or_credentials {
        flags.push("secrets or credentials");
    }
    if flags.is_empty() {
        line.push_str(" \u{00b7} no disclosure flags");
    } else {
        line.push_str(&format!(" \u{00b7} discloses {}", flags.join(", ")));
    }
    line
}

/// What one Delete press on a conversation row means: the first press arms
/// that row and sends nothing, the second on the same row confirms. A listing
/// painted in between clears the arm, so a press aimed at a row the service
/// has since moved cannot delete what took its place.
pub(crate) fn thread_delete_press(id: &str) -> bool {
    THREAD_DELETE_ARMED.with(|armed| {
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

/// The conversation row both surfaces paint as delete-armed, if any.
pub(crate) fn thread_delete_armed() -> Option<String> {
    THREAD_DELETE_ARMED.with(|armed| armed.borrow().clone())
}

/// The conversation listing was painted again: the arm does not survive it.
pub(crate) fn thread_delete_forget() {
    THREAD_DELETE_ARMED.with(|armed| *armed.borrow_mut() = None);
}

/// What one Delete press on a schedule row means: the first press arms that
/// row and sends nothing, the second on the same row confirms. A read painted
/// in between clears the arm, so a press aimed at a schedule the service has
/// since moved cannot delete what took its place.
pub(crate) fn task_delete_press(job_id: &str) -> bool {
    TASK_DELETE_ARMED.with(|armed| {
        let mut armed = armed.borrow_mut();
        if armed.as_deref() == Some(job_id) {
            *armed = None;
            true
        } else {
            *armed = Some(job_id.to_owned());
            false
        }
    })
}

/// A schedule listing was painted again: the arm does not survive it.
pub(crate) fn task_delete_forget() {
    TASK_DELETE_ARMED.with(|armed| *armed.borrow_mut() = None);
}
