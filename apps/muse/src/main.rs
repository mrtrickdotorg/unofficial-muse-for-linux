//! Mac-parity Muse client for Linux: the React document in the Tauri shell
//! window (`apps/muse-window`), with this process behind it as the state
//! layer. The GTK renderer is retired: `main` runs a GLib loop, opens the
//! shell window or nothing, and assembles no GTK window of its own.

// The GTK renderer is retired. The page builders, the transcript painter, the
// composer row and the sign-in form are deleted; what is left is the state the
// shell reads and the code the old renderer drove but nothing else does yet.
// Those items are expected rather than a regression: they are pure projections
// and helpers the React page reaches through the caches, plus test-only
// scaffolding compiled into the bin. This is the one place that says so.
#![allow(dead_code)]

use std::cell::RefCell;
use std::rc::Rc;
use std::sync::atomic::{AtomicBool, Ordering};

use gio::prelude::*;

mod account_state;
mod app;
mod archived;
mod chat;
mod chat_surface;
mod composer;
mod connectors;
mod desktop;
mod freebuff;
mod handoffs;
mod headless_surface;
mod images;
mod listings_view;
mod local_host;
mod login;
mod page_state;
mod pages;
mod pages_preview;
mod providers;
mod scheduler;
mod session;
mod settings_view;
mod surface_state;
mod update;
mod update_press;
mod update_stream;
mod voice;
mod web_shell;
mod web_signin;
mod webui;
pub(crate) mod widget;
mod window_state;

const APP_ID: &str = "org.kythos.MuseLinux";

/// The GApplication id this process answers with.
///
/// Inside a Flatpak sandbox, the a11y bus name and the portals only accept
/// names derived from the sandbox's own application id, and this build's GTK id
/// is not the id its bundle installs under. `FLATPAK_ID` is the sandbox's word
/// for it; outside one, the bundled id stands.
fn application_id(flatpak_id: Option<String>) -> String {
    flatpak_id
        .filter(|id| !id.is_empty())
        .unwrap_or_else(|| APP_ID.to_owned())
}
/// How often a worker's answer is looked at: one cadence for every surface
/// that waits on a worker (the shell window, the WebUI, the sign-in forms,
/// the pages, the provider turns, and the helper probe), so no wait on
/// startup spins a core and no two surfaces can drift apart.
pub(crate) const ANSWER_POLL: std::time::Duration = std::time::Duration::from_millis(100);
/// Register the bundled icon set. The native window's rail was its caller;
/// the widget tests call it too, since resources register per process, not per
/// call site. It stays until the last renderer module goes.
pub(crate) fn register_icons() {
    let data =
        gtk4::glib::Bytes::from_static(include_bytes!(concat!(env!("OUT_DIR"), "/muse.gresource")));
    let resource = gtk4::gio::Resource::from_data(&data).expect("bundled icon resource loads");
    gtk4::gio::resources_register(&resource);
}
/// Where the bundled libwebkit looks for its helper processes (see
/// scripts/patch-webkit-path.py): the app points this path at the
/// bundle's helpers on every launch. A WebView with no helpers
/// aborts the process, so frames check it before constructing one.
pub(crate) const WEBKIT_STAGING: &str = "/tmp/.webkitgtk-6.0-umfl";
/// The same staging for the shell window's engine: the bundled
/// WebKitGTK 4.1 library is patched to look at this path, and the app
/// points it at the bundle's 4.1 helpers before it spawns the window,
/// whose WebKit spawns the same way this process's does.
pub(crate) const WEBKIT41_STAGING: &str = "/tmp/.webkit2gtk-4.1-umfl";

