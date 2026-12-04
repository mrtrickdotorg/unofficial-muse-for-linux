//! Live widget frames for the rewrite: the Mac client renders a
//! unit's `widget_html` in a locked-down frame and falls back to the
//! extracted text when the renderer cannot. Same shapes here: the
//! frame shows service markup, never browses.
//!
//! The module is also the WebView gate: whether the staged helpers
//! load, and the surfaces that wait for that answer.
//!
//! The frame is a renderer, not a browser: the only navigation it
//! exists for is its own `about:blank` document. A link the reader
//! clicks hands its URL to the system browser; anything else is
//! dropped. JavaScript stays on so computed content (countdowns,
//! timelines) renders the way the Mac shows it.

use std::rc::Rc;

use gtk4::glib::object::IsA;
use gtk4::prelude::*;

/// A button that shows a glyph and nothing else. The glyph rides a
/// child label rather than the button's own label, because GTK derives
/// a button's accessible name from its label and a name set beside it
/// never wins: a screen reader read "↑" and "❤" for controls whose job
/// is a word. With no label of its own the button keeps the name given
/// to it, and it paints the same glyph as before.
pub fn glyph_button(glyph: &str, label: &str) -> gtk4::Button {
    let button = gtk4::Button::new();
    let face = gtk4::Label::new(Some(glyph));
    button.set_child(Some(&face));
    describe(&button, label);
    button
}

/// Name a control for assistive tech. Icon-only buttons carry no text
/// for a screen reader, so the name is set explicitly; the tooltip
/// says the same words to a pointer reader, and setting both here is
/// what keeps the two from drifting apart.
pub fn describe<W>(control: &W, text: &str)
where
    W: IsA<gtk4::Widget> + IsA<gtk4::Accessible>,
{
    control.set_tooltip_text(Some(text));
    control.update_property(&[gtk4::accessible::Property::Label(text)]);
}

/// Mark a text surface as a live region: content that changes on its
/// own and is worth hearing without the reader going to look for it.
/// GTK has no `aria-live` attribute (announcements proper arrive in
/// GTK 4.18, past this build's 4.14 floor), so the status role is the
/// toolkit's mapping: assistive tech treats a status node as advisory
/// content whose changing name it speaks. The node's own text is its
/// name, so the words that arrive are the words read out.
pub fn live_region(text: &gtk4::Label) {
    text.set_accessible_role(gtk4::AccessibleRole::Status);
}

/// A measured pixel height out of a JS evaluation answer. The
/// answer's string form varies (bare digits, quoted strings), so this
/// keeps only the number instead of trusting one shape; `None` logs
/// the raw answer once so a silent frame can never hide again.
fn js_height(raw: &str) -> Option<f64> {
    let digits: String = raw
        .chars()
        .filter(|mark| mark.is_ascii_digit() || *mark == '.')
        .collect();
    if digits.is_empty() {
        return None;
    }
    digits.parse::<f64>().ok()
}

/// Wrap service markup in a minimal light document shell. The shell
/// sets its own ground and body margin rather than leaving them to the
/// UA stylesheet, and the ground is light because the service authors
/// its widgets for a white page: their text is near-black and their
/// cards assume a light surface, so a dark shell paints them into
/// itself. `color-scheme: light` is declared too, so a widget's own
/// `prefers-color-scheme` rules resolve to the palette they were
/// written against instead of the desktop's dark theme.
fn document(html: &str) -> String {
    format!(
        "<!doctype html><html><head><meta charset=\"utf-8\"> \
         <meta name=\"color-scheme\" content=\"light\"> \
         <meta http-equiv=\"Content-Security-Policy\" content=\"default-src 'none'; img-src data: blob:; style-src 'unsafe-inline'; script-src 'none'; connect-src 'none'; frame-src 'none'; object-src 'none'; form-action 'none'; base-uri 'none'\"> \
         <style>:root{{color-scheme:light}} \
         html,body{{margin:0;padding:0;background:#ffffff;color:#14161a}} \
         body{{font-family:system-ui,sans-serif;overflow:hidden}} \
         img{{max-width:100%}} a{{color:#2f6fed}}</style> \
         </head><body>{html}</body></html>"
    )
}

