//! The WebKit helper gate, and nothing else.
//!
//! A feed unit's graphic is service markup the React page mounts in a frame;
//! inside an AppImage that frame only works when the bundle's staged WebKit
//! helper processes can actually load. This module answers that question: a
//! disposable child is spawned for every helper WebKit would spawn, because an
//! `ld.so` failure aborts whoever loads, and only a probe child may attempt it.
//!
//! `helpers_expected` is read by the feed read on a worker thread, so the tick
//! that collects the worker's answer is put on the main loop with plain GLib;
//! this process builds no GTK widget.

/// Whether the staging directory carries the helper WebKit needs before it
/// will start a web process at all.
fn helpers_present(dir: &std::path::Path) -> bool {
    dir.join("WebKitNetworkProcess").is_file()
}

/// The helper probe: one per process. The worker runs [`probe_helper_health`]
/// and a GLib tick started with it reads the answer on [`crate::ANSWER_POLL`],
/// so the probe's 50 ms waits never hold the launch.
struct Probe {
    health: std::sync::atomic::AtomicI8,
    start: std::sync::Once,
}

/// The probe's one instance: the answer outlives every feed read, so a bundle
/// pays for it once and every later read sees the cache.
static PROBE: Probe = Probe::new();

impl Probe {
    const fn new() -> Self {
        Self {
            health: std::sync::atomic::AtomicI8::new(-1),
            start: std::sync::Once::new(),
        }
    }

    /// Whether the helpers load: `None` until the worker answers, then the
    /// answer. Outside the bundle the system manages its own helpers, so
    /// there is nothing to answer; a staging directory without them answers
    /// at once, and no probe runs for it.
    fn state(&self, in_bundle: bool, staging: &std::path::Path) -> Option<bool> {
        use std::sync::atomic::Ordering;

        if !in_bundle {
            return Some(true);
        }
        if !helpers_present(staging) {
            return Some(false);
        }
        match self.health.load(Ordering::Relaxed) {
            1 => return Some(true),
            0 => return Some(false),
            _ => {}
        }
        self.start.call_once(|| {
            let staging = staging.to_owned();
            let (sender, receiver) = std::sync::mpsc::channel::<bool>();
            std::thread::spawn(move || {
                let _ = sender.send(probe_helper_health(&staging));
            });
            // `invoke` puts the tick on the main loop whichever thread asks
            // first: a worker's own feed read can be the first caller, and a
            // `timeout_add_local` there would never run.
            glib::MainContext::default().invoke(move || {
                let _ = glib::timeout_add_local(crate::ANSWER_POLL, move || {
                    match receiver.try_recv() {
                        Ok(healthy) => {
                            PROBE.land(healthy);
                            glib::ControlFlow::Break
                        }
                        Err(std::sync::mpsc::TryRecvError::Empty) => glib::ControlFlow::Continue,
                        // The probe thread died without an answer: text is
                        // the only safe reading, as for a broken helper.
                        Err(std::sync::mpsc::TryRecvError::Disconnected) => {
                            PROBE.land(false);
                            glib::ControlFlow::Break
                        }
                    }
                });
            });
        });
        None
    }

    /// Record the worker's answer; every later read sees it.
    fn land(&self, healthy: bool) {
        use std::sync::atomic::Ordering;

        self.health
            .store(if healthy { 1 } else { 0 }, Ordering::Relaxed);
        if !healthy {
            eprintln!("muse: WebKit helpers failed their load probe, graphics stay text-only");
        }
    }
}

/// Probe every helper WebKit will spawn, on the worker: a child that dies
/// with 127 (the loader's "cannot open shared object file") or on a signal
/// means broken helpers; anything else — including a child still alive at
/// the deadline — means the libraries resolve and frames are safe to build.
fn probe_helper_health(staging: &std::path::Path) -> bool {
    use std::process::Command;
    // Every helper WebKit will spawn: the loader failure names the
    // web process, and a network-only probe once passed while the web
    // helper died. Each runs as a disposable scrubbed child; the first
    // failure names itself in the log.
    for helper in [
        "WebKitWebProcess",
        "WebKitNetworkProcess",
        "WebKitGPUProcess",
    ] {
        let binary = staging.join(helper);
        // Scrubbed exactly the way WebKit spawns its helpers: the probe
        // must resolve libraries through RUNPATH alone. Inheriting this
        // process's LD_LIBRARY_PATH (which names the bundle's lib dir)
        // would pass a probe the real spawn then fails.
        let mut child = match Command::new(&binary).env_clear().arg("--help").spawn() {
            Ok(child) => child,
            Err(_) => {
                eprintln!("muse: WebKit helper {helper} would not start");
                return false;
            }
        };
        let deadline = std::time::Instant::now() + std::time::Duration::from_millis(800);
        let healthy = loop {
            match child.try_wait() {
                Ok(Some(status)) => {
                    if status.success() {
                        break true;
                    }
                    // 127 is the loader giving up; a signal is a crash.
                    // Any other quick exit means the binary ran.
                    #[cfg(unix)]
                    {
                        use std::os::unix::process::ExitStatusExt as _;
                        if status.signal().is_some() {
                            break false;
                        }
                    }
                    break status.code() != Some(127);
                }
                Ok(None) => {
                    if std::time::Instant::now() >= deadline {
                        let _ = child.kill();
                        break true;
                    }
                    std::thread::sleep(std::time::Duration::from_millis(50));
                }
                Err(_) => break false,
            }
        };
        if !healthy {
            eprintln!("muse: WebKit helper {helper} failed its load probe");
            return false;
        }
    }
    true
}

/// Whether the staged helpers load (see [`Probe::state`]): `None` while the
/// probe runs, then the answer.
fn helpers_state() -> Option<bool> {
    PROBE.state(
        std::env::var_os("APPIMAGE").is_some(),
        std::path::Path::new(crate::WEBKIT_STAGING),
    )
}

/// Start the probe now rather than on the first feed read's ask, so its answer
/// usually lands before a feed arrives. A no-op outside the bundle, where
/// `helpers_state` needs no probe.
pub(crate) fn probe_helpers() {
    let _ = helpers_state();
}

/// Whether frames are worth building: false only when the probe has said the
/// helpers are broken (or they are not staged). A listing painted while the
/// probe still runs keeps its text, so no press can construct a frame that
/// would abort the process.
pub(crate) fn helpers_expected() -> bool {
    helpers_state() != Some(false)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn helpers_count_only_with_the_network_process() {
        let base = std::env::temp_dir().join(format!("muse-webkit-probe-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&base);
        std::fs::create_dir_all(&base).expect("probe dir");
        assert!(!helpers_present(&base));
        std::fs::write(base.join("WebKitNetworkProcess"), b"x").expect("probe helper");
        assert!(helpers_present(&base));
        let _ = std::fs::remove_dir_all(&base);
    }

    /// Out of the bundle the system manages its own helpers: no probe runs
    /// and every frame is worth building, never left as text.
    #[test]
    fn frames_build_outside_the_bundle() {
        // A test host started from the bundle would probe the staged
        // helpers; everywhere else the answer is the system's own.
        if std::env::var_os("APPIMAGE").is_some() {
            return;
        }
        assert_eq!(helpers_state(), Some(true));
        assert!(helpers_expected());
    }

    /// A staging directory without the helpers is answered at once, with no
    /// probe: a broken bundle must not spend a worker on it.
    #[test]
    fn an_unstaged_directory_is_answered_without_a_probe() {
        let missing = std::env::temp_dir().join(format!("muse-no-helpers-{}", std::process::id()));
        assert_eq!(PROBE.state(true, &missing), Some(false));
    }
}