fn main() {
    crate::webui::mark_start();
    // The build line ends stale-binary confusion: every diagnosis starts from
    // the exact commit the log came from, and from which copy is running -- a
    // staged update is started with its own tag and path, so its log says that
    // instead of looking like the copy it replaced.
    eprintln!(
        "muse: build {} tag={} exe={}",
        update::local_sha().unwrap_or("unknown"),
        update::build_tag(),
        std::env::current_exe()
            .map(|path| path.display().to_string())
            .unwrap_or_else(|_| "unknown".to_owned())
    );
    // The AppImage's linuxdeploy Gtk hook exports GTK_THEME=Adwaita:
    // <variant>, a guess at the desktop's scheme. This process builds no GTK
    // surface, and the shell window it starts is the seat's own GTK 3 app with
    // the seat's own theme -- the hook's guess is cleared here and again before
    // the window is spawned (see `web_shell::launch`).
    // SAFETY: main() is single-threaded here and nothing has spawned
    // a thread or touched the environment yet.
    unsafe { std::env::remove_var("GTK_THEME") };
    // WebKit sandboxes its helpers with bubblewrap, whose mount
    // namespace cannot see the FUSE mount this AppImage runs from: the
    // staged helpers then die with "cannot open shared object file"
    // even though the bundle is complete (proven against the release
    // artifact: files, RUNPATH, and $ORIGIN resolution all verified,
    // and a scrubbed unsandboxed probe of the same binaries passes).
    // Outside the bundle the system manages its own helpers and the
    // sandbox stays on.
    // SAFETY: same single-threaded window as above.
    if std::env::var_os("APPIMAGE").is_some() {
        unsafe { std::env::remove_var("WEBKIT_FORCE_SANDBOX") };
        unsafe { std::env::set_var("WEBKIT_DISABLE_SANDBOX_THIS_IS_DANGEROUS", "1") };
        eprintln!("muse: WebKit sandbox disabled inside the bundle (FUSE mount is sandbox-blind)");
    }
    // The bundled libwebkit finds its helpers only through the
    // staging symlink (see WEBKIT_STAGING): the shell window's engine
    // spawns them the same way, so the stage is laid before it starts.
    // A no-op everywhere except inside the bundle.
    stage_webkit_helpers();
    // The helper probe starts once the helpers are staged: its answer is
    // read on the shared `ANSWER_POLL` cadence by any WebView this process
    // still builds.
    crate::widget::probe_helpers();
    // The shell is the app: one window -- the React document -- with this
    // process behind it as the state layer. There is no second window and no
    // flag that selects one; a binary without the shell ends with its build
    // hint (see `web_shell::launch`).
    let application_id = application_id(std::env::var("FLATPAK_ID").ok());
    // A staged update takes over as its own instance: the old copy is
    // still holding the app name when the new one starts, and a unique
    // instance would forward its launch to the old one and exit -- the
    // old one then exits, leaving nothing. Ordinary launches stay
    // single-instance.
    let flags = if update::updating_relaunch() {
        gio::ApplicationFlags::NON_UNIQUE
    } else {
        gio::ApplicationFlags::empty()
    };
    let app = gio::Application::builder()
        .application_id(&application_id)
        .flags(flags)
        .build();
    // One shell window per process: a second launch forwards its activation
    // here, and the window already on screen is raised instead of a second one
    // being built.
    app.connect_activate(start);
    // GApplication's loop ends when its use count drops to zero, and this app
    // owns no GtkApplication window to hold it: the shell window is a child
    // process. One hold for the life of the launch keeps the loop up; the
    // window's closing quits it through `quit`.
    std::mem::forget(app.hold());
    // GApplication runs a GLib main loop and nothing else: no GTK is
    // initialized, so a launch needs no display of its own.
    std::process::exit(i32::from(app.run()));
}

/// Whether this process has installed and launched its one shell window. A
/// second activation -- a second launch of the same app id -- raises the window
/// already on screen instead of building another.
static SHELL_STARTED: AtomicBool = AtomicBool::new(false);

/// The launch's one startup decision: a saved link opens the shell on the chat,
/// no link opens it on sign-in. Both surfaces are the same shell window; the
/// only thing that changes is which page it boots and which routes answer it.
fn start(app: &gio::Application) {
    if SHELL_STARTED.swap(true, Ordering::SeqCst) {
        // A second launch activated this process: the window is already up.
        web_shell::raise();
        return;
    }
    // The app's own account folder has to pass the bridge's privacy rule
    // before the saved link is read: an older install can leave it readable,
    // and the bridge then refuses every account operation, so the window ends
    // up saying "Sign in" over a session that is still saved. Only this app's
    // own folder is repaired -- never an arbitrary folder a link names.
    session::secure_account_dir();
    // Permanent cold-start probe: build timestamp vs first window line, so
    // a startup-cost regression shows up in logs, not as a complaint.
    let started = std::time::Instant::now();
    let linked = session::load_saved_link().filter(|link| link.consent);
    let first_run = session::first_run_marker().is_none_or(|marker| !marker.is_file());
    // A fresh install pays one-time setup (config folders, helper
    // staging, interpreter probe) on a worker: the shell window has no
    // first-run surface, so the work lands behind the page being built.
    if first_run {
        std::thread::spawn(|| {
            session::first_run_setup();
            session::note_first_run_done();
        });
    }
    // The window's closing is the app's closing: there is no second surface.
    let quit: Rc<dyn Fn()> = Rc::new({
        let app = app.clone();
        move || app.quit()
    });
    // The updater's state is the launch's, held where the Settings page reads
    // it; the shell window's card is that page, so its presses reach the same
    // check and the same staged file a native card would.
    let updates = Rc::new(RefCell::new(update::UpdateCheck::default()));
    pages::hold_updates(updates.clone());
    match linked {
        Some(link) => {
            eprintln!("muse: saved link found, opening chat");
            install_shell(&link, &updates);
            if !web_shell::launch(quit.clone()) {
                eprintln!(
                    "muse: the shell window could not start; this app has no GTK window to fall back to"
                );
                std::process::exit(1);
            }
        }
        None => {
            eprintln!("muse: no saved link, opening sign-in in the shell window");
            open_signin(&updates, &quit);
        }
    }
    eprintln!(
        "muse cold-start: shell launched {:?} after build",
        started.elapsed()
    );
}

