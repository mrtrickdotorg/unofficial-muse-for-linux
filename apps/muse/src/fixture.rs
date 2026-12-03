//! A scripted turn, so the chat's running status can be looked at.
//!
//! The running-status row only exists while a send is in flight, and a send
//! needs a link, a service and a turn slow enough to watch. None of that is
//! true on a machine with no account, so the row went unlooked-at on the
//! native side. `MUSE_FIXTURE=turn` scripts a reply through the same history
//! rows, the same `render()` and the same composer flag a live press uses:
//! deltas that grow the reply, a long quiet stretch where the row must hold
//! still, then a finish that must take the row away.
//!
//! Gated three ways: debug builds only (the `cfg!` below, and the `cfg` on
//! every `Chat` seam it calls), nothing runs unless `MUSE_FIXTURE=turn`, and
//! nothing touches a client, a ticket or the wire. `scripts/native-shot.sh`
//! drives it over a virtual display and saves the frames.

/// The deltas the scripted reply arrives in.
#[cfg(debug_assertions)]
const DELTAS: [&str; 4] = [
    " First pass: 41 files read,",
    " 3 tests run,",
    " no edits and no pushes.",
    " The quiet stretch after this is the point.",
];

/// Whether this launch asked for the scripted turn.
pub(crate) fn requested() -> bool {
    if !cfg!(debug_assertions) {
        return false;
    }
    std::env::var("MUSE_FIXTURE").as_deref() == Ok("turn")
}

/// Start the scripted turn on a launch that asked for one.
pub(crate) fn start(ctx: &crate::pages::Ctx) {
    #[cfg(debug_assertions)]
    if requested() {
        scheduled(ctx);
    }
    #[cfg(not(debug_assertions))]
    let _ = ctx;
}

/// A duration from the environment, so a capture script can tighten the long
/// quiet stretch without a rebuild.
#[cfg(debug_assertions)]
fn milliseconds(name: &str, fallback: u64) -> u64 {
    std::env::var(name)
        .ok()
        .and_then(|value| value.trim().parse().ok())
        .unwrap_or(fallback)
}

/// Hand the timeline to the main loop: every step is one timeout, so the
/// transcript paints between them exactly as it does between streamed deltas.
#[cfg(debug_assertions)]
fn scheduled(ctx: &crate::pages::Ctx) {
    use std::time::Duration;

    let Some(chat) = ctx.chat.upgrade() else {
        eprintln!("muse fixture: no chat page was built, so there is nothing to script");
        return;
    };
    let delta = milliseconds("MUSE_FIXTURE_DELTA_MS", 700);
    let gap = milliseconds("MUSE_FIXTURE_GAP_MS", 12_000);
    chat.fixture_begin();
    for (index, text) in DELTAS.iter().enumerate() {
        let chat = chat.clone();
        let text = (*text).to_owned();
        gtk4::glib::timeout_add_local_once(
            Duration::from_millis(delta * (index as u64 + 1)),
            move || chat.fixture_delta(&text),
        );
    }
    let finishes = delta * DELTAS.len() as u64 + gap;
    let done = chat.clone();
    gtk4::glib::timeout_add_local_once(Duration::from_millis(finishes), move || {
        done.fixture_finish()
    });
    // The one line a capture script plans around: how long the quiet stretch
    // lasts, and when the turn lands.
    eprintln!(
        "muse fixture: turn scripted -- {} deltas every {delta}ms, {gap}ms quiet, finishing at {finishes}ms",
        DELTAS.len()
    );
}