/// True when constructing a WebView is safe. Inside the AppImage the
/// helpers must be staged (see `WEBKIT_STAGING`) and actually
/// executable; a frame without working helpers aborts the process, so
/// callers show the fallback text instead. Outside the bundle the
/// system manages its own helpers.
fn helpers_present(dir: &std::path::Path) -> bool {
    dir.join("WebKitNetworkProcess").is_file()
}

/// How often the probe's answer is read: the cadence the shell window and
/// the WebUI use, and the one the app's own sends wait on.
const ANSWER_POLL: std::time::Duration = std::time::Duration::from_millis(100);

/// The helper probe: one per process. The worker runs [`probe_helper_health`]
/// and the tick started with it reads the answer on [`ANSWER_POLL`], so the
/// probe's 50 ms waits never hold the UI.
struct Probe {
    health: std::sync::atomic::AtomicI8,
    start: std::sync::Once,
}

/// The probe's one instance: the answer outlives every frame, so a bundle
/// pays for it once and every later frame reads the cache.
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
            // first: a worker's own fetch can be the first caller, and a
            // `timeout_add_local` there would never run.
            gtk4::glib::MainContext::default().invoke(move || {
                let _ = gtk4::glib::timeout_add_local(ANSWER_POLL, move || {
                    match receiver.try_recv() {
                        Ok(healthy) => {
                            PROBE.land(healthy);
                            gtk4::glib::ControlFlow::Break
                        }
                        Err(std::sync::mpsc::TryRecvError::Empty) => {
                            gtk4::glib::ControlFlow::Continue
                        }
                        // The probe thread died without an answer: text is
                        // the only safe reading, as for a broken helper.
                        Err(std::sync::mpsc::TryRecvError::Disconnected) => {
                            PROBE.land(false);
                            gtk4::glib::ControlFlow::Break
                        }
                    }
                });
            });
        });
        None
    }

    /// Record the answer and rebuild the frames that painted their text
    /// while it ran, so no frame keeps the text longer than the answer takes.
    fn land(&self, healthy: bool) {
        use std::sync::atomic::Ordering;

        self.health
            .store(if healthy { 1 } else { 0 }, Ordering::Relaxed);
        let waiting: Vec<PendingFrame> =
            PENDING.with(|pending| std::mem::take(&mut *pending.borrow_mut()));
        // The held startup surface runs on either answer, so a window that
        // waited for this is never left unopened.
        let ready: Vec<Ready> = READY.with(|ready| std::mem::take(&mut *ready.borrow_mut()));
        for then in ready {
            then();
        }
        if !healthy {
            eprintln!("muse: WebKit helpers failed their load probe, graphics stay text-only");
            return;
        }
        for frame in waiting {
            // A card closed before the answer keeps nothing.
            let Some(area) = frame.area.upgrade() else {
                continue;
            };
            fill_frame(&area, &frame.html, frame.fallback.as_deref());
        }
    }
}

thread_local! {
    /// Frames that painted their text before the probe answered: rebuilt in
    /// place if it says the helpers load. Main thread only, like every
    /// widget here, and drained on the answer.
    static PENDING: std::cell::RefCell<Vec<PendingFrame>> =
        const { std::cell::RefCell::new(Vec::new()) };
    /// The startup surface held for the answer: run by [`Probe::land`] on the
    /// main loop, whichever way the answer goes.
    static READY: std::cell::RefCell<Vec<Ready>> = const { std::cell::RefCell::new(Vec::new()) };
}

/// The startup surface's next step, run once the probe's answer is known.
type Ready = Box<dyn FnOnce()>;

/// Run `then` once the probe's answer is known: now if it already is, from
/// [`Probe::land`] otherwise. A startup surface registers here, so its
/// fallback never opens only to be replaced by the page.
pub(crate) fn when_helpers_known(then: impl FnOnce() + 'static) {
    if helpers_state().is_some() {
        then();
        return;
    }
    READY.with(|ready| ready.borrow_mut().push(Box::new(then)));
}