/// Link the saved account and give the window its routes: the chat's own
/// presses, the app's sign-out, and the updater's held state. Shared by the
/// launch and by a link that lands later, so both hand the window one set of
/// answers.
fn install_shell(link: &session::SavedConnection, updates: &Rc<RefCell<update::UpdateCheck>>) {
    let chat = app::Chat::headless();
    chat.load(&link.python, &link.config_dir);
    chat.start_beats();
    // The schedules the service holds are this process's job, not a page's:
    // the timer starts here, once, and keeps arming and firing for as long as
    // the app runs, whatever the window is doing.
    scheduler::start(Rc::downgrade(&chat));
    web_shell::install(chat.client_handle(), shell_routes(&chat, updates.clone()));
    // The panel's owner for the life of this window: sign-out releases it, so
    // each sign-in in one process builds a new panel instead of adding a
    // retired one to the process's memory.
    app::hold_chat(chat);
}

/// The routes a page in the shell window answers with: the chat panel's own,
/// plus the two presses that belong to the app rather than to one panel --
/// sign-out, which also switches the window, and the updater, whose held state
/// lives with the launch that draws its card.
fn shell_routes(
    chat: &Rc<app::Chat>,
    updates: Rc<RefCell<update::UpdateCheck>>,
) -> crate::webui::WebRoutes {
    let mut routes = chat.web_routes();
    routes.sign_out = sign_out_route(Rc::downgrade(chat), updates.clone());
    let (check, install) = update_press::headless_update_press_routes(updates);
    routes.update_check = check;
    routes.update_install = install;
    routes
}

/// The press a page's Sign out makes: the app's one link-clearing function,
/// then the surface that can take a new link. The window's page moves with the
/// same `show` line a link uses to reach the shell, so sign-out and sign-in are
/// one mechanism in both directions.
fn sign_out_route(
    chat: std::rc::Weak<app::Chat>,
    updates: Rc<RefCell<update::UpdateCheck>>,
) -> crate::webui::WebSignOut {
    Rc::new(move || {
        crate::pages::sign_out()?;
        if let Some(chat) = chat.upgrade() {
            chat.retire();
        }
        // Nothing owns the account now: the shell's account line must not keep
        // the name the retired panel last read.
        crate::pages::chat_cache(crate::pages::HeldChat::default());
        let updates = updates.clone();
        gtk4::glib::idle_add_local_once(move || {
            // Installing the sign-in surface drops this session's page routes,
            // and the routes were the last strong reference to the chat panel
            // besides the app's own.
            install_signin(&updates);
            web_shell::show_signin();
            note_signin_surface("the shell window");
            if let Some(refs) = app::release_chat() {
                eprintln!(
                    "muse: the retired chat panel is released ({refs} strong reference(s) at release)"
                );
            }
        });
        Ok(())
    })
}

/// The sign-in surface in the shell window: the app's own validation, save and
/// isolated browser flow, installed before the window asks its first snapshot.
/// A link that lands installs the shell's routes and hands the window the shell
/// document, so signing in and signing out move one window.
fn install_signin(updates: &Rc<RefCell<update::UpdateCheck>>) {
    crate::pages::signin_cache(signin_state());
    let updates_for_link = updates.clone();
    let press = web_signin::routes(move || {
        let Some(link) = session::load_saved_link().filter(|link| link.consent) else {
            return;
        };
        let updates = updates_for_link.clone();
        // The press arrives inside the window's own message handler: the switch
        // is one line on the same pipe, landed on the next idle so the reply to
        // the press goes out first.
        gtk4::glib::idle_add_local_once(move || {
            install_shell(&link, &updates);
            web_shell::show_shell();
            note_signin_surface("the shell window");
        });
    });
    web_shell::install(None, crate::webui::signin_surface(press));
}

