//! Mac-parity Muse client for Linux: the React document in the Tauri shell
//! window (`apps/muse-window`), with this process behind it as the state
//! layer. `main` runs a GLib loop, opens the shell window or nothing, and
//! names no toolkit type: GTK and WebKit are gone from this crate's graph.

use std::cell::RefCell;
use std::rc::Rc;
use std::sync::atomic::{AtomicBool, Ordering};

use gio::prelude::*;

mod account_state;
mod app;
mod archived;
mod bundled_webkit;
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
/// names derived from the sandbox's own application id, and this build's own id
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

fn main() {
    if let Err(error) = configure_bundled_webkit() {
        eprintln!("muse: cannot initialize AppImage WebKit helpers: {error}");
        std::process::exit(1);
    }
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
    // The helper probe starts after the bundle layout is validated: its answer is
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
    // Run one-time setup (config folders and interpreter probe) on a worker;
    // the shell can load its first page without waiting for it.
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
    // check and the same staged file as the app's update path.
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
        glib::idle_add_local_once(move || {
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
        glib::idle_add_local_once(move || {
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

/// Validate the packaged WebKitGTK 4.1 engine before starting a probe or
/// opening a window. The non-bundled app still uses the system's WebKitGTK
/// 4.1 and working directory.
fn configure_bundled_webkit() -> Result<(), String> {
    use bundled_webkit::{LIB, appdir, validate};

    let appimage = std::env::var_os("APPIMAGE").is_some();
    let root = std::env::var_os("APPDIR");
    if !appimage && root.is_none() {
        return Ok(());
    }
    let exe = std::env::current_exe().map_err(|error| error.to_string())?;
    let Some(root) = appdir(appimage, root.as_deref(), &exe)? else {
        return Ok(());
    };
    // A staged takeover starts this binary from a wrapper placed in an AppDir:
    // the process is a checkout build, not the bundle's own payload, so the
    // system WebKitGTK 4.1 is the correct engine and there is no bundle layout
    // to validate. The AppImage's own payload always resolves to
    // `<APPDIR>/usr/bin/muse` and is validated strictly below.
    let payload = root
        .canonicalize()
        .map(|path| path.join("usr/bin/muse"))
        .is_ok_and(|path| exe == path);
    if !payload {
        eprintln!(
            "muse: this launch is not the bundle's own payload ({}); using the system WebKit",
            exe.display()
        );
        return Ok(());
    }
    let lib = validate(&exe, root)?;
    LIB.set(lib)
        .map_err(|_| "bundle already initialized".to_owned())
}

#[cfg(test)]
mod tests {
    use super::{APP_ID, application_id};

    /// The crate names no GTK type anywhere. This is the migration's own
    /// guard, and it walks every source file rather than a chosen list:
    /// adding one anywhere is how GTK comes back. `main.rs` is skipped for
    /// the string literals in this test itself.
    #[test]
    fn the_crate_names_no_gtk_type() {
        fn sources(dir: &std::path::Path, out: &mut Vec<std::path::PathBuf>) {
            let Ok(entries) = std::fs::read_dir(dir) else {
                return;
            };
            for entry in entries.flatten() {
                let path = entry.path();
                if path.is_dir() {
                    sources(&path, out);
                } else if path.extension().is_some_and(|ext| ext == "rs")
                    && path.file_name().is_some_and(|name| name != "main.rs")
                {
                    out.push(path);
                }
            }
        }
        let mut files = Vec::new();
        sources(
            std::path::Path::new(concat!(env!("CARGO_MANIFEST_DIR"), "/src")),
            &mut files,
        );
        assert!(!files.is_empty(), "the guard found no sources to read");
        for path in files {
            let Ok(source) = std::fs::read_to_string(&path) else {
                continue;
            };
            for retired in ["gtk4::", "adw::", "libadwaita"] {
                assert!(
                    !source.contains(retired),
                    "{} names {retired}",
                    path.display()
                );
            }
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