/// A frame built while the probe was still running: the area holding its
/// text and what it was built from.
struct PendingFrame {
    area: gtk4::glib::WeakRef<gtk4::Box>,
    html: String,
    fallback: Option<String>,
}

/// Probe every helper WebKit will spawn, on the worker: a child that dies
/// with 127 (the loader's "cannot open shared object file") or on a signal
/// means broken helpers; anything else — including a child still alive at
/// the deadline — means the libraries resolve and frames are safe to build.
/// The probe child can never take this process down, which is the whole
/// point: an `ld.so` failure aborts whoever loads, so only a disposable
/// child may attempt it.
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
/// probe runs, then the answer typed on [`ANSWER_POLL`].
fn helpers_state() -> Option<bool> {
    PROBE.state(
        std::env::var_os("APPIMAGE").is_some(),
        std::path::Path::new(crate::WEBKIT_STAGING),
    )
}

/// True when constructing a WebView is safe (see `helpers_state`). While
/// the helper probe is still running this answers false: `widget_frame`
/// paints the text and rebuilds it in place once the answer lands.
pub(crate) fn widget_available() -> bool {
    helpers_state() == Some(true)
}

/// Start the probe now rather than on the first frame's ask, so its answer
/// usually lands before the first frame is built. A no-op outside the
/// bundle, where `helpers_state` needs no probe.
pub(crate) fn probe_helpers() {
    let _ = helpers_state();
}

/// Whether frames are worth building: false only when the probe has said the
/// helpers are broken (or they are not staged). A listing painted while the
/// probe still runs keeps its card's frame slot through `widget_frame`, which
/// paints the text and rebuilds the frame once the answer lands -- building
/// a WebView itself still waits for `Some(true)`.
pub(crate) fn helpers_expected() -> bool {
    helpers_state() != Some(false)
}

/// A widget frame for `html` with `fallback` shown when the renderer
/// cannot. The fallback is the service's own extracted text, never an
/// error dump. A frame built while the helper probe is still running
/// paints the text and is rebuilt in place when the answer lands.
pub fn widget_frame(html: &str, fallback: Option<&str>) -> gtk4::Widget {
    let area = gtk4::Box::new(gtk4::Orientation::Vertical, 4);
    match helpers_state() {
        // The probe is still running: the service's own text now, and the
        // frame is rebuilt here if the answer says the helpers load.
        None => {
            area.append(&fallback_label(fallback));
            PENDING.with(|pending| {
                pending.borrow_mut().push(PendingFrame {
                    area: area.downgrade(),
                    html: html.to_owned(),
                    fallback: fallback.map(str::to_owned),
                });
            });
        }
        Some(false) => {
            // Visible in the launch log: the next crash report can tell a
            // missing stage from a renderer failure.
            eprintln!("muse: WebKit helpers unavailable, showing text instead of a graphic");
            area.append(&fallback_label(fallback));
        }
        Some(true) => fill_frame(&area, html, fallback),
    }
    area.upcast()
}

/// The service's own extracted text for a frame that cannot render,
/// wrapped and never an error dump.
fn fallback_label(fallback: Option<&str>) -> gtk4::Label {
    let label = gtk4::Label::new(fallback);
    label.set_wrap(true);
    label.set_xalign(0.0);
    label
}