/// The launch that has no saved link: the window opens on the sign-in page, and
/// this is the last step of the startup path.
fn open_signin(updates: &Rc<RefCell<update::UpdateCheck>>, quit: &Rc<dyn Fn()>) {
    install_signin(updates);
    note_signin_surface("the shell window");
    if !web_shell::launch(quit.clone()) {
        eprintln!(
            "muse: the shell window could not start; this app has no GTK window to fall back to"
        );
        std::process::exit(1);
    }
}

/// The sign-in form's starting state: the app's own defaults, plus the
/// sentence naming a saved link's folder the launch skipped because it is not
/// private. The page reads this one state, so it cannot say different words
/// from the app's own rules.
fn signin_state() -> crate::pages::HeldSignin {
    let mut held = crate::pages::HeldSignin::opening();
    if let Some(sentence) = session::unsafe_saved_sentence() {
        held.error = sentence;
    }
    held
}

/// The sign-in surface this launch opened, in one line: the log says which path
/// was taken, because a launch that shows no window is hard to diagnose.
fn note_signin_surface(surface: &str) {
    eprintln!("muse: sign-in surface: {surface}");
}

/// Point the staging paths at the bundle's helpers. Inside the
/// AppImage the helpers ride beside the binary (`usr/lib/webkitgtk-6.0`
/// and `usr/lib/webkit2gtk-4.1` next to `usr/bin/muse`); outside it
/// there is nothing to stage and this is a silent no-op. Failures only
/// log: a missing 6.0 stage means widget frames would fall back to text,
/// and a missing 4.1 stage means the shell window cannot come up -- and
/// this app has no second window to take its place.
fn stage_webkit_helpers() {
    let exe = match std::env::current_exe() {
        Ok(exe) => exe,
        Err(error) => {
            eprintln!("muse: cannot locate its own binary: {error}");
            return;
        }
    };
    let prefix = match exe.parent().and_then(|bin| bin.parent()) {
        Some(prefix) => prefix,
        None => return,
    };
    stage_helpers(
        &prefix.join("lib/webkitgtk-6.0"),
        std::path::Path::new(WEBKIT_STAGING),
    );
    stage_helpers(
        &prefix.join("lib/webkit2gtk-4.1"),
        std::path::Path::new(WEBKIT41_STAGING),
    );
}

/// Link one generation's staging path at its bundled helpers, when the
/// bundle carries them.
fn stage_helpers(helpers: &std::path::Path, stage: &std::path::Path) {
    if !helpers.join("WebKitNetworkProcess").is_file() {
        return;
    }
    if std::fs::read_link(stage).ok().as_deref() == Some(helpers) {
        return;
    }
    let _ = std::fs::remove_file(stage);
    // A stale directory (an older broken stage) must go before the
    // link lands; its absence is the common case, not an error.
    if stage.is_dir() && std::fs::remove_dir_all(stage).is_err() {
        eprintln!("muse: cannot clear {}", stage.display());
        return;
    }
    if std::os::unix::fs::symlink(helpers, stage).is_err() {
        eprintln!("muse: cannot stage WebKit helpers at {}", stage.display());
    } else {
        eprintln!("muse: staged WebKit helpers from {}", helpers.display());
    }
}

#[cfg(test)]
mod tests {
    use super::{APP_ID, application_id};

    /// The retired renderer's replacement modules name no GTK type. This is the
    /// migration's own guard: adding one here is how GTK comes back.
    #[test]
    fn the_state_modules_name_no_gtk_type() {
        for (module, source) in [
            ("settings_view", include_str!("settings_view.rs")),
            ("listings_view", include_str!("listings_view.rs")),
            ("page_state", include_str!("page_state.rs")),
            ("account_state", include_str!("account_state.rs")),
            ("surface_state", include_str!("surface_state.rs")),
        ] {
            assert!(
                !source.contains("gtk4::") && !source.contains("adw::"),
                "{module} named a GTK type"
            );
        }
    }

    #[test]
    fn the_sandbox_id_replaces_the_bundled_one() {
        assert_eq!(
            application_id(Some("org.kythos.UnofficialMuseForLinux".to_owned())),
            "org.kythos.UnofficialMuseForLinux"
        );
        assert_eq!(application_id(None), APP_ID);
        // An empty variable is not an id: the bundled one stands.
        assert_eq!(application_id(Some(String::new())), APP_ID);
    }
}
