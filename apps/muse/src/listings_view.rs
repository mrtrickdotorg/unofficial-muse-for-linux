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