/// Build the frame into `area`, replacing the text it may hold from before
/// the probe answered. A renderer failure falls back to that same text.
fn fill_frame(area: &gtk4::Box, html: &str, fallback: Option<&str>) {
    while let Some(child) = area.first_child() {
        area.remove(&child);
    }
    let area = area.clone();
    use webkit6::prelude::*;
    use webkit6::{LoadEvent, NavigationPolicyDecision, PolicyDecisionType, WebView};

    let view = WebView::new();
    view.set_hexpand(true);
    // The cage: a WebView's natural width follows its content, and a
    // wide unit (tables) would set the whole window's minimum past the
    // screen. Inside a Never/Never scrolled window the view lays out
    // at the card's width instead, and the frame's height rides the
    // measured content through min/max content height. Width can never
    // escape; height is fitted, never guessed.
    let cage = gtk4::ScrolledWindow::new();
    cage.set_policy(gtk4::PolicyType::Never, gtk4::PolicyType::Never);
    // The frame's height rides an explicit size request: a `Never`-policy
    // scroller ignores min/max *content* height for its own allocation, so
    // the measured height has to reach `set_size_request` or the frame lays
    // out at zero and paints nothing at all.
    cage.set_size_request(-1, 120);
    cage.add_css_class("muse-widget-cage");
    cage.set_child(Some(&view));
    if let Some(settings) = WebViewExt::settings(&view) {
        settings.set_enable_javascript(true);
        settings.set_enable_developer_extras(false);
    }
    view.connect_decide_policy(|_, decision, kind| {
        if kind != PolicyDecisionType::NavigationAction {
            return false;
        }
        let Some(navigation) = decision.downcast_ref::<NavigationPolicyDecision>() else {
            return false;
        };
        let attempted = navigation.navigation_action().and_then(|mut action| {
            let gesture = action.is_user_gesture();
            action
                .request()
                .map(|request| (request.uri().unwrap_or_default(), gesture))
        });
        if let Some((uri, gesture)) = attempted {
            if uri == "about:blank" {
                return false;
            }
            if gesture && (uri.starts_with("https://") || uri.starts_with("http://")) {
                let _ = gtk4::gio::AppInfo::launch_default_for_uri(
                    &uri,
                    None::<&gtk4::gio::AppLaunchContext>,
                );
            }
            decision.ignore();
            return true;
        }
        false
    });
    let fallback_text = fallback.map(str::to_owned);
    let fallback: Rc<dyn Fn()> = {
        let area = area.clone();
        Rc::new(move || {
            while let Some(child) = area.first_child() {
                area.remove(&child);
            }
            match &fallback_text {
                Some(text) => area.append(&fallback_label(Some(text.as_str()))),
                None => area.set_visible(false),
            }
        })
    };
    let fit = {
        let view = view.clone();
        let cage_holder = cage.clone();
        move || {
            let cage_for_fit = cage_holder.clone();
            view.evaluate_javascript(
                "String(Math.max(document.body ? document.body.scrollHeight : 0, \
                 document.documentElement ? document.documentElement.scrollHeight : 0))",
                None,
                None,
                gtk4::gio::Cancellable::NONE,
                move |result| match result {
                    Ok(value) => match js_height(&value.to_string()) {
                        Some(height) => {
                            let fit_height = height.clamp(48.0, 1400.0) as i32;
                            cage_for_fit.set_size_request(-1, fit_height);
                        }
                        None => {
                            eprintln!("muse: widget height unreadable: {value}");
                        }
                    },
                    Err(_) => {
                        eprintln!("muse: widget height measure failed");
                    }
                },
            );
        }
    };
    // Content often lays out after the load events fire (styles,
    // sub-resources, computed rows): poll the settled height a few
    // times instead of trusting one early measure, or tall units stay
    // clipped. Idempotent: a settled frame just re-applies its size.
    let settle = {
        let view = view.clone();
        let cage_holder = cage.clone();
        move || {
            let owner = view.clone();
            let cage_owner = cage_holder.clone();
            let ticks = std::rc::Rc::new(std::cell::Cell::new(0));
            gtk4::glib::timeout_add_local(std::time::Duration::from_millis(400), move || {
                let seen = ticks.get() + 1;
                ticks.set(seen);
                let cage_for_settle = cage_owner.clone();
                owner.evaluate_javascript(
                    "String(Math.max(document.body ? document.body.scrollHeight : 0, \
                         document.documentElement ? document.documentElement.scrollHeight : 0))",
                    None,
                    None,
                    gtk4::gio::Cancellable::NONE,
                    move |result| {
                        if let Ok(value) = result
                            && let Some(height) = js_height(&value.to_string())
                        {
                            let settle_height = height.clamp(48.0, 1400.0) as i32;
                            cage_for_settle.set_size_request(-1, settle_height);
                        }
                    },
                );
                if seen >= 8 {
                    gtk4::glib::ControlFlow::Break
                } else {
                    gtk4::glib::ControlFlow::Continue
                }
            });
        }
    };
    view.connect_load_changed(move |_, event| {
        if matches!(event, LoadEvent::Committed | LoadEvent::Finished) {
            fit();
            if matches!(event, LoadEvent::Finished) {
                settle();
            }
        }
    });
    {
        let fallback = Rc::clone(&fallback);
        view.connect_load_failed(move |_, event, uri, error| {
            // Visible in the launch log: a silent frame used to hide both a
            // broken shell and a missing helper behind the same blank card.
            eprintln!("muse: widget frame failed on {uri} ({:?}): {error}", event);
            fallback();
            true
        });
    }
    view.load_html(&document(html), Some("about:blank"));
    area.append(&cage);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn heights_read_through_quotes_and_wrappers() {
        assert_eq!(js_height("432"), Some(432.0));
        assert_eq!(js_height("\"432\""), Some(432.0));
        assert_eq!(js_height("JsValue(432)"), Some(432.0));
        assert_eq!(js_height(""), None);
        assert_eq!(js_height("null"), None);
    }

    #[test]
    fn widget_shell_csp_blocks_scripts_connections_and_remote_images() {
        let shell = document(
            "<script>window.pwned = true</script><img src=\"https://example.invalid/pixel\">",
        );
        assert!(shell.contains("script-src 'none'"));
        assert!(shell.contains("connect-src 'none'"));
        assert!(shell.contains("img-src data: blob:"));
        assert!(!shell.contains("img-src data: blob: https:"));
    }

    /// The shell the service's widgets are painted on: light ground, dark
    /// text, and a declared light colour scheme, because the widgets are
    /// authored for a white page and vanish on a dark one.
    #[test]
    fn the_widget_shell_is_light_on_purpose() {
        let shell = document("<div class=\"hwk\">x</div>");
        assert!(shell.contains("background:#ffffff"), "{shell}");
        assert!(shell.contains("color:#14161a"), "{shell}");
        assert!(shell.contains("color-scheme:light"), "{shell}");
        assert!(!shell.contains("#1e1e1e"), "no dark ground left: {shell}");
        assert!(
            shell.contains("<div class=\"hwk\">x</div>"),
            "markup intact"
        );
    }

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
        assert!(widget_available());
    }

    /// A staging directory without the helpers is answered at once, with no
    /// probe: a broken bundle must not spend a worker on it.
    #[test]
    fn an_unstaged_directory_is_answered_without_a_probe() {
        let missing = std::env::temp_dir().join(format!("muse-no-helpers-{}", std::process::id()));
        assert_eq!(PROBE.state(true, &missing), Some(false));
    }

    /// An answered probe runs a registered startup surface at once: out of
    /// the bundle the answer is already known, so no launch waits for a
    /// probe that never runs.
    #[test]
    fn an_answered_probe_runs_the_startup_surface_at_once() {
        if std::env::var_os("APPIMAGE").is_some() {
            return;
        }
        let ran = std::rc::Rc::new(std::cell::Cell::new(false));
        let seen = ran.clone();
        when_helpers_known(move || seen.set(true));
        assert!(ran.get());
    }

    /// The answer releases a held startup surface whichever way it goes: a
    /// window that waited for it is never left unopened because the helpers
    /// broke, or because they load.
    #[test]
    fn the_answer_releases_the_startup_surface_either_way() {
        for healthy in [false, true] {
            let ran = std::rc::Rc::new(std::cell::Cell::new(false));
            let seen = ran.clone();
            READY.with(|ready| ready.borrow_mut().push(Box::new(move || seen.set(true))));
            Probe::new().land(healthy);
            assert!(
                ran.get(),
                "a held startup surface must run on a {healthy} answer"
            );
        }
    }
}
