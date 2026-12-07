//! Secondary surfaces for the rewrite: threads, settings, and the
//! lazy page builders behind the sidebar. Each page builds its
//! structure once and refills on every visit, so a revisit never
//! shows a stale list. Service reads ride the chat's ticket slot;
//! pages never dispatch directly.
//!
//! The surfaces land in route order across this milestone; this file
//! grows one page at a time.

use std::collections::VecDeque;
use std::rc::{Rc, Weak};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use super::local_host::Phase;

use super::widget::describe;
use adw::prelude::*;

use super::app::{Chat, SendStart, dispatch};
use super::session::Op;
use crate::ANSWER_POLL;
use muse_account::{ArtifactSummary, ListingItem, Schedule, ServiceListing, TaskRun};

// The sidebar's own context, remembered while its page is shown. A connect
// that fails after the launch painted History can then refill that section
// at once, instead of leaving the empty drawer until the next page visit.
thread_local! {
    static HISTORY_CONTEXT: std::cell::RefCell<Option<Ctx>> = const { std::cell::RefCell::new(None) };
}

/// What a page needs: the chat for reads, the stack to navigate, and
/// a way back to the sign-in screen when the link goes away.
#[derive(Clone)]
pub struct Ctx {
    pub chat: Weak<Chat>,
    pub stack: gtk4::Stack,
    pub sidebar: gtk4::ListBox,
    pub history: gtk4::ListBox,
    pub profile_name: gtk4::Label,
    /// The icon rail: (page, button) pairs so the open page's icon
    /// reads selected beside the sidebar row.
    pub rail: Vec<(String, gtk4::Button)>,
    pub show_signin: Rc<dyn Fn()>,
    pub updates: Rc<std::cell::RefCell<super::update::UpdateCheck>>,
}

/// The rail glyph for a page, if it has one: the bundled SVG name
/// backing the web-shaped menu. The book stands for Feed, the check
/// for Goals, shapes for Library — the web's glyphs land on the
/// sections they open. The rest live in the sidebar list only.
pub fn rail_glyph(page: &str) -> Option<&'static str> {
    match page {
        "chat" => Some("chat"),
        "search" => Some("search"),
        "feed" => Some("library"),
        "browser" => Some("shapes"),
        "computer" => Some("monitor"),
        "ideas" => Some("ideas"),
        "goals" => Some("tasks"),
        "library" => Some("shapes"),
        "memory" => Some("library"),
        "activity" => Some("monitor"),
        "connectors" => Some("shapes"),
        "calendar" => Some("tasks"),
        "mail" => Some("library"),
        "contacts" => Some("library"),
        "notes" => Some("library"),
        _ => None,
    }
}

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

/// Whether showing a page needs a sidebar selection change. Selecting
/// the already-selected row re-fires row_selected, whose handler calls
/// straight back into show(): an unconditional select recurses until
/// the stack overflows.
pub fn needs_select(selected: Option<i32>, target: usize) -> bool {
    selected != Some(target as i32)
}

/// Whether a rail press folds the page drawer away instead of
/// navigating: pressing the icon of the page already on screen while
/// the drawer is open closes the drawer, the way muse.ai's rail does.
pub fn rail_closes(current: Option<&str>, page: &str, drawer_open: bool) -> bool {
    drawer_open && current == Some(page)
}

/// Show a page: build its structure on first visit, refill on every
/// visit, then navigate the stack and the sidebar together. A visit
/// the ticket slot refuses does not leave a blank page behind:
/// while the page stays visible the fill retries a few times, so a
/// skipped visit still lands once the in-flight read clears.
pub fn show(ctx: &Ctx, name: &str) {
    let existing = ctx.stack.child_by_name(name);
    if existing.is_none() {
        let page = build(ctx, name);
        ctx.stack.add_named(&page, Some(name));
    }
    let dispatched = fill(ctx, name);
    ctx.stack.set_visible_child_name(name);
    fill_history(ctx);
    HISTORY_CONTEXT.with(|slot| *slot.borrow_mut() = Some(ctx.clone()));
    // The rail echoes the page beside the sidebar row.
    for (page, button) in &ctx.rail {
        if page == name {
            button.add_css_class("muse-rail-active");
        } else {
            button.remove_css_class("muse-rail-active");
        }
    }
    // Selecting the row re-fires row_selected, whose handler calls
    // straight back into show(): selecting an already-selected row
    // would recurse until the stack overflows. Only select on change.
    let selected = ctx.sidebar.selected_row().map(|row| row.index());
    for (index, page) in PAGES.iter().enumerate() {
        if *page == name
            && needs_select(selected, index)
            && let Some(row) = ctx.sidebar.row_at_index(index as i32)
        {
            ctx.sidebar.select_row(Some(&row));
        }
    }
    if name == "chat"
        && let Some(chat) = ctx.chat.upgrade()
    {
        chat.scroll_to_latest();
    }
    if !dispatched {
        retry_fill_while_visible(ctx, name, 0);
    }
}

/// A skipped visit never leaves a blank page behind: while the page
/// stays visible the fill retries a few times, so a visit that lost
/// the ticket race still lands once the in-flight read clears the
/// slot. Moving to another page stops the retries.
fn retry_fill_while_visible(ctx: &Ctx, name: &str, attempt: u32) {
    const ATTEMPTS: u32 = 5;
    if attempt >= ATTEMPTS {
        return;
    }
    let ctx = ctx.clone();
    let name = name.to_owned();
    gtk4::glib::timeout_add_local(Duration::from_secs(3), move || {
        if ctx.stack.visible_child_name().as_deref() != Some(name.as_str()) {
            return gtk4::glib::ControlFlow::Break;
        }
        if fill(&ctx, &name) {
            return gtk4::glib::ControlFlow::Break;
        }
        retry_fill_while_visible(&ctx, &name, attempt + 1);
        gtk4::glib::ControlFlow::Break
    });
}

fn build(ctx: &Ctx, name: &str) -> gtk4::Box {
    let inner = gtk4::Box::new(gtk4::Orientation::Vertical, 8);
    inner.set_margin_start(16);
    inner.set_margin_end(16);
    inner.set_margin_top(12);
    match name {
        "threads" => {
            // The fifth page of the web UI port, beside the native one:
            // the same rows, groups and side-chat split. Insensitive until
            // the native fill has a listing, so a window cannot open
            // claiming the account has no threads.
            let head_row = gtk4::Box::new(gtk4::Orientation::Horizontal, 8);
            let heading = gtk4::Label::new(Some("Threads"));
            heading.add_css_class("muse-page-title");
            heading.set_halign(gtk4::Align::Start);
            heading.set_hexpand(true);
            head_row.append(&heading);
            let web_view = gtk4::Button::with_label("Web view");
            web_view.set_widget_name("threads-web");
            web_view.set_valign(gtk4::Align::Center);
            web_view.set_sensitive(false);
            web_view.set_tooltip_text(Some(
                "Open these Threads in the web UI slice of the port (read-only)",
            ));
            if !crate::webui::available() {
                web_view.set_tooltip_text(Some("WebKit helpers are unavailable in this build"));
            }
            head_row.append(&web_view);
            {
                // Resolved per press: the snapshot is the rows the native
                // fill last held.
                let chat = ctx.chat.clone();
                web_view.connect_clicked(move |_| {
                    let held = threads_snapshot();
                    let client = chat.upgrade().and_then(|chat| chat.client_handle());
                    if !crate::webui::open_threads_window(held, client) {
                        eprintln!("muse: web view unavailable in this build");
                    }
                });
            }
            inner.append(&head_row);
            let list = gtk4::ListBox::new();
            list.set_widget_name("threads-list");
            inner.append(&list);
            let weak = ctx.chat.clone();
            let stack = ctx.stack.clone();
            let sidebar = ctx.sidebar.clone();
            // Same rule as the drawer's History: a thread opens on
            // activation, so the arrow keys only move the highlight.
            list.connect_row_activated(move |list, row| {
                let name = row.widget_name();
                let Some(id) = name.as_str().strip_prefix("thread:") else {
                    return;
                };
                let id = id.to_owned();
                if let Some(chat) = weak.upgrade() {
                    chat.switch_thread(Some(id));
                }
                list.select_row(None::<&gtk4::ListBoxRow>);
                stack.set_visible_child_name("chat");
                if let Some(chat_row) = sidebar.row_at_index(0) {
                    sidebar.select_row(Some(&chat_row));
                }
            });
        }
        "tasks" => {
            // The third page of the web UI port, beside the native one:
            // the same schedules, runs and local reminders. Insensitive
            // until a read lands, like the other pages' entry points.
            let head_row = gtk4::Box::new(gtk4::Orientation::Horizontal, 8);
            let heading = gtk4::Label::new(Some("Tasks"));
            heading.add_css_class("muse-page-title");
            heading.set_halign(gtk4::Align::Start);
            heading.set_hexpand(true);
            head_row.append(&heading);
            let web_view = gtk4::Button::with_label("Web view");
            web_view.set_widget_name("tasks-web");
            web_view.set_valign(gtk4::Align::Center);
            web_view.set_sensitive(false);
            web_view.set_tooltip_text(Some(
                "Open these Tasks in the web UI slice of the port (read-only)",
            ));
            if !crate::webui::available() {
                web_view.set_tooltip_text(Some("WebKit helpers are unavailable in this build"));
            }
            head_row.append(&web_view);
            {
                let chat = ctx.chat.clone();
                web_view.connect_clicked(move |_| {
                    let held = tasks_snapshot();
                    let client = chat.upgrade().and_then(|chat| chat.client_handle());
                    if !crate::webui::open_tasks_window(held, client) {
                        eprintln!("muse: web view unavailable in this build");
                    }
                });
            }
            inner.append(&head_row);
            // Said once, above the rows: the press starts the service's own
            // work, and the history shows what came of it.
            let run_note = gtk4::Label::new(Some(RUN_NOW_HINT));
            run_note.set_halign(gtk4::Align::Start);
            run_note.set_wrap(true);
            run_note.add_css_class("dim-label");
            inner.append(&run_note);
            let schedules = gtk4::ListBox::new();
            schedules.set_widget_name("tasks-schedules");
            inner.append(&schedules);
            let runs = gtk4::ListBox::new();
            runs.set_widget_name("tasks-runs");
            inner.append(&runs);
            // Local reminders: the durable store the runner
            // notifies from, created and cancelled here. Server
            // schedules above are read-only plus delete; these
            // rows are the Linux half the P4 gate asks for.
            let local_head = gtk4::Label::new(Some("Local reminders"));
            local_head.set_halign(gtk4::Align::Start);
            local_head.add_css_class("muse-section");
            inner.append(&local_head);
            let local_new = gtk4::Button::with_label("New reminder");
            local_new.set_widget_name("tasks-local-new");
            local_new.set_halign(gtk4::Align::Start);
            inner.append(&local_new);
            let local = gtk4::ListBox::new();
            local.set_widget_name("tasks-local");
            local.set_selection_mode(gtk4::SelectionMode::None);
            inner.append(&local);
            let page_new = inner.downgrade();
            local_new.connect_clicked(move |_| {
                if let Some(page) = page_new.upgrade() {
                    show_reminder_dialog(&page);
                }
            });
            // The runner claims without us: re-read the store on a
            // slow tick so a fired reminder shows as notified and
            // a newly due one appears, all without polling the
            // service. The tick ends with the page.
            let page_tick = inner.downgrade();
            gtk4::glib::timeout_add_local(Duration::from_secs(15), move || {
                let Some(page) = page_tick.upgrade() else {
                    return gtk4::glib::ControlFlow::Break;
                };
                refresh_local_tasks(&page);
                gtk4::glib::ControlFlow::Continue
            });
        }
        "feed" => {
            // The web opens on its prompt card above the units: the
            // prompt fills on every visit beside the list, with Edit
            // and the generation state beside it.
            let head_row = gtk4::Box::new(gtk4::Orientation::Horizontal, 8);
            let heading = gtk4::Label::new(Some("Feed"));
            heading.add_css_class("muse-page-title");
            heading.set_halign(gtk4::Align::Start);
            heading.set_hexpand(true);
            head_row.append(&heading);
            // The sixth page of the web UI port, beside the native one.
            // Insensitive until a feed lands, so a window cannot open
            // claiming the feed is empty.
            let web_view = gtk4::Button::with_label("Web view");
            web_view.set_widget_name("feed-web");
            web_view.set_valign(gtk4::Align::Center);
            web_view.set_sensitive(false);
            web_view.set_tooltip_text(Some(
                "Open this Feed in the web UI slice of the port (read-only)",
            ));
            if !crate::webui::available() {
                web_view.set_tooltip_text(Some("WebKit helpers are unavailable in this build"));
            }
            head_row.append(&web_view);
            {
                // Resolved per press: the snapshot is the cards the
                // native paint last held.
                let chat = ctx.chat.clone();
                web_view.connect_clicked(move |_| {
                    let held = feed_snapshot();
                    let client = chat.upgrade().and_then(|chat| chat.client_handle());
                    if !crate::webui::open_feed_window(held, client) {
                        eprintln!("muse: web view unavailable in this build");
                    }
                });
            }
            // Regenerate asks the service for a fresh edition. The first
            // press only arms it; the second sends exactly one request.
            let regenerate = gtk4::Button::with_label("Regenerate");
            regenerate.set_widget_name("feed-regenerate");
            regenerate.set_valign(gtk4::Align::Center);
            regenerate.set_tooltip_text(Some("Generate a fresh edition (two presses)"));
            {
                let chat = ctx.chat.clone();
                let armed = std::rc::Rc::new(std::cell::Cell::new(false));
                let button = regenerate.clone();
                regenerate.connect_clicked(move |_| {
                    if !armed.replace(true) {
                        button.set_label("Press again to regenerate");
                        return;
                    }
                    armed.set(false);
                    button.set_label("Regenerate");
                    if let Some(chat) = chat.upgrade() {
                        send_feed_write(&chat, FeedWrite::Regenerate);
                    }
                });
            }
            head_row.append(&regenerate);
            inner.append(&head_row);
            // The service's own index: one entry, one read, no writes. The
            // results sit above the held cards so a search never hides them.
            let search_row = gtk4::Box::new(gtk4::Orientation::Horizontal, 8);
            let search = gtk4::SearchEntry::new();
            search.set_widget_name("feed-search");
            search.set_placeholder_text(Some("Search the feed"));
            search.set_hexpand(true);
            {
                let chat = ctx.chat.clone();
                search.connect_activate(move |entry| {
                    let query = entry.text().trim().to_owned();
                    if let Some(chat) = chat.upgrade() {
                        chat.search_feed(query);
                    }
                });
            }
            search_row.append(&search);
            inner.append(&search_row);
            let search_status = gtk4::Label::new(None);
            search_status.set_widget_name("feed-search-status");
            search_status.set_xalign(0.0);
            search_status.set_wrap(true);
            search_status.add_css_class("dim-label");
            search_status.set_visible(false);
            inner.append(&search_status);
            let search_list = gtk4::ListBox::new();
            search_list.set_widget_name("feed-search-results");
            search_list.set_selection_mode(gtk4::SelectionMode::None);
            inner.append(&search_list);
            let unit_head = gtk4::Label::new(Some("UNIT DETAIL"));
            unit_head.set_widget_name("feed-unit-heading");
            unit_head.add_css_class("muse-section");
            unit_head.set_halign(gtk4::Align::Start);
            unit_head.set_visible(false);
            inner.append(&unit_head);
            let unit_detail = gtk4::Label::new(None);
            unit_detail.set_widget_name("feed-unit-detail");
            unit_detail.set_xalign(0.0);
            unit_detail.set_wrap(true);
            unit_detail.set_selectable(true);
            unit_detail.set_visible(false);
            inner.append(&unit_detail);
            // A hero_image unit's picture is a tap target: one press sends
            // the service's tap_image for the unit being read.
            let unit_image = gtk4::Button::with_label("Open image");
            unit_image.set_widget_name("feed-unit-image");
            unit_image.set_has_frame(false);
            unit_image.set_halign(gtk4::Align::Start);
            unit_image.set_visible(false);
            unit_image.set_tooltip_text(Some("Open this unit's image (records a tap)"));
            {
                let chat = ctx.chat.clone();
                unit_image.connect_clicked(move |_| {
                    let Some(unit) = feed_unit_snapshot().unit else {
                        return;
                    };
                    if unit.unit_id.is_empty() {
                        return;
                    }
                    if let Some(chat) = chat.upgrade() {
                        send_feed_write(
                            &chat,
                            FeedWrite::Tap {
                                unit_id: unit.unit_id,
                                kind: "tap_image".to_owned(),
                            },
                        );
                    }
                });
            }
            inner.append(&unit_image);
            FEED_SEARCH_PAGE.with(|slot| *slot.borrow_mut() = Some(inner.downgrade()));
            FEED_SEARCH_CHAT.with(|slot| *slot.borrow_mut() = Some(ctx.chat.clone()));
            repaint_feed_search();
            let prompt_head = gtk4::Label::new(Some("YOUR FEED PROMPT"));
            prompt_head.add_css_class("muse-section");
            prompt_head.set_halign(gtk4::Align::Start);
            inner.append(&prompt_head);
            let prompt_row = gtk4::Box::new(gtk4::Orientation::Horizontal, 8);
            let prompt = gtk4::Label::new(None);
            prompt.set_widget_name("feed-prompt");
            prompt.set_wrap(true);
            prompt.set_xalign(0.0);
            prompt.set_hexpand(true);
            prompt.add_css_class("muse-feed-card");
            prompt_row.append(&prompt);
            let edit = gtk4::Button::with_label("Edit");
            edit.add_css_class("flat");
            edit.set_valign(gtk4::Align::Start);
            edit.set_tooltip_text(Some("Edit the feed prompt"));
            prompt_row.append(&edit);
            // Deleting the prompt is one path-only DELETE. The first press
            // only arms it; the second sends exactly one request for the
            // prompt read's own id.
            let delete_prompt = gtk4::Button::with_label("Delete prompt");
            delete_prompt.set_widget_name("feed-prompt-delete");
            delete_prompt.add_css_class("flat");
            delete_prompt.set_valign(gtk4::Align::Start);
            delete_prompt.set_tooltip_text(Some("Delete this feed prompt (two presses)"));
            {
                let chat = ctx.chat.clone();
                let armed = std::rc::Rc::new(std::cell::Cell::new(false));
                let button = delete_prompt.clone();
                delete_prompt.connect_clicked(move |_| {
                    if !armed.replace(true) {
                        button.set_label("Press again to delete");
                        return;
                    }
                    armed.set(false);
                    button.set_label("Delete prompt");
                    let prompt_id = FEED_PROMPT_ID.with(|slot| slot.borrow().clone());
                    if prompt_id.is_empty() {
                        return;
                    }
                    if let Some(chat) = chat.upgrade() {
                        send_feed_write(&chat, FeedWrite::DeletePrompt { prompt_id });
                    }
                });
            }
            prompt_row.append(&delete_prompt);
            inner.append(&prompt_row);
            // Editing dispatches the live-probed prompt replacement,
            // then re-reads the feed so the card proves the new words.
            let prompt_text = prompt.clone();
            let chat_weak = ctx.chat.clone();
            let ctx_owned = ctx.clone();
            let page_weak = inner.downgrade();
            edit.connect_clicked(move |edit| {
                let window = gtk4::Window::new();
                window.set_modal(true);
                window.set_default_size(480, -1);
                window.set_title(Some("Feed prompt"));
                if let Some(root) = edit
                    .root()
                    .and_then(|root| root.downcast::<gtk4::Window>().ok())
                {
                    window.set_transient_for(Some(&root));
                }
                let body = gtk4::Box::new(gtk4::Orientation::Vertical, 12);
                body.set_margin_start(24);
                body.set_margin_end(24);
                body.set_margin_top(20);
                body.set_margin_bottom(20);
                let entry = gtk4::Entry::new();
                entry.set_text(&prompt_text.text());
                entry.set_hexpand(true);
                // The dialog's title is the only words above this field, so
                // the field carries them as its own name.
                crate::widget::describe(&entry, "Feed prompt");
                body.append(&entry);
                let buttons = gtk4::Box::new(gtk4::Orientation::Horizontal, 8);
                let cancel = gtk4::Button::with_label("Cancel");
                cancel.add_css_class("flat");
                buttons.append(&cancel);
                let save = gtk4::Button::with_label("Save");
                save.add_css_class("muse-cta");
                buttons.append(&save);
                body.append(&buttons);
                window.set_child(Some(&body));
                {
                    let window = window.clone();
                    cancel.connect_clicked(move |_| {
                        window.close();
                    });
                }
                let chat_weak = chat_weak.clone();
                let ctx_owned = ctx_owned.clone();
                let page_weak = page_weak.clone();
                {
                    let window = window.clone();
                    save.connect_clicked(move |_| {
                        let words = entry.text().to_string();
                        if words.trim().is_empty() {
                            entry.set_placeholder_text(Some("The prompt needs non-blank words."));
                            return;
                        }
                        let Some(chat) = chat_weak.upgrade() else {
                            return;
                        };
                        let Some(client) = chat.client_handle() else {
                            return;
                        };
                        window.close();
                        let ctx_done = ctx_owned.clone();
                        let page_done = page_weak.clone();
                        super::app::dispatch(
                            &chat,
                            {
                                let client = client.clone();
                                move || client.feed_prompt_update(&words)
                            },
                            move |chat, answer| {
                                let accepted =
                                    answer.as_ref().map(|ok| ok.accepted).unwrap_or(false);
                                if accepted {
                                    show(&ctx_done, "feed");
                                } else if let Some(inner) = page_done.upgrade() {
                                    inner.append(&card_note(
                                        "The service did not change it. Nothing changed.",
                                    ));
                                }
                                let _ = chat;
                            },
                        );
                    });
                }
                window.present();
            });
            let status = gtk4::Button::with_label("");
            status.set_widget_name("feed-status");
            status.set_halign(gtk4::Align::Start);
            status.add_css_class("flat");
            status.add_css_class("dim-label");
            status.set_tooltip_text(Some("Re-read the feed now"));
            inner.append(&status);
            // The web's Generating control re-reads: a press refills
            // the page from the wire, same as a fresh visit.
            {
                let ctx_owned = ctx.clone();
                let page_weak = inner.downgrade();
                status.connect_clicked(move |_| {
                    if page_weak.upgrade().is_none() {
                        return;
                    }
                    show(&ctx_owned, "feed");
                });
            }
            let list = gtk4::ListBox::new();
            list.set_widget_name("feed-list");
            inner.append(&list);
        }
        "search" => {
            // The seventh page of the web UI port. Search is the first page
            // whose native side is a query rather than a listing, so the web
            // slice carries its own query box and its own read: the button is
            // live from the start, and the page says plainly that no search
            // has run yet when the cache is empty.
            let head_row = gtk4::Box::new(gtk4::Orientation::Horizontal, 8);
            let heading = gtk4::Label::new(Some("Search"));
            heading.add_css_class("muse-page-title");
            heading.set_halign(gtk4::Align::Start);
            heading.set_hexpand(true);
            head_row.append(&heading);
            let web_view = gtk4::Button::with_label("Web view");
            web_view.set_widget_name("search-web");
            web_view.set_valign(gtk4::Align::Center);
            web_view.set_sensitive(crate::webui::available());
            web_view.set_tooltip_text(Some(
                "Open Search in the web UI slice of the port (read-only)",
            ));
            if !crate::webui::available() {
                web_view.set_tooltip_text(Some("WebKit helpers are unavailable in this build"));
            }
            head_row.append(&web_view);
            {
                // Resolved per press: the window opens on the query and rows
                // the native search last painted.
                let chat = ctx.chat.clone();
                web_view.connect_clicked(move |_| {
                    let held = search_snapshot();
                    let client = chat.upgrade().and_then(|chat| chat.client_handle());
                    if !crate::webui::open_search_window(held, client) {
                        eprintln!("muse: web view unavailable in this build");
                    }
                });
            }
            inner.append(&head_row);
            let query = gtk4::Box::new(gtk4::Orientation::Horizontal, 8);
            let entry = gtk4::Entry::new();
            entry.set_widget_name("search-query");
            entry.set_hexpand(true);
            entry.set_placeholder_text(Some("Search every conversation"));
            // No caption label sits above the query, so the placeholder is
            // the words the page shows: the name says the same.
            crate::widget::describe(&entry, "Search every conversation");
            query.append(&entry);
            let go = gtk4::Button::with_label("Search");
            query.append(&go);
            inner.append(&query);
            let list = gtk4::ListBox::new();
            list.set_widget_name("search-list");
            inner.append(&list);
            let weak = ctx.chat.clone();
            let ctx_search = ctx.clone();
            let page_weak = inner.downgrade();
            go.connect_clicked(move |_| {
                let Some(inner) = page_weak.upgrade() else {
                    return;
                };
                let Some(chat) = weak.upgrade() else { return };
                do_search(&ctx_search, &chat, &inner);
            });
        }
        "memory" => {
            // The memory page is a query like Search and a read like it: the
            // service's own `memory.search`, then `memory.get` for the address
            // one hit published. Nothing here writes, because the recorded
            // routes hold no memory edit or delete.
            let head_row = gtk4::Box::new(gtk4::Orientation::Horizontal, 8);
            let heading = gtk4::Label::new(Some("Memory"));
            heading.add_css_class("muse-page-title");
            heading.set_halign(gtk4::Align::Start);
            heading.set_hexpand(true);
            head_row.append(&heading);
            let web_view = gtk4::Button::with_label("Web view");
            web_view.set_widget_name("memory-web");
            web_view.set_valign(gtk4::Align::Center);
            web_view.set_sensitive(crate::webui::available());
            web_view.set_tooltip_text(Some(
                "Open Memory in the web UI slice of the port (read-only)",
            ));
            if !crate::webui::available() {
                web_view.set_tooltip_text(Some("WebKit helpers are unavailable in this build"));
            }
            head_row.append(&web_view);
            {
                let chat = ctx.chat.clone();
                web_view.connect_clicked(move |_| {
                    let held = memory_snapshot();
                    let client = chat.upgrade().and_then(|chat| chat.client_handle());
                    if !crate::webui::open_memory_window(held, client) {
                        eprintln!("muse: web view unavailable in this build");
                    }
                });
            }
            inner.append(&head_row);
            let query = gtk4::Box::new(gtk4::Orientation::Horizontal, 8);
            let entry = gtk4::Entry::new();
            entry.set_widget_name("memory-query");
            entry.set_hexpand(true);
            entry.set_placeholder_text(Some("Search what the agent remembers"));
            crate::widget::describe(&entry, "Search what the agent remembers");
            query.append(&entry);
            let go = gtk4::Button::with_label("Search memory");
            query.append(&go);
            inner.append(&query);
            let status = gtk4::Label::new(Some(&memory_sentence(&memory_snapshot())));
            status.set_widget_name("memory-status");
            status.set_halign(gtk4::Align::Start);
            status.set_wrap(true);
            status.add_css_class("dim-label");
            inner.append(&status);
            let list = gtk4::ListBox::new();
            list.set_widget_name("memory-list");
            list.set_selection_mode(gtk4::SelectionMode::None);
            inner.append(&list);
            // The opened passage's own body: read-only text, never an editor.
            let opened = gtk4::Label::new(None);
            opened.set_widget_name("memory-entry");
            opened.set_halign(gtk4::Align::Start);
            opened.set_wrap(true);
            opened.set_selectable(true);
            opened.set_visible(false);
            opened.add_css_class("dim-label");
            inner.append(&opened);
            let ctx_memory = ctx.clone();
            let page_weak = inner.downgrade();
            go.connect_clicked(move |_| {
                let Some(inner) = page_weak.upgrade() else {
                    return;
                };
                do_memory_search(&ctx_memory, &inner);
            });
        }
        "activity" => {
            // Muse 14.1's Activity log (`activity.log`) on the live
            // `activity.list` route: the service's own days, each with its
            // count, and one row per event. Read-only: the pinned route table
            // has no activity write.
            let head_row = gtk4::Box::new(gtk4::Orientation::Horizontal, 8);
            let heading = gtk4::Label::new(Some("Activity"));
            heading.add_css_class("muse-page-title");
            heading.set_halign(gtk4::Align::Start);
            heading.set_hexpand(true);
            head_row.append(&heading);
            inner.append(&head_row);
            let status = gtk4::Label::new(Some(&activity_sentence(&activity_snapshot())));
            status.set_widget_name("activity-status");
            status.set_halign(gtk4::Align::Start);
            status.set_wrap(true);
            status.add_css_class("dim-label");
            inner.append(&status);
            let list = gtk4::ListBox::new();
            list.set_widget_name("activity-list");
            list.set_selection_mode(gtk4::SelectionMode::None);
            inner.append(&list);
            ACTIVITY_PAGE.with(|slot| *slot.borrow_mut() = Some(inner.downgrade()));
        }
        "connectors" => {
            // Muse 14.1's Settings → Connectors surface, on the live reads
            // (`connectors.list`, `custom_connectors.list`, `connectors.get`,
            // `connectors.connect_info`, `connectors.permissions`) plus
            // `connectors.disconnect`, whose contract was probed (path id,
            // JSON body carrying only the optional `session_id`).
            let head_row = gtk4::Box::new(gtk4::Orientation::Horizontal, 8);
            let heading = gtk4::Label::new(Some("Connectors"));
            heading.add_css_class("muse-page-title");
            heading.set_halign(gtk4::Align::Start);
            heading.set_hexpand(true);
            head_row.append(&heading);
            inner.append(&head_row);
            let status = gtk4::Label::new(Some(&connectors_sentence(&connectors_snapshot())));
            status.set_widget_name("connectors-status");
            status.set_xalign(0.0);
            status.set_wrap(true);
            status.add_css_class("dim-label");
            inner.append(&status);
            // The channel inventory is its own read: one press, one
            // `GET /channels/status`, and the rows stay out of the payload.
            let channels_read = gtk4::Button::with_label("Channel status");
            channels_read.set_widget_name("connectors-channels-read");
            channels_read.set_halign(gtk4::Align::Start);
            channels_read.set_tooltip_text(Some("Read the channel inventory once"));
            inner.append(&channels_read);
            let channels = gtk4::Label::new(Some("Channels not read yet."));
            channels.set_widget_name("connectors-channels");
            channels.set_xalign(0.0);
            channels.set_wrap(true);
            channels.add_css_class("dim-label");
            inner.append(&channels);
            connect_channels_read(&channels_read, ctx, &channels);
            let list = gtk4::ListBox::new();
            list.set_widget_name("connectors-list");
            list.set_selection_mode(gtk4::SelectionMode::None);
            inner.append(&list);
            let detail = gtk4::Label::new(None);
            detail.set_widget_name("connectors-detail");
            detail.set_xalign(0.0);
            detail.set_wrap(true);
            detail.set_selectable(true);
            detail.set_visible(false);
            inner.append(&detail);
            CONNECTOR_PAGE.with(|slot| *slot.borrow_mut() = Some(inner.downgrade()));
        }
        "calendar" => {
            // The connector pages keep their own sheet rather than the
            // account's: the crates take a password per call and store none,
            // so the reader types it here and it lives in this process only.
            inner.append(&connector_head("Calendar", "calendar-web", "calendar"));
            let sheet = gtk4::Box::new(gtk4::Orientation::Vertical, 6);
            sheet.append(&connector_field(
                "calendar-host",
                "CalDAV server",
                "dav.example.com",
            ));
            sheet.append(&connector_field("calendar-port", "Port", "443"));
            sheet.append(&connector_field(
                "calendar-user",
                "User name",
                "you@example.com",
            ));
            sheet.append(&connector_field(
                "calendar-path",
                "Calendar path",
                "/remote.php/dav/",
            ));
            sheet.append(&connector_password(
                "calendar-password",
                "Password (kept in memory only)",
            ));
            let presses = gtk4::Box::new(gtk4::Orientation::Horizontal, 8);
            let connect = gtk4::Button::with_label("Connect");
            connect.set_widget_name("calendar-connect");
            let read = gtk4::Button::with_label("Read again");
            read.set_widget_name("calendar-read");
            read.set_tooltip_text(Some("Read the next seven days from this session's link"));
            let forget = gtk4::Button::with_label("Forget");
            forget.set_widget_name("calendar-forget");
            forget.set_tooltip_text(Some("Clear the calendar credentials from this process"));
            presses.append(&connect);
            presses.append(&read);
            presses.append(&forget);
            sheet.append(&presses);
            inner.append(&sheet);
            inner.append(&connector_status("calendar-status"));
            let list = gtk4::ListBox::new();
            list.set_widget_name("calendar-list");
            list.set_selection_mode(gtk4::SelectionMode::None);
            inner.append(&list);
            // The picker: the calendars discovery named, one of which is the
            // staged draft's destination. It is insensitive until a read has
            // named them, rather than offering a target nobody read.
            let picker = gtk4::DropDown::from_strings(&["No calendars read yet"]);
            picker.set_widget_name("calendar-choice");
            picker.set_sensitive(false);
            picker.set_tooltip_text(Some(
                "The calendar a staged event is created in; Connect reads the list",
            ));
            inner.append(&picker);
            inner.append(&connector_compose(
                &[
                    ("calendar-title", "Event title", "Standup"),
                    ("calendar-start", "Starts (UTC)", "2026-12-01T09:00"),
                    ("calendar-end", "Ends (UTC)", "2026-12-01T09:30"),
                    ("calendar-desc", "Description", "optional"),
                ],
                "calendar-stage",
                "Stage event",
                "calendar-staged",
                "calendar-add",
                "Add to calendar",
            ));
            {
                let ctx_calendar = ctx.clone();
                let page_weak = inner.downgrade();
                connect.connect_clicked(move |_| {
                    let Some(inner) = page_weak.upgrade() else {
                        return;
                    };
                    do_calendar_connect(&ctx_calendar, &inner);
                });
            }
            {
                let ctx_calendar = ctx.clone();
                let page_weak = inner.downgrade();
                forget.connect_clicked(move |_| {
                    let Some(inner) = page_weak.upgrade() else {
                        return;
                    };
                    crate::connectors::forget_calendar();
                    clear_connector_secret(&inner, "calendar-password");
                    fill_calendar(&ctx_calendar, &inner);
                });
            }
            {
                let ctx_calendar = ctx.clone();
                let page_weak = inner.downgrade();
                read.connect_clicked(move |_| {
                    let Some(inner) = page_weak.upgrade() else {
                        return;
                    };
                    do_calendar_read(&ctx_calendar, &inner);
                });
            }
            {
                let ctx_calendar = ctx.clone();
                let page_weak = inner.downgrade();
                if let Some(stage) = find_widget(inner.upcast_ref(), "calendar-stage")
                    .and_then(|widget| widget.downcast::<gtk4::Button>().ok())
                {
                    stage.connect_clicked(move |_| {
                        let Some(inner) = page_weak.upgrade() else {
                            return;
                        };
                        do_calendar_stage(&ctx_calendar, &inner);
                    });
                }
            }
            {
                let ctx_calendar = ctx.clone();
                let page_weak = inner.downgrade();
                if let Some(add) = find_widget(inner.upcast_ref(), "calendar-add")
                    .and_then(|widget| widget.downcast::<gtk4::Button>().ok())
                {
                    add.connect_clicked(move |_| {
                        let Some(inner) = page_weak.upgrade() else {
                            return;
                        };
                        do_calendar_add(&ctx_calendar, &inner);
                    });
                }
            }
        }
        "mail" => {
            inner.append(&connector_head("Mail", "mail-web", "mail"));
            let sheet = gtk4::Box::new(gtk4::Orientation::Vertical, 6);
            sheet.append(&connector_field(
                "mail-host",
                "IMAP server",
                "imap.example.com",
            ));
            sheet.append(&connector_field("mail-port", "Port", "993"));
            sheet.append(&connector_field(
                "mail-user",
                "User name",
                "you@example.com",
            ));
            sheet.append(&connector_password(
                "mail-password",
                "Password (kept in memory only)",
            ));
            let presses = gtk4::Box::new(gtk4::Orientation::Horizontal, 8);
            let connect = gtk4::Button::with_label("Connect");
            connect.set_widget_name("mail-connect");
            let read = gtk4::Button::with_label("Read again");
            read.set_widget_name("mail-read");
            read.set_tooltip_text(Some("Read the newest messages from this session's link"));
            let forget = gtk4::Button::with_label("Forget");
            forget.set_widget_name("mail-forget");
            forget.set_tooltip_text(Some("Clear the mailbox credentials from this process"));
            presses.append(&connect);
            presses.append(&read);
            presses.append(&forget);
            sheet.append(&presses);
            inner.append(&sheet);
            inner.append(&connector_status("mail-status"));
            let list = gtk4::ListBox::new();
            list.set_widget_name("mail-list");
            list.set_selection_mode(gtk4::SelectionMode::None);
            inner.append(&list);
            // The opened message: its own sentence, then the crate's plain
            // text. A failed or empty body is never painted as an empty inbox.
            let body_head = gtk4::Label::new(None);
            body_head.set_widget_name("mail-body-head");
            body_head.set_halign(gtk4::Align::Start);
            body_head.set_wrap(true);
            body_head.add_css_class("dim-label");
            inner.append(&body_head);
            let body_text = gtk4::Label::new(None);
            body_text.set_widget_name("mail-body-text");
            body_text.set_halign(gtk4::Align::Start);
            body_text.set_wrap(true);
            body_text.set_selectable(true);
            body_text.set_visible(false);
            inner.append(&body_text);
            inner.append(&connector_compose(
                &[
                    ("mail-to", "To", "name@example.com"),
                    ("mail-subject", "Subject", "Hello"),
                    ("mail-body", "Message", "plain text only"),
                ],
                "mail-stage",
                "Stage message",
                "mail-staged",
                "mail-send",
                "Send message",
            ));
            {
                let ctx_mail = ctx.clone();
                let page_weak = inner.downgrade();
                connect.connect_clicked(move |_| {
                    let Some(inner) = page_weak.upgrade() else {
                        return;
                    };
                    do_mail_connect(&ctx_mail, &inner);
                });
            }
            {
                let ctx_mail = ctx.clone();
                let page_weak = inner.downgrade();
                forget.connect_clicked(move |_| {
                    let Some(inner) = page_weak.upgrade() else {
                        return;
                    };
                    crate::connectors::forget_mail();
                    clear_connector_secret(&inner, "mail-password");
                    fill_mail(&ctx_mail, &inner);
                });
            }
            {
                let ctx_mail = ctx.clone();
                let page_weak = inner.downgrade();
                read.connect_clicked(move |_| {
                    let Some(inner) = page_weak.upgrade() else {
                        return;
                    };
                    do_mail_read(&ctx_mail, &inner);
                });
            }
            {
                let ctx_mail = ctx.clone();
                let page_weak = inner.downgrade();
                if let Some(stage) = find_widget(inner.upcast_ref(), "mail-stage")
                    .and_then(|widget| widget.downcast::<gtk4::Button>().ok())
                {
                    stage.connect_clicked(move |_| {
                        let Some(inner) = page_weak.upgrade() else {
                            return;
                        };
                        do_mail_stage(&ctx_mail, &inner);
                    });
                }
            }
            {
                let ctx_mail = ctx.clone();
                let page_weak = inner.downgrade();
                if let Some(send) = find_widget(inner.upcast_ref(), "mail-send")
                    .and_then(|widget| widget.downcast::<gtk4::Button>().ok())
                {
                    send.connect_clicked(move |_| {
                        let Some(inner) = page_weak.upgrade() else {
                            return;
                        };
                        do_mail_send(&ctx_mail, &inner);
                    });
                }
            }
        }
        "contacts" => {
            // Read-only CardDAV, with the same session-only sheet as Calendar
            // and Mail: the crates take a password per call and store none.
            inner.append(&connector_head("Contacts", "contacts-web", "contacts"));
            let sheet = gtk4::Box::new(gtk4::Orientation::Vertical, 6);
            sheet.append(&connector_field(
                "contacts-host",
                "CardDAV server",
                "dav.example.com",
            ));
            sheet.append(&connector_field("contacts-port", "Port", "443"));
            sheet.append(&connector_field(
                "contacts-user",
                "User name",
                "you@example.com",
            ));
            sheet.append(&connector_field(
                "contacts-path",
                "Base path",
                "/remote.php/dav/",
            ));
            sheet.append(&connector_password(
                "contacts-password",
                "Password (kept in memory only)",
            ));
            let presses = gtk4::Box::new(gtk4::Orientation::Horizontal, 8);
            let connect = gtk4::Button::with_label("Connect");
            connect.set_widget_name("contacts-connect");
            let read = gtk4::Button::with_label("Read again");
            read.set_widget_name("contacts-read");
            read.set_tooltip_text(Some(
                "Read the address books again with the session's own sheet",
            ));
            let forget = gtk4::Button::with_label("Forget");
            forget.set_widget_name("contacts-forget");
            forget.set_tooltip_text(Some("Clear the contacts credentials from this process"));
            presses.append(&connect);
            presses.append(&read);
            presses.append(&forget);
            sheet.append(&presses);
            inner.append(&sheet);
            inner.append(&connector_status("contacts-status"));
            // The book a staged card is created in: only the books a read
            // named, so the approving PUT cannot land in one nobody read.
            let picker = gtk4::DropDown::from_strings(&["No address books read yet"]);
            picker.set_widget_name("contacts-book");
            picker.set_sensitive(false);
            picker.set_tooltip_text(Some(
                "The address book a staged contact is created in; Connect reads the list",
            ));
            inner.append(&picker);
            inner.append(&connector_compose(
                &[
                    ("contacts-given", "Given name", "Ada"),
                    ("contacts-family", "Family name", "Lovelace"),
                    ("contacts-email", "Email", "ada@example.com"),
                    ("contacts-phone", "Phone", "+44 20 7946 0000"),
                ],
                "contacts-stage",
                "Stage contact",
                "contacts-staged",
                "contacts-add",
                "Add contact",
            ));
            let list = gtk4::ListBox::new();
            list.set_widget_name("contacts-list");
            list.set_selection_mode(gtk4::SelectionMode::None);
            inner.append(&list);
            // The opened card: its own sentence, then the fields the vCard
            // actually carried.
            let card_head = gtk4::Label::new(None);
            card_head.set_widget_name("contacts-card-head");
            card_head.set_halign(gtk4::Align::Start);
            card_head.set_wrap(true);
            card_head.add_css_class("dim-label");
            inner.append(&card_head);
            let card_text = gtk4::Label::new(None);
            card_text.set_widget_name("contacts-card-text");
            card_text.set_halign(gtk4::Align::Start);
            card_text.set_wrap(true);
            card_text.set_selectable(true);
            card_text.set_visible(false);
            inner.append(&card_text);
            {
                let ctx_contacts = ctx.clone();
                let page_weak = inner.downgrade();
                connect.connect_clicked(move |_| {
                    let Some(inner) = page_weak.upgrade() else {
                        return;
                    };
                    do_contacts_connect(&ctx_contacts, &inner);
                });
            }
            {
                let ctx_contacts = ctx.clone();
                let page_weak = inner.downgrade();
                read.connect_clicked(move |_| {
                    let Some(inner) = page_weak.upgrade() else {
                        return;
                    };
                    do_contacts_read(&ctx_contacts, &inner);
                });
            }
            {
                let ctx_contacts = ctx.clone();
                let page_weak = inner.downgrade();
                forget.connect_clicked(move |_| {
                    let Some(inner) = page_weak.upgrade() else {
                        return;
                    };
                    crate::connectors::forget_contacts();
                    clear_connector_secret(&inner, "contacts-password");
                    fill_contacts(&ctx_contacts, &inner);
                });
            }
            {
                let ctx_contacts = ctx.clone();
                let page_weak = inner.downgrade();
                if let Some(stage) = find_widget(inner.upcast_ref(), "contacts-stage")
                    .and_then(|widget| widget.downcast::<gtk4::Button>().ok())
                {
                    stage.connect_clicked(move |_| {
                        let Some(inner) = page_weak.upgrade() else {
                            return;
                        };
                        do_contacts_stage(&ctx_contacts, &inner);
                    });
                }
            }
            {
                let ctx_contacts = ctx.clone();
                let page_weak = inner.downgrade();
                if let Some(add) = find_widget(inner.upcast_ref(), "contacts-add")
                    .and_then(|widget| widget.downcast::<gtk4::Button>().ok())
                {
                    add.connect_clicked(move |_| {
                        let Some(inner) = page_weak.upgrade() else {
                            return;
                        };
                        do_contacts_add(&ctx_contacts, &inner);
                    });
                }
            }
        }
        "notes" => {
            // The app's own notebook: a local file under the app's data
            // directory, no server and no credential. The editor writes the
            // selected note, or a new one when nothing is selected.
            inner.append(&connector_head("Notes", "notes-web", "notes"));
            let editor = gtk4::Box::new(gtk4::Orientation::Vertical, 6);
            editor.append(&connector_field(
                "notes-title",
                "Title",
                "What is this note about?",
            ));
            let body_label = gtk4::Label::new(Some("Body"));
            body_label.set_halign(gtk4::Align::Start);
            body_label.add_css_class("dim-label");
            editor.append(&body_label);
            let body_scroll = gtk4::ScrolledWindow::new();
            body_scroll.set_min_content_height(140);
            body_scroll.set_has_frame(true);
            let body_view = gtk4::TextView::new();
            body_view.set_widget_name("notes-body-view");
            body_view.set_wrap_mode(gtk4::WrapMode::WordChar);
            // The body's caption is a label above the frame, so the text view
            // names itself the same way the sheet's entries do.
            crate::widget::describe(&body_view, "Body");
            body_scroll.set_child(Some(&body_view));
            editor.append(&body_scroll);
            let presses = gtk4::Box::new(gtk4::Orientation::Horizontal, 8);
            let new_note = gtk4::Button::with_label("New note");
            new_note.set_widget_name("notes-new");
            new_note.set_tooltip_text(Some("Clear the editor and start a new note"));
            let save = gtk4::Button::with_label("Save note");
            save.set_widget_name("notes-save");
            save.set_tooltip_text(Some("Write the editor's title and body"));
            let delete = gtk4::Button::with_label("Delete");
            delete.set_widget_name("notes-delete");
            delete.set_tooltip_text(Some("Two presses: the first arms, the second deletes"));
            presses.append(&new_note);
            presses.append(&save);
            presses.append(&delete);
            editor.append(&presses);
            inner.append(&editor);
            inner.append(&connector_status("notes-status"));
            let list = gtk4::ListBox::new();
            list.set_widget_name("notes-list");
            list.set_selection_mode(gtk4::SelectionMode::None);
            inner.append(&list);
            let detail_head = gtk4::Label::new(None);
            detail_head.set_widget_name("notes-detail-head");
            detail_head.set_halign(gtk4::Align::Start);
            detail_head.set_wrap(true);
            detail_head.add_css_class("dim-label");
            inner.append(&detail_head);
            let note_title = gtk4::Label::new(None);
            note_title.set_widget_name("notes-note-title");
            note_title.set_halign(gtk4::Align::Start);
            note_title.set_wrap(true);
            note_title.set_visible(false);
            inner.append(&note_title);
            let note_body = gtk4::Label::new(None);
            note_body.set_widget_name("notes-note-body");
            note_body.set_halign(gtk4::Align::Start);
            note_body.set_wrap(true);
            note_body.set_selectable(true);
            note_body.set_visible(false);
            inner.append(&note_body);
            {
                let ctx_notes = ctx.clone();
                let page_weak = inner.downgrade();
                new_note.connect_clicked(move |_| {
                    let Some(inner) = page_weak.upgrade() else {
                        return;
                    };
                    do_notes_new(&ctx_notes, &inner);
                });
            }
            {
                let ctx_notes = ctx.clone();
                let page_weak = inner.downgrade();
                save.connect_clicked(move |_| {
                    let Some(inner) = page_weak.upgrade() else {
                        return;
                    };
                    do_notes_save(&ctx_notes, &inner);
                });
            }
            {
                let ctx_notes = ctx.clone();
                let page_weak = inner.downgrade();
                delete.connect_clicked(move |_| {
                    let Some(inner) = page_weak.upgrade() else {
                        return;
                    };
                    do_notes_delete(&ctx_notes, &inner);
                });
            }
        }
        "upcoming" => {
            // P5's Upcoming surface, beside the web page of the same name:
            // the run the account has next and the approvals waiting on the
            // reader, painted from what the panel already holds.
            let heading = gtk4::Label::new(Some("Upcoming"));
            heading.add_css_class("muse-page-title");
            heading.set_halign(gtk4::Align::Start);
            inner.append(&heading);
            let next_head = gtk4::Label::new(Some("Next scheduled run"));
            next_head.add_css_class("dim-label");
            next_head.set_halign(gtk4::Align::Start);
            inner.append(&next_head);
            let next_run_list = gtk4::ListBox::new();
            next_run_list.set_widget_name("upcoming-next-run");
            next_run_list.set_selection_mode(gtk4::SelectionMode::None);
            inner.append(&next_run_list);
            let waiting = gtk4::Label::new(Some("Waiting on you"));
            waiting.add_css_class("dim-label");
            waiting.set_halign(gtk4::Align::Start);
            inner.append(&waiting);
            let list = gtk4::ListBox::new();
            list.set_widget_name("upcoming-approvals");
            list.set_selection_mode(gtk4::SelectionMode::None);
            // A waiting approval's row opens Chat, where the decision is made:
            // Upcoming names the card and takes the reader to it, and never
            // offers a decision of its own.
            let chat_ctx = ctx.clone();
            list.connect_row_activated(move |_, _| show(&chat_ctx, "chat"));
            inner.append(&list);
        }
        "ideas" | "goals" => {
            let heading = gtk4::Label::new(Some(if name == "ideas" { "Ideas" } else { "Goals" }));
            heading.add_css_class("muse-page-title");
            heading.set_halign(gtk4::Align::Start);
            if name == "goals" {
                // The web's page opens with creation and the
                // Tracking region above the roster.
                let head_row = gtk4::Box::new(gtk4::Orientation::Horizontal, 8);
                heading.set_hexpand(true);
                head_row.append(&heading);
                let create = gtk4::Button::with_label("＋ Create a goal");
                create.add_css_class("muse-cta");
                head_row.append(&create);
                // The second page of the web UI port, beside the native
                // one: the same roster and Tracking rows, so the two can
                // be compared on the same data. Insensitive until a fill
                // lands, for the same reason the Library's is: a window
                // opened on nothing would claim the page is empty.
                let web_view = gtk4::Button::with_label("Web view");
                web_view.set_widget_name("goals-web");
                web_view.set_valign(gtk4::Align::Center);
                web_view.set_sensitive(false);
                web_view.set_tooltip_text(Some(
                    "Open these Goals in the web UI slice of the port (read-only)",
                ));
                if !crate::webui::available() {
                    web_view.set_tooltip_text(Some("WebKit helpers are unavailable in this build"));
                }
                head_row.append(&web_view);
                {
                    // The weak chat is resolved per press: the window opens
                    // late enough that the account link is settled, and the
                    // snapshot is the rows the native fill last held.
                    let chat = ctx.chat.clone();
                    web_view.connect_clicked(move |_| {
                        let held = goals_snapshot();
                        let client = chat.upgrade().and_then(|chat| chat.client_handle());
                        if !crate::webui::open_goals_window(held, client) {
                            eprintln!("muse: web view unavailable in this build");
                        }
                    });
                }
                inner.append(&head_row);
                {
                    let ctx = ctx.clone();
                    let inner_weak = inner.downgrade();
                    create.connect_clicked(move |_| {
                        let Some(inner) = inner_weak.upgrade() else {
                            return;
                        };
                        open_goal_create_dialog(&ctx, &inner, None);
                    });
                }
                let track_head = gtk4::Label::new(Some("Tracking"));
                track_head.add_css_class("muse-section");
                track_head.set_halign(gtk4::Align::Start);
                inner.append(&track_head);
                let tracking = gtk4::ListBox::new();
                tracking.set_widget_name("goals-tracking-list");
                tracking.set_selection_mode(gtk4::SelectionMode::Single);
                inner.append(&tracking);
                let goals_head = gtk4::Label::new(Some("Goals"));
                goals_head.add_css_class("muse-section");
                goals_head.set_halign(gtk4::Align::Start);
                inner.append(&goals_head);
            } else {
                // The fourth page of the web UI port, beside the native
                // one: the same roster, so the two can be compared on the
                // same data. Insensitive until a listing lands, so a window
                // cannot open claiming the page is empty.
                let head_row = gtk4::Box::new(gtk4::Orientation::Horizontal, 8);
                heading.set_hexpand(true);
                head_row.append(&heading);
                let web_view = gtk4::Button::with_label("Web view");
                web_view.set_widget_name("ideas-web");
                web_view.set_valign(gtk4::Align::Center);
                web_view.set_sensitive(false);
                web_view.set_tooltip_text(Some(
                    "Open these Ideas in the web UI slice of the port (read-only)",
                ));
                if !crate::webui::available() {
                    web_view.set_tooltip_text(Some("WebKit helpers are unavailable in this build"));
                }
                head_row.append(&web_view);
                {
                    // Resolved per press: the account link is settled long
                    // before a press, and the snapshot is the rows the
                    // native fill last held.
                    let chat = ctx.chat.clone();
                    web_view.connect_clicked(move |_| {
                        let held = ideas_snapshot();
                        let client = chat.upgrade().and_then(|chat| chat.client_handle());
                        if !crate::webui::open_ideas_window(held, client) {
                            eprintln!("muse: web view unavailable in this build");
                        }
                    });
                }
                inner.append(&head_row);
            }
            // The web's roster is one scrolling list: icon, title,
            // clamped description, overflow menu. Ideas rows open the
            // detail dialog; the page itself does not drill in.
            let list = gtk4::ListBox::new();
            list.set_widget_name(&format!("{name}-list"));
            list.set_selection_mode(gtk4::SelectionMode::Single);
            inner.append(&list);
            // Rows open their detail dialog; the page itself does not
            // drill in. Ideas read the idea, goals read the goal —
            // and the Tracking section reads from its own rows.
            if name == "ideas" || name == "goals" {
                let ctx_owned = ctx.clone();
                let page_name = name.to_owned();
                list.connect_row_selected(move |list, row| {
                    let Some(row) = row else { return };
                    if page_name == "ideas" {
                        open_idea_dialog(&ctx_owned, list, row);
                    } else {
                        open_goal_dialog(&ctx_owned, list, row);
                    }
                });
            }
            if name == "goals"
                && let Some(tracking) = named_list(&inner, "goals-tracking-list")
            {
                let ctx_owned = ctx.clone();
                tracking.connect_row_selected(move |list, row| {
                    let Some(row) = row else { return };
                    open_goal_dialog(&ctx_owned, list, row);
                });
            }
        }
        "library" => {
            let heading = gtk4::Label::new(Some("Library"));
            heading.add_css_class("muse-page-title");
            heading.set_halign(gtk4::Align::Start);
            // The first page of the web UI port, beside the native one:
            // same rows, rendered by the web slice, so the two can be
            // compared on the same data.
            let head_row = gtk4::Box::new(gtk4::Orientation::Horizontal, 12);
            head_row.set_valign(gtk4::Align::Center);
            head_row.append(&heading);
            let web_view = gtk4::Button::with_label("Web view");
            web_view.set_widget_name("library-web");
            web_view.set_halign(gtk4::Align::End);
            web_view.set_hexpand(true);
            // Insensitive until a listing exists: a window that opened on
            // nothing would claim the library is empty when the truth is
            // that this page has not read it yet.
            web_view.set_sensitive(false);
            web_view.set_tooltip_text(Some(
                "Open this Library in the web UI slice of the port (read-only)",
            ));
            if !crate::webui::available() {
                web_view.set_tooltip_text(Some("WebKit helpers are unavailable in this build"));
            }
            head_row.append(&web_view);
            inner.append(&head_row);
            // The weak chat is resolved per press, not per build: the window
            // opens late enough that the account link is settled, and a press
            // after that still finds the same client.
            let chat = ctx.chat.clone();
            web_view.connect_clicked(move |_| {
                let (artifacts, total) = library_snapshot();
                let client = chat.upgrade().and_then(|chat| chat.client_handle());
                if !crate::webui::open_library_window(artifacts, total, client) {
                    eprintln!("muse: web view unavailable in this build");
                }
            });
            // Quick Open filters titles client-side; the tab bar
            // filters by kind. Both repaint from held rows, never the
            // wire, and both are wired here so fills never double-wire.
            let search = gtk4::Entry::new();
            search.set_widget_name("library-search");
            search.set_placeholder_text(Some("Quick Open"));
            search.set_hexpand(true);
            crate::widget::describe(&search, "Quick Open");
            inner.append(&search);
            let tabs = gtk4::Box::new(gtk4::Orientation::Horizontal, 8);
            tabs.set_widget_name("library-tabs");
            inner.append(&tabs);
            let list = gtk4::ListBox::new();
            list.set_widget_name("library-list");
            inner.append(&list);
            let ctx_owned = ctx.clone();
            let page_weak = inner.downgrade();
            search.connect_changed(move |entry| {
                let Some(page) = page_weak.upgrade() else {
                    return;
                };
                let query = entry.text().to_string();
                repaint_library(&ctx_owned, &page, &query);
            });
        }
        "settings" => {
            // The eighth page of the web UI port. Settings is the first page
            // whose native side is held state rather than a listing, so the
            // web view carries the link, the updater's last answer and the
            // policy the chat panel read; the three presses that change
            // anything (check, download, sign out) stay on this page.
            let head_row = gtk4::Box::new(gtk4::Orientation::Horizontal, 8);
            let heading = gtk4::Label::new(Some("Settings"));
            heading.add_css_class("muse-page-title");
            heading.set_halign(gtk4::Align::Start);
            heading.set_hexpand(true);
            head_row.append(&heading);
            let web_view = gtk4::Button::with_label("Web view");
            web_view.set_widget_name("settings-web");
            web_view.set_valign(gtk4::Align::Center);
            web_view.set_sensitive(crate::webui::available());
            web_view.set_tooltip_text(Some("Open Settings in the web UI slice of the port"));
            if !crate::webui::available() {
                web_view.set_tooltip_text(Some("WebKit helpers are unavailable in this build"));
            }
            head_row.append(&web_view);
            {
                // Resolved per press: the window opens on what the app holds
                // now, including the policy the chat panel last read.
                let chat = ctx.chat.clone();
                let press_ctx = ctx.clone();
                web_view.connect_clicked(move |_| {
                    // Resolved per press, so the window opens with whatever the
                    // app holds now and its flips reach the app's own update
                    // path. A window opened without them is read-only.
                    let routes = chat.upgrade().map(|chat| {
                        let mut routes = chat.web_routes();
                        // The update state lives with this panel, so the card's
                        // page presses are attached here, where it is reachable.
                        let (check, install) = update_press_routes(press_ctx.clone());
                        routes.update_check = check;
                        routes.update_install = install;
                        routes
                    });
                    if !crate::webui::open_settings_window(settings_snapshot(), routes) {
                        eprintln!("muse: web view unavailable in this build");
                    }
                });
            }
            inner.append(&head_row);
            // Muse 14.1's Settings is ten panes, not one long scroll. The
            // list names them in the client's own order; a pane backed by a
            // route asks that route once per press, and the four the pinned
            // table has no route for say exactly that.
            // A FlowBox, not a row that clips: ten pills do not fit a narrow
            // window, so the row takes another line instead of hiding panes
            // past the edge. The tab whose pane is on screen carries
            // `current`, the class the shell's page puts on its own pill.
            let panes = gtk4::FlowBox::new();
            panes.set_widget_name("settings-panes");
            panes.set_selection_mode(gtk4::SelectionMode::None);
            panes.set_homogeneous(false);
            panes.set_min_children_per_line(1);
            panes.set_max_children_per_line(10);
            panes.set_column_spacing(6);
            panes.set_row_spacing(6);
            panes.set_halign(gtk4::Align::Fill);
            panes.set_valign(gtk4::Align::Start);
            inner.append(&panes);
            let pane_stack = gtk4::Stack::new();
            pane_stack.set_widget_name("settings-pane-stack");
            pane_stack.set_transition_type(gtk4::StackTransitionType::None);
            inner.append(&pane_stack);
            let (account_tab, account_pane) =
                settings_pane(&pane_stack, &panes, "account", "Account");
            let (activity_tab, activity_pane) =
                settings_pane(&pane_stack, &panes, "activity", "Activity");
            let (general_tab, general_pane) =
                settings_pane(&pane_stack, &panes, "general", "General");
            let (identity_tab, identity_pane) =
                settings_pane(&pane_stack, &panes, "identity", "Identity");
            let (media_tab, media_pane) = settings_pane(&pane_stack, &panes, "media", "Media");
            let (models_tab, models_pane) = settings_pane(&pane_stack, &panes, "models", "Models");
            let (notifications_tab, notifications_pane) =
                settings_pane(&pane_stack, &panes, "notifications", "Notifications");
            let (privacy_tab, privacy_pane) =
                settings_pane(&pane_stack, &panes, "privacy", "Privacy");
            let (spaces_tab, spaces_pane) = settings_pane(&pane_stack, &panes, "spaces", "Spaces");
            let (voice_tab, voice_pane) = settings_pane(&pane_stack, &panes, "voice", "Voice");
            pane_stack.set_visible_child_name("pane-account");
            let pane_tabs = vec![
                account_tab.clone(),
                activity_tab.clone(),
                general_tab.clone(),
                identity_tab.clone(),
                media_tab.clone(),
                models_tab.clone(),
                notifications_tab.clone(),
                privacy_tab.clone(),
                spaces_tab.clone(),
                voice_tab.clone(),
            ];
            for tab in &pane_tabs {
                let peers = pane_tabs.clone();
                let current = tab.clone();
                tab.connect_clicked(move |_| mark_current_pane(&peers, &current));
            }
            mark_current_pane(&pane_tabs, &account_tab);
            // The four route-less panes carry the table's own answer, the same
            // sentence the shell's Settings page prints.
            for (slug, pane) in [
                ("general", &general_pane),
                ("media", &media_pane),
                ("notifications", &notifications_pane),
                ("privacy", &privacy_pane),
            ] {
                let note = gtk4::Label::new(Some(SETTINGS_PANE_NO_ROUTE));
                note.set_widget_name(&format!("settings-pane-{slug}-note"));
                note.set_wrap(true);
                note.set_xalign(0.0);
                note.add_css_class("dim-label");
                pane.append(&note);
            }
            let account_label = settings_pane_read(&account_pane, "account");
            let activity_label = settings_pane_read(&activity_pane, "activity");
            let models_label = settings_pane_read(&models_pane, "models");
            // Freebuff's free tier is only usable inside Freebuff's own
            // product, so this card is a handoff and not a second model
            // provider: the press opens the installed Freebuff Desktop when
            // the desktop knows it, and freebuff.com/chat in the reader's
            // browser otherwise. The model picker above stays the account's
            // (`model.set`), and nothing here touches Freebuff.
            let freebuff_title = gtk4::Label::new(Some(crate::freebuff::CARD_TITLE));
            freebuff_title.set_widget_name("settings-freebuff-title");
            freebuff_title.set_xalign(0.0);
            models_pane.append(&freebuff_title);
            let freebuff_note = gtk4::Label::new(Some(crate::freebuff::CARD_NOTE));
            freebuff_note.set_widget_name("settings-freebuff-note");
            freebuff_note.set_wrap(true);
            freebuff_note.set_xalign(0.0);
            freebuff_note.add_css_class("dim-label");
            models_pane.append(&freebuff_note);
            let freebuff_open = gtk4::Button::with_label(crate::freebuff::BUTTON_LABEL);
            freebuff_open.set_widget_name("settings-freebuff-open");
            models_pane.append(&freebuff_open);
            let freebuff_status = gtk4::Label::new(None);
            freebuff_status.set_widget_name("settings-freebuff-status");
            freebuff_status.set_wrap(true);
            freebuff_status.set_xalign(0.0);
            models_pane.append(&freebuff_status);
            {
                // The app's own sentence, the same one the shell paints: this
                // page never words the outcome itself.
                let status = freebuff_status.clone();
                freebuff_open.connect_clicked(move |_| {
                    let answer = crate::freebuff::open();
                    let line = answer
                        .get("sentence")
                        .and_then(|sentence| sentence.as_str())
                        .unwrap_or("");
                    status.set_text(line);
                });
            }
            let spaces_label = settings_pane_read(&spaces_pane, "spaces");
            let info = gtk4::Label::new(None);
            info.set_widget_name("settings-info");
            info.set_wrap(true);
            info.set_xalign(0.0);
            account_pane.append(&info);
            let updates_title = gtk4::Label::new(Some("Updates"));
            updates_title.set_widget_name("updates-title");
            updates_title.set_xalign(0.0);
            general_pane.append(&updates_title);
            let updates_status = gtk4::Label::new(None);
            updates_status.set_widget_name("updates-status");
            updates_status.set_wrap(true);
            updates_status.set_xalign(0.0);
            general_pane.append(&updates_status);
            let check = gtk4::Button::with_label("Check for updates");
            check.set_widget_name("updates-check");
            general_pane.append(&check);
            let action = gtk4::Button::with_label("Download update");
            action.set_widget_name("updates-action");
            general_pane.append(&action);
            let ctx_check = ctx.clone();
            let page_weak = inner.downgrade();
            check.connect_clicked(move |_| {
                let Some(inner) = page_weak.upgrade() else {
                    return;
                };
                let _ = do_check(&ctx_check, Some(&inner));
            });
            let ctx_action = ctx.clone();
            let page_weak = inner.downgrade();
            action.connect_clicked(move |_| {
                let Some(inner) = page_weak.upgrade() else {
                    return;
                };
                let _ = do_update_action(&ctx_action, Some(&inner));
            });
            // The voice picker, read-only: the inventory the last read held
            // and the voices the service suggests. Nothing here selects a
            // voice -- there is no press that writes the account's choice.
            let voices_title = gtk4::Label::new(Some("Voice"));
            voices_title.set_widget_name("settings-voices-title");
            voices_title.set_xalign(0.0);
            voice_pane.append(&voices_title);
            let voices_status = gtk4::Label::new(None);
            voices_status.set_widget_name("settings-voices-status");
            voices_status.set_wrap(true);
            voices_status.set_xalign(0.0);
            voice_pane.append(&voices_status);
            let voices_rows = gtk4::Label::new(None);
            voices_rows.set_widget_name("settings-voices-rows");
            voices_rows.set_wrap(true);
            voices_rows.set_xalign(0.0);
            voice_pane.append(&voices_rows);
            // The page's controls are grouped by what a press does: reads
            // under Account reads, reversible writes under Maintenance, and
            // the two armed wipes under Destructive actions. Each section
            // is its own box so the groups stay together as the page grows.
            let reads_section = gtk4::Box::new(gtk4::Orientation::Vertical, 6);
            reads_section.set_widget_name("settings-reads");
            let reads_title = gtk4::Label::new(Some("Account reads"));
            reads_title.set_xalign(0.0);
            reads_title.add_css_class("heading");
            reads_section.append(&reads_title);
            account_pane.append(&reads_section);
            let maintenance_section = gtk4::Box::new(gtk4::Orientation::Vertical, 6);
            maintenance_section.set_widget_name("settings-maintenance");
            let maintenance_title = gtk4::Label::new(Some("Maintenance"));
            maintenance_title.set_xalign(0.0);
            maintenance_title.add_css_class("heading");
            maintenance_section.append(&maintenance_title);
            general_pane.append(&maintenance_section);
            let destructive_section = gtk4::Box::new(gtk4::Orientation::Vertical, 6);
            destructive_section.set_widget_name("settings-destructive");
            let destructive_title = gtk4::Label::new(Some("Destructive actions"));
            destructive_title.set_xalign(0.0);
            destructive_title.add_css_class("heading");
            destructive_section.append(&destructive_title);
            general_pane.append(&destructive_section);
            // Two account signals, read one press at a time: the invite
            // badge counters and the training preference.
            let signals = gtk4::Box::new(gtk4::Orientation::Horizontal, 8);
            let invite_read = gtk4::Button::with_label("Invite badge");
            invite_read.set_widget_name("settings-invite-read");
            invite_read.set_tooltip_text(Some("Read the invite badge counters once"));
            let training_read = gtk4::Button::with_label("Training preference");
            training_read.set_widget_name("settings-training-read");
            training_read.set_tooltip_text(Some("Read the product-improvement preference once"));
            signals.append(&invite_read);
            signals.append(&training_read);
            reads_section.append(&signals);
            let invite_label = gtk4::Label::new(Some("Invite badge not read yet."));
            invite_label.set_widget_name("settings-invite");
            invite_label.set_xalign(0.0);
            invite_label.set_wrap(true);
            invite_label.add_css_class("dim-label");
            reads_section.append(&invite_label);
            let training_label = gtk4::Label::new(Some("Training preference not read yet."));
            training_label.set_widget_name("settings-training");
            training_label.set_xalign(0.0);
            training_label.set_wrap(true);
            training_label.add_css_class("dim-label");
            reads_section.append(&training_label);
            connect_invite_read(&invite_read, ctx, &invite_label);
            connect_training_read(&training_read, ctx, &training_label);
            // The three authorized writes: one explicit argument, one press.
            let badge_entry = gtk4::Entry::new();
            badge_entry.set_widget_name("settings-badge-version");
            badge_entry.set_placeholder_text(Some("badge version"));
            badge_entry.set_text("0");
            maintenance_section.append(&badge_entry);
            let badge_seen = gtk4::Button::with_label("Mark badge seen");
            badge_seen.set_widget_name("settings-badge-seen");
            badge_seen.set_halign(gtk4::Align::Start);
            maintenance_section.append(&badge_seen);
            connect_badge_seen(&badge_seen, ctx, &badge_entry, &invite_label);
            let training_switch = gtk4::Switch::new();
            training_switch.set_widget_name("settings-training-switch");
            training_switch.set_active(false);
            training_switch.set_halign(gtk4::Align::Start);
            maintenance_section.append(&training_switch);
            let training_save = gtk4::Button::with_label("Save training");
            training_save.set_widget_name("settings-training-save");
            training_save.set_halign(gtk4::Align::Start);
            maintenance_section.append(&training_save);
            connect_training_save(&training_save, ctx, &training_switch, &training_label);
            // Desktop/agent-VM reads that answer this account, one picker and
            // one press each. The port has no page of its own for them.
            let system_picker = gtk4::DropDown::from_strings(&SYSTEM_READ_ROUTES);
            system_picker.set_widget_name("settings-system-picker");
            system_picker.set_halign(gtk4::Align::Start);
            reads_section.append(&system_picker);
            let system_read = gtk4::Button::with_label("Read selected route");
            system_read.set_widget_name("settings-system-read");
            system_read.set_halign(gtk4::Align::Start);
            reads_section.append(&system_read);
            let system_label = gtk4::Label::new(Some("No system route read yet."));
            system_label.set_widget_name("settings-system-label");
            system_label.set_xalign(0.0);
            system_label.set_wrap(true);
            system_label.add_css_class("dim-label");
            reads_section.append(&system_label);
            connect_system_read(&system_read, ctx, &system_picker, &system_label);
            // The account's own wallet: the macOS client shows the plan and
            // its cards in Settings, and `wallet.get` answers to this account.
            // One press, one read, painted in place; nothing here changes a
            // plan, because `wallet.set` has no recorded body.
            let billing_read = gtk4::Button::with_label("Plan and billing");
            billing_read.set_widget_name("settings-billing-read");
            billing_read.set_halign(gtk4::Align::Start);
            billing_read.set_tooltip_text(Some("Read the account's payment methods once"));
            reads_section.append(&billing_read);
            let billing_label = gtk4::Label::new(Some("Billing not read yet."));
            billing_label.set_widget_name("settings-billing");
            billing_label.set_xalign(0.0);
            billing_label.set_wrap(true);
            billing_label.add_css_class("dim-label");
            reads_section.append(&billing_label);
            connect_billing_read(&billing_read, ctx, &billing_label);
            // The four authorized maintenance writes: two armed destructive
            // controls, two delegated maintenance requests.
            let ideas_reset = gtk4::Button::with_label("Reset ideas");
            ideas_reset.set_widget_name("settings-ideas-reset");
            ideas_reset.set_halign(gtk4::Align::Start);
            destructive_section.append(&ideas_reset);
            let ideas_label = gtk4::Label::new(None);
            ideas_label.set_widget_name("settings-ideas-reset-label");
            ideas_label.set_xalign(0.0);
            ideas_label.set_wrap(true);
            ideas_label.add_css_class("dim-label");
            destructive_section.append(&ideas_label);
            connect_ideas_reset(&ideas_reset, ctx, &ideas_label);
            let onboarding_reset = gtk4::Button::with_label("Restart onboarding");
            onboarding_reset.set_widget_name("settings-onboarding-reset");
            onboarding_reset.set_halign(gtk4::Align::Start);
            destructive_section.append(&onboarding_reset);
            let onboarding_reset_label = gtk4::Label::new(None);
            onboarding_reset_label.set_widget_name("settings-onboarding-reset-label");
            onboarding_reset_label.set_xalign(0.0);
            onboarding_reset_label.set_wrap(true);
            onboarding_reset_label.add_css_class("dim-label");
            destructive_section.append(&onboarding_reset_label);
            connect_onboarding_reset(&onboarding_reset, ctx, &onboarding_reset_label);
            let onboarding_complete = gtk4::Button::with_label("Finish onboarding");
            onboarding_complete.set_widget_name("settings-onboarding-complete");
            onboarding_complete.set_halign(gtk4::Align::Start);
            maintenance_section.append(&onboarding_complete);
            let onboarding_complete_label = gtk4::Label::new(None);
            onboarding_complete_label.set_widget_name("settings-onboarding-complete-label");
            onboarding_complete_label.set_xalign(0.0);
            onboarding_complete_label.set_wrap(true);
            onboarding_complete_label.add_css_class("dim-label");
            maintenance_section.append(&onboarding_complete_label);
            connect_onboarding_complete(&onboarding_complete, ctx, &onboarding_complete_label);
            let memory_consolidate = gtk4::Button::with_label("Consolidate memory");
            memory_consolidate.set_widget_name("settings-memory-consolidate");
            memory_consolidate.set_halign(gtk4::Align::Start);
            maintenance_section.append(&memory_consolidate);
            let memory_reindex = gtk4::Button::with_label("Reindex memory");
            memory_reindex.set_widget_name("settings-memory-reindex");
            memory_reindex.set_halign(gtk4::Align::Start);
            maintenance_section.append(&memory_reindex);
            let memory_label = gtk4::Label::new(None);
            memory_label.set_widget_name("settings-memory-label");
            memory_label.set_xalign(0.0);
            memory_label.set_wrap(true);
            memory_label.add_css_class("dim-label");
            maintenance_section.append(&memory_label);
            connect_memory_upkeep(&memory_consolidate, ctx, &memory_label, false);
            connect_memory_upkeep(&memory_reindex, ctx, &memory_label, true);
            // The onboarding and chat-state reads: this page hosts them
            // because the port has no onboarding surface and the Chat page
            // paints no read pane. Each button is one op, one press.
            let onboarding_title = gtk4::Label::new(Some("Onboarding and chat state"));
            onboarding_title.set_xalign(0.0);
            onboarding_title.add_css_class("dim-label");
            identity_pane.append(&onboarding_title);
            let onboarding_state_read = gtk4::Button::with_label("Onboarding state");
            onboarding_state_read.set_widget_name("settings-onboarding-state-read");
            onboarding_state_read.set_halign(gtk4::Align::Start);
            identity_pane.append(&onboarding_state_read);
            let onboarding_state_label = gtk4::Label::new(Some("Not read yet."));
            onboarding_state_label.set_widget_name("settings-onboarding-state");
            onboarding_state_label.set_xalign(0.0);
            onboarding_state_label.add_css_class("dim-label");
            identity_pane.append(&onboarding_state_label);
            connect_account_read(
                &onboarding_state_read,
                ctx,
                &onboarding_state_label,
                SignalRead::OnboardingState,
                |client| client.onboarding_state(),
                |state| {
                    format!(
                        "Bootstrap mode: {}, questions: {}",
                        if state.bootstrap_mode { "yes" } else { "no" },
                        state.question_count
                    )
                },
            );
            let identity_read = gtk4::Button::with_label("Assistant names");
            identity_read.set_widget_name("settings-onboarding-identity-read");
            identity_read.set_halign(gtk4::Align::Start);
            identity_pane.append(&identity_read);
            let identity_label = gtk4::Label::new(Some("Not read yet."));
            identity_label.set_widget_name("settings-onboarding-identity");
            identity_label.set_xalign(0.0);
            identity_label.set_wrap(true);
            identity_label.add_css_class("dim-label");
            identity_pane.append(&identity_label);
            connect_account_read(
                &identity_read,
                ctx,
                &identity_label,
                SignalRead::OnboardingIdentity,
                |client| client.onboarding_identity(),
                settings_identity_line,
            );
            let questions_read = gtk4::Button::with_label("Onboarding questions");
            questions_read.set_widget_name("settings-onboarding-questions-read");
            questions_read.set_halign(gtk4::Align::Start);
            identity_pane.append(&questions_read);
            let questions_label = gtk4::Label::new(Some("Not read yet."));
            questions_label.set_widget_name("settings-onboarding-questions");
            questions_label.set_xalign(0.0);
            questions_label.set_wrap(true);
            questions_label.add_css_class("dim-label");
            identity_pane.append(&questions_label);
            connect_account_read(
                &questions_read,
                ctx,
                &questions_label,
                SignalRead::OnboardingQuestions,
                |client| client.onboarding_questions(),
                |questions| {
                    format!(
                        "{} questions in bootstrap mode {}",
                        questions.questions.len(),
                        if questions.bootstrap_mode {
                            "on"
                        } else {
                            "off"
                        }
                    )
                },
            );
            let tasks_read = gtk4::Button::with_label("Onboarding tasks");
            tasks_read.set_widget_name("settings-onboarding-tasks-read");
            tasks_read.set_halign(gtk4::Align::Start);
            identity_pane.append(&tasks_read);
            let tasks_label = gtk4::Label::new(Some("Not read yet."));
            tasks_label.set_widget_name("settings-onboarding-tasks");
            tasks_label.set_xalign(0.0);
            tasks_label.set_wrap(true);
            tasks_label.add_css_class("dim-label");
            identity_pane.append(&tasks_label);
            connect_account_read(
                &tasks_read,
                ctx,
                &tasks_label,
                SignalRead::OnboardingTasks,
                |client| client.onboarding_tasks(),
                |tasks| {
                    format!(
                        "{} suggested tasks, first: {}",
                        tasks.len(),
                        tasks.first().map(|task| task.id.as_str()).unwrap_or("none")
                    )
                },
            );
            let variants_read = gtk4::Button::with_label("Onboarding variants");
            variants_read.set_widget_name("settings-onboarding-variants-read");
            variants_read.set_halign(gtk4::Align::Start);
            identity_pane.append(&variants_read);
            let variants_label = gtk4::Label::new(Some("Not read yet."));
            variants_label.set_widget_name("settings-onboarding-variants");
            variants_label.set_xalign(0.0);
            variants_label.set_wrap(true);
            variants_label.add_css_class("dim-label");
            identity_pane.append(&variants_label);
            connect_account_read(
                &variants_read,
                ctx,
                &variants_label,
                SignalRead::OnboardingVariants,
                |client| client.onboarding_variants(),
                |variants| {
                    format!(
                        "{} variants, first: {}",
                        variants.variant_count,
                        variants
                            .variants
                            .first()
                            .map(String::as_str)
                            .unwrap_or("none")
                    )
                },
            );
            let themes_read = gtk4::Button::with_label("Chat theme");
            themes_read.set_widget_name("settings-chat-themes-read");
            themes_read.set_halign(gtk4::Align::Start);
            identity_pane.append(&themes_read);
            let themes_label = gtk4::Label::new(Some("Not read yet."));
            themes_label.set_widget_name("settings-chat-themes");
            themes_label.set_xalign(0.0);
            themes_label.add_css_class("dim-label");
            identity_pane.append(&themes_label);
            connect_account_read(
                &themes_read,
                ctx,
                &themes_label,
                SignalRead::ChatThemes,
                |client| client.chat_themes(),
                |themes| {
                    format!(
                        "Selected theme {} of {} in the order",
                        themes.selected_theme_id,
                        themes.order.len()
                    )
                },
            );
            let theme_entry = gtk4::Entry::new();
            theme_entry.set_widget_name("settings-theme-id");
            theme_entry.set_placeholder_text(Some("theme id"));
            theme_entry.set_text("default");
            maintenance_section.append(&theme_entry);
            let theme_set = gtk4::Button::with_label("Set theme");
            theme_set.set_widget_name("settings-theme-set");
            theme_set.set_halign(gtk4::Align::Start);
            maintenance_section.append(&theme_set);
            connect_theme_set(&theme_set, ctx, &theme_entry, &themes_label);
            let unread_read = gtk4::Button::with_label("Unread count");
            unread_read.set_widget_name("settings-chat-unread-read");
            unread_read.set_halign(gtk4::Align::Start);
            identity_pane.append(&unread_read);
            let unread_label = gtk4::Label::new(Some("Not read yet."));
            unread_label.set_widget_name("settings-chat-unread");
            unread_label.set_xalign(0.0);
            unread_label.add_css_class("dim-label");
            identity_pane.append(&unread_label);
            connect_account_read(
                &unread_read,
                ctx,
                &unread_label,
                SignalRead::ChatUnread,
                |client| client.chat_unread(),
                |unread| format!("{} unread on the newest thread", unread.unread_count),
            );
            let voice_label = settings_pane_read(&voice_pane, "voice");
            let sign_out = gtk4::Button::with_label("Sign out");
            account_pane.append(&sign_out);
            let show_signin = ctx.show_signin.clone();
            sign_out.connect_clicked(move |_| {
                // The native press keeps its silence: the panel has no notice
                // line, while the page prints the app's refusal.
                if let Err(sentence) = crate::pages::sign_out() {
                    eprintln!("muse: sign-out refused: {sentence}");
                }
                show_signin();
            });
            // Each route-backed pane reads its own route on the press that
            // shows it: one request per press, the rule every control on this
            // page keeps. The four route-less panes are not connected to
            // anything, because there is nothing to ask.
            connect_account_read(
                &account_tab,
                ctx,
                &account_label,
                SignalRead::AccountIdentity,
                |client| client.identity(),
                settings_account_line,
            );
            connect_account_read(
                &activity_tab,
                ctx,
                &activity_label,
                SignalRead::ActivityLog,
                |client| client.activity_log(),
                settings_activity_line,
            );
            connect_account_read(
                &identity_tab,
                ctx,
                &identity_label,
                SignalRead::OnboardingIdentity,
                |client| client.onboarding_identity(),
                settings_identity_line,
            );
            connect_account_read(
                &models_tab,
                ctx,
                &models_label,
                SignalRead::Models,
                |client| client.model_get(),
                settings_models_line,
            );
            // A local model server is the additive second source beside the
            // account's own picker: probed once on a worker thread when the
            // pane opens, painted as its own line, and never touching the
            // account's selection. The probe proves a listening port, never a
            // loaded model.
            let local_label = gtk4::Label::new(Some("Checking local model servers…"));
            local_label.set_widget_name("settings-local-servers");
            local_label.set_wrap(true);
            local_label.set_xalign(0.0);
            local_label.add_css_class("dim-label");
            models_pane.append(&local_label);
            {
                // The probe runs off the main thread and only its line crosses
                // back: a widget is not `Send`, so the poll that paints it is
                // created here, the way the chat's own dispatch does.
                let (tx, rx) = std::sync::mpsc::channel::<String>();
                std::thread::spawn(move || {
                    // The harness owns the providers, so it owns the probe: the
                    // app asks it for the line on a worker thread and no
                    // second copy of the ports lives here.
                    let _ = tx.send(muse_agent_runtime::local_providers::servers_line());
                });
                gtk4::glib::timeout_add_local(ANSWER_POLL, move || match rx.try_recv() {
                    Ok(line) => {
                        local_label.set_text(&line);
                        gtk4::glib::ControlFlow::Break
                    }
                    Err(std::sync::mpsc::TryRecvError::Empty) => gtk4::glib::ControlFlow::Continue,
                    Err(std::sync::mpsc::TryRecvError::Disconnected) => {
                        gtk4::glib::ControlFlow::Break
                    }
                });
            }
            connect_account_read(
                &spaces_tab,
                ctx,
                &spaces_label,
                SignalRead::Spaces,
                |client| client.artifacts(),
                settings_spaces_line,
            );
            connect_account_read(
                &voice_tab,
                ctx,
                &voice_label,
                SignalRead::Voices,
                |client| client.voices(),
                |voices| settings_voices_line(voices.voices.len()),
            );
        }
        "localhost" => {
            // The ninth page of the web UI port and S2's last. The host already
            // owns a read model, so the page carries it as held state: grants,
            // pending cards and the activity log as the controller painted
            // them. Every press (grant, start, stop, allow, deny) stays here.
            let head_row = gtk4::Box::new(gtk4::Orientation::Horizontal, 8);
            let heading = gtk4::Label::new(Some("Local host"));
            heading.add_css_class("muse-page-title");
            heading.set_halign(gtk4::Align::Start);
            heading.set_hexpand(true);
            head_row.append(&heading);
            let web_view = gtk4::Button::with_label("Web view");
            web_view.set_widget_name("localhost-web");
            web_view.set_valign(gtk4::Align::Center);
            web_view.set_sensitive(crate::webui::available());
            web_view.set_tooltip_text(Some("Open Local host in the web UI slice of the port"));
            if !crate::webui::available() {
                web_view.set_tooltip_text(Some("WebKit helpers are unavailable in this build"));
            }
            head_row.append(&web_view);
            {
                // Resolved per press: the window opens on what the controller
                // holds now, including any card waiting for a decision.
                let chat = ctx.chat.clone();
                web_view.connect_clicked(move |_| {
                    let routes = chat.upgrade().map(|chat| chat.web_routes());
                    if !crate::webui::open_localhost_window(localhost_snapshot(), routes) {
                        eprintln!("muse: web view unavailable in this build");
                    }
                });
            }
            inner.append(&head_row);
            // The consent copy is the boundary: filenames and
            // content reach Muse only in granted folders, writes
            // only with a local Allow. Nothing here runs until the
            // person checks the box, grants a folder, and starts.
            let intro = gtk4::Label::new(Some(
                "Separate from account connection and the read-only Library. When enabled, Muse may search filenames and read text inside the folders you grant. Filenames and content reach Muse. In a read-only folder every write is refused outright; in a read-write folder, every write requires your local Allow once approval of the exact path and, where text changes, the complete resulting content. Nothing is overwritten, permanently deleted, or run as a shell command.",
            ));
            intro.set_wrap(true);
            intro.set_xalign(0.0);
            inner.append(&intro);
            let identity = gtk4::Label::new(Some(super::local_host::identity_copy()));
            identity.set_widget_name("localhost-identity");
            identity.set_wrap(true);
            identity.set_xalign(0.0);
            identity.add_css_class("dim-label");
            inner.append(&identity);
            let consent = gtk4::CheckButton::with_label(
                "I explicitly enable this local host and allow granted filenames and text to reach Muse.",
            );
            consent.set_widget_name("localhost-consent");
            wrap_check(&consent);
            inner.append(&consent);
            let read_only = gtk4::CheckButton::with_label(
                "Grant read-only: folders granted while this is on can be read and searched, but Muse can never propose a write in them.",
            );
            read_only.set_widget_name("localhost-readonly");
            wrap_check(&read_only);
            inner.append(&read_only);
            let toolbar = gtk4::Box::new(gtk4::Orientation::Horizontal, 8);
            let choose = gtk4::Button::with_label("Grant a folder to Muse…");
            choose.set_widget_name("localhost-choose");
            toolbar.append(&choose);
            let start = gtk4::Button::with_label("Start local host");
            start.set_widget_name("localhost-start");
            start.add_css_class("muse-cta");
            toolbar.append(&start);
            let stop = gtk4::Button::with_label("Stop & revoke all");
            stop.set_widget_name("localhost-stop");
            stop.add_css_class("muse-danger");
            toolbar.append(&stop);
            inner.append(&toolbar);
            let notice = gtk4::Label::new(None);
            notice.set_widget_name("localhost-notice");
            notice.set_wrap(true);
            notice.set_xalign(0.0);
            inner.append(&notice);
            let device = gtk4::Label::new(None);
            device.set_widget_name("localhost-device");
            device.set_xalign(0.0);
            device.add_css_class("dim-label");
            inner.append(&device);
            let grants_head = gtk4::Label::new(Some("Granted folders"));
            grants_head.set_halign(gtk4::Align::Start);
            grants_head.add_css_class("muse-section");
            inner.append(&grants_head);
            let grants = gtk4::ListBox::new();
            grants.set_widget_name("localhost-grants");
            grants.set_selection_mode(gtk4::SelectionMode::None);
            inner.append(&grants);
            // The reader's own way in: the folders they granted are also
            // folders they can find a file in, without asking Muse.
            let search_head = gtk4::Label::new(Some(HOST_SEARCH_HEAD));
            search_head.set_halign(gtk4::Align::Start);
            search_head.add_css_class("muse-section");
            inner.append(&search_head);
            let search_row = gtk4::Box::new(gtk4::Orientation::Horizontal, 8);
            let search_entry = gtk4::SearchEntry::new();
            search_entry.set_widget_name("localhost-search");
            search_entry.set_hexpand(true);
            search_entry.set_placeholder_text(Some("Part of a filename"));
            crate::widget::describe(&search_entry, "Part of a filename");
            search_row.append(&search_entry);
            let find = gtk4::Button::with_label("Search");
            find.set_widget_name("localhost-find");
            search_row.append(&find);
            inner.append(&search_row);
            let search_hint = gtk4::Label::new(None);
            search_hint.set_widget_name("localhost-search-hint");
            search_hint.set_xalign(0.0);
            search_hint.set_wrap(true);
            search_hint.add_css_class("dim-label");
            inner.append(&search_hint);
            let hits = gtk4::ListBox::new();
            hits.set_widget_name("localhost-hits");
            hits.set_selection_mode(gtk4::SelectionMode::None);
            inner.append(&hits);
            // The same way in, one level deeper: the lines that say it, not
            // just the files whose names look right.
            let content_head = gtk4::Label::new(Some(HOST_CONTENT_HEAD));
            content_head.set_halign(gtk4::Align::Start);
            content_head.add_css_class("muse-section");
            inner.append(&content_head);
            let content_row = gtk4::Box::new(gtk4::Orientation::Horizontal, 8);
            let content_entry = gtk4::SearchEntry::new();
            content_entry.set_widget_name("localhost-content");
            content_entry.set_hexpand(true);
            content_entry.set_placeholder_text(Some("Text inside a file"));
            crate::widget::describe(&content_entry, "Text inside a file");
            content_row.append(&content_entry);
            let content_find = gtk4::Button::with_label("Search inside");
            content_find.set_widget_name("localhost-content-find");
            content_row.append(&content_find);
            inner.append(&content_row);
            let content_hint = gtk4::Label::new(None);
            content_hint.set_widget_name("localhost-content-hint");
            content_hint.set_xalign(0.0);
            content_hint.set_wrap(true);
            content_hint.add_css_class("dim-label");
            inner.append(&content_hint);
            let content_hits = gtk4::ListBox::new();
            content_hits.set_widget_name("localhost-content-hits");
            content_hits.set_selection_mode(gtk4::SelectionMode::None);
            inner.append(&content_hits);
            let allow_writes = gtk4::CheckButton::with_label(HOST_POLICY_SENTENCE);
            allow_writes.set_widget_name("localhost-allow-writes");
            wrap_check(&allow_writes);
            inner.append(&allow_writes);
            let cards_head = gtk4::Label::new(Some(HOST_APPROVALS_HEAD));
            cards_head.set_halign(gtk4::Align::Start);
            cards_head.add_css_class("muse-section");
            inner.append(&cards_head);
            let cards = gtk4::ListBox::new();
            cards.set_widget_name("localhost-cards");
            cards.set_selection_mode(gtk4::SelectionMode::None);
            inner.append(&cards);
            let activity_row = gtk4::Box::new(gtk4::Orientation::Horizontal, 8);
            let activity_head = gtk4::Label::new(Some(HOST_ACTIVITY_HEAD));
            activity_head.set_hexpand(true);
            activity_head.set_halign(gtk4::Align::Start);
            activity_head.add_css_class("muse-section");
            activity_row.append(&activity_head);
            let clear_policy = gtk4::Button::with_label("Clear saved write permissions");
            clear_policy.set_widget_name("localhost-clear-policy");
            activity_row.append(&clear_policy);
            let clear = gtk4::Button::with_label("Clear log");
            clear.set_widget_name("localhost-clear");
            activity_row.append(&clear);
            inner.append(&activity_row);
            let log = gtk4::ListBox::new();
            log.set_widget_name("localhost-log");
            log.set_selection_mode(gtk4::SelectionMode::None);
            inner.append(&log);
            wire_localhost(ctx, &inner);
            // The pump lives with the page: poll, repaint, and stop
            // the host when the account goes away. It ends with the
            // page, so a host never outlives its console silently --
            // closing the page leaves cards to expire, never to hang.
            let ctx_pump = ctx.clone();
            let page_weak = inner.downgrade();
            gtk4::glib::timeout_add_local(Duration::from_millis(250), move || {
                let Some(page) = page_weak.upgrade() else {
                    return gtk4::glib::ControlFlow::Break;
                };
                let Some(chat) = ctx_pump.chat.upgrade() else {
                    return gtk4::glib::ControlFlow::Continue;
                };
                {
                    let mut host = chat.host().borrow_mut();
                    if chat.client_handle().is_none()
                        && host.snapshot().phase != Phase::Disconnected
                    {
                        host.stop();
                    }
                    host.poll();
                }
                paint_localhost(&ctx_pump, &page);
                gtk4::glib::ControlFlow::Continue
            });
        }
        _ => {
            let label = gtk4::Label::new(Some("Coming in this milestone"));
            label.set_halign(gtk4::Align::Center);
            label.set_valign(gtk4::Align::Center);
            label.set_vexpand(true);
            inner.append(&label);
        }
    }
    // Pages scroll as a whole: without this, a long list (threads,
    // schedules, Today) sets the window's minimum height and the
    // window opens taller than the screen and cannot shrink.
    let scroll = gtk4::ScrolledWindow::new();
    scroll.set_policy(gtk4::PolicyType::Never, gtk4::PolicyType::Automatic);
    scroll.set_vexpand(true);
    scroll.set_child(Some(&inner));
    let page = gtk4::Box::new(gtk4::Orientation::Vertical, 0);
    page.append(&scroll);
    page
}

/// The page's search entry text, trimmed: the query a press means.
fn search_query(page: &gtk4::Box) -> String {
    named_search_entry(page, "localhost-search")
        .map(|entry| entry.text().trim().to_owned())
        .unwrap_or_default()
}

/// The content entry's text, trimmed: the query a press means.
fn content_query(page: &gtk4::Box) -> String {
    named_search_entry(page, "localhost-content")
        .map(|entry| entry.text().trim().to_owned())
        .unwrap_or_default()
}

/// The content press: the controller validates the query and queues the read,
/// and the answer arrives through the page's own pump.
fn run_localhost_content(ctx: &Ctx, page: &gtk4::glib::WeakRef<gtk4::Box>, query: &str) {
    let Some(page) = page.upgrade() else {
        return;
    };
    let Some(chat) = ctx.chat.upgrade() else {
        return;
    };
    match chat.host().borrow_mut().search_content(query) {
        Ok(()) => paint_localhost(ctx, &page),
        Err(sentence) => {
            localhost_note(&page, sentence);
            paint_localhost(ctx, &page);
        }
    }
}

/// The search press: the controller validates the query and queues the walk.
/// Its answer arrives through the page's pump, which repaints from the
/// snapshot, so this only reports a refusal the controller did not queue.
fn run_localhost_search(ctx: &Ctx, page: &gtk4::glib::WeakRef<gtk4::Box>, query: &str) {
    let Some(page) = page.upgrade() else {
        return;
    };
    let Some(chat) = ctx.chat.upgrade() else {
        return;
    };
    match chat.host().borrow_mut().search(query) {
        Ok(()) => paint_localhost(ctx, &page),
        Err(sentence) => {
            localhost_note(&page, sentence);
            paint_localhost(ctx, &page);
        }
    }
}

/// A hit's press: the broker's bounded text read, drawn in the app's own
/// window. A refusal (not UTF-8, too large, folder revoked) is the page's
/// notice, never a silent nothing.
fn open_localhost_preview(
    ctx: &Ctx,
    page: &gtk4::glib::WeakRef<gtk4::Box>,
    folder: &str,
    path: &str,
) {
    let Some(page) = page.upgrade() else {
        return;
    };
    let Some(chat) = ctx.chat.upgrade() else {
        return;
    };
    let parent = page
        .root()
        .and_then(|root| root.downcast::<gtk4::Window>().ok());
    match chat.host().borrow_mut().read_file(folder, path) {
        Ok(preview) => file_preview_window(&preview, parent.as_ref()),
        Err(sentence) => localhost_note(&page, &sentence),
    }
}

/// A matched file's text in a window of its own: the space preview's shape, so
/// a preview always looks like the app and never like a page.
pub(crate) fn file_preview_window(
    preview: &super::local_host::FilePreview,
    parent: Option<&gtk4::Window>,
) {
    let window = gtk4::Window::new();
    window.set_modal(true);
    window.set_default_size(620, 520);
    window.set_title(Some(&format!("{} · {}", preview.folder, preview.path)));
    if let Some(root) = parent {
        window.set_transient_for(Some(root));
    }
    let body = gtk4::Box::new(gtk4::Orientation::Vertical, 12);
    body.set_margin_start(20);
    body.set_margin_end(20);
    body.set_margin_top(16);
    body.set_margin_bottom(16);
    let head = gtk4::Label::new(Some(&format!(
        "{} · {} bytes",
        preview.path,
        preview.content.len()
    )));
    head.set_xalign(0.0);
    head.add_css_class("title-4");
    body.append(&head);
    let view = gtk4::TextView::new();
    view.set_editable(false);
    view.set_cursor_visible(false);
    view.set_monospace(true);
    view.set_wrap_mode(gtk4::WrapMode::WordChar);
    // Read-only, so no caption introduces it: the name says what it holds.
    crate::widget::describe(&view, "File contents");
    view.buffer().set_text(&preview.content);
    let scroll = gtk4::ScrolledWindow::new();
    scroll.set_policy(gtk4::PolicyType::Automatic, gtk4::PolicyType::Automatic);
    scroll.set_vexpand(true);
    scroll.set_child(Some(&view));
    body.append(&scroll);
    let close = gtk4::Button::with_label("Close");
    close.add_css_class("muse-cta");
    body.append(&close);
    window.set_child(Some(&body));
    let window_close = window.clone();
    close.connect_clicked(move |_| window_close.close());
    window.present();
}

thread_local! {
    /// The one compact compose window this process owns: a second press
    /// raises the window that exists instead of stacking another.
    static QUICK_WINDOW: std::cell::RefCell<Option<gtk4::Window>> =
        const { std::cell::RefCell::new(None) };
    /// What Quick Chat has handed to the app's send path, bounded so a long
    /// session cannot grow it. The widget test reads this to prove one press
    /// is one message and that a blank press is none.
    static QUICK_SENDS: std::cell::RefCell<Vec<String>> =
        const { std::cell::RefCell::new(Vec::new()) };
}

/// Record one Quick Chat hand-off to the app's own send path.
fn record_quick_send(text: &str) {
    QUICK_SENDS.with(|sends| {
        let mut sends = sends.borrow_mut();
        if sends.len() >= 16 {
            sends.remove(0);
        }
        sends.push(text.chars().take(200).collect());
    });
}

/// Take every message Quick Chat has sent since the last read. Test-only:
/// the surface itself never needs the record back.
#[cfg(test)]
pub(crate) fn take_quick_sends() -> Vec<String> {
    QUICK_SENDS.with(|sends| std::mem::take(&mut *sends.borrow_mut()))
}

/// The compact compose surface: one entry, one Send, the reply as the app
/// streams it, and a Close that only hides the window.
///
/// It sends through the chat panel's own path (`Chat::quick_send`), so the
/// slot, the bridge stream and the transcript are the ones the chat page
/// already uses: Quick Chat is a second way in, never a second connection.
/// Reachable from any page through the drawer's button and the window's
/// Ctrl+Shift+Space.
pub(crate) fn show_quick_chat(ctx: &Ctx) {
    if let Some(window) = QUICK_WINDOW.with(|slot| slot.borrow().clone()) {
        repaint_quick_chat();
        if let Some(entry) = find_widget(window.upcast_ref(), "quick-chat-input")
            .and_then(|widget| widget.downcast::<gtk4::Entry>().ok())
        {
            entry.grab_focus();
        }
        window.present();
        return;
    }
    let window = gtk4::Window::new();
    window.set_title(Some("Quick chat"));
    window.set_default_size(420, 240);
    window.set_widget_name("quick-chat");
    let body = gtk4::Box::new(gtk4::Orientation::Vertical, 8);
    body.set_margin_start(16);
    body.set_margin_end(16);
    body.set_margin_top(14);
    body.set_margin_bottom(14);
    let head = gtk4::Label::new(Some("QUICK CHAT"));
    head.add_css_class("muse-section");
    head.set_halign(gtk4::Align::Start);
    body.append(&head);
    let entry = gtk4::Entry::new();
    entry.set_widget_name("quick-chat-input");
    entry.set_placeholder_text(Some("Message Muse"));
    body.append(&entry);
    let buttons = gtk4::Box::new(gtk4::Orientation::Horizontal, 8);
    let send = gtk4::Button::with_label("Send");
    send.set_widget_name("quick-chat-send");
    send.add_css_class("muse-cta");
    let close = gtk4::Button::with_label("Close");
    close.set_widget_name("quick-chat-close");
    close.add_css_class("flat");
    buttons.append(&send);
    buttons.append(&close);
    body.append(&buttons);
    let reply = gtk4::Label::new(Some("No reply yet."));
    reply.set_widget_name("quick-chat-reply");
    reply.set_xalign(0.0);
    reply.set_wrap(true);
    reply.set_selectable(true);
    reply.set_valign(gtk4::Align::Start);
    // A long reply must not stretch the surface: the window is compact by
    // contract, so the reply scrolls inside its slice of it instead of asking
    // the window for every line the newest turn holds. Without this the window
    // grew to the height of the whole assistant turn (420x1332 on a long one).
    let reply_scroll = gtk4::ScrolledWindow::new();
    reply_scroll.set_policy(gtk4::PolicyType::Never, gtk4::PolicyType::Automatic);
    reply_scroll.set_vexpand(true);
    reply_scroll.set_child(Some(&reply));
    body.append(&reply_scroll);
    let note = gtk4::Label::new(None);
    note.set_widget_name("quick-chat-note");
    note.set_xalign(0.0);
    note.set_wrap(true);
    note.add_css_class("dim-label");
    body.append(&note);
    window.set_child(Some(&body));
    // One press hands the entry's words to the app's send path once. A blank
    // press and a refusal are answered here, beside the entry, so the surface
    // is never a silent empty box.
    {
        let ctx = ctx.clone();
        let entry_for_send = entry.clone();
        let reply_for_send = reply.clone();
        let note_for_send = note.clone();
        send.connect_clicked(move |_| {
            let text = entry_for_send.text().trim().to_owned();
            if text.is_empty() {
                note_for_send.set_text("Type a message first.");
                return;
            }
            record_quick_send(&text);
            let Some(chat) = ctx.chat.upgrade() else {
                note_for_send.set_text("The chat panel is not available in this window.");
                return;
            };
            match chat.quick_send(&text) {
                SendStart::Refused(sentence) => {
                    // Nothing was sent, and the words stay where they were.
                    note_for_send.set_text(sentence);
                    entry_for_send.grab_focus();
                }
                _ => {
                    entry_for_send.set_text("");
                    note_for_send.set_text("");
                    reply_for_send.set_text("Muse is replying…");
                }
            }
        });
    }
    // Enter is a Send press, the same one the chat panel's entry makes.
    {
        let send_for_enter = send.clone();
        entry.connect_activate(move |_| send_for_enter.emit_clicked());
    }
    {
        let window_for_close = window.clone();
        close.connect_clicked(move |_| window_for_close.set_visible(false));
    }
    // The title bar's close hides the surface instead of destroying it: the
    // next press raises the same window with its held reply.
    {
        let window_for_request = window.clone();
        window.connect_close_request(move |_| {
            window_for_request.set_visible(false);
            gtk4::glib::Propagation::Stop
        });
    }
    QUICK_WINDOW.with(|slot| *slot.borrow_mut() = Some(window.clone()));
    repaint_quick_chat();
    window.present();
    entry.grab_focus();
}

/// Paint Quick Chat's one reply line from the held transcript -- the same one
/// the chat page follows, so the delta that grows a reply there grows this
/// line here, and the surface never claims a reply the app has not got.
pub(crate) fn repaint_quick_chat() {
    let Some(window) = QUICK_WINDOW.with(|slot| slot.borrow().clone()) else {
        return;
    };
    let Some(reply) = find_widget(window.upcast_ref(), "quick-chat-reply")
        .and_then(|widget| widget.downcast::<gtk4::Label>().ok())
    else {
        return;
    };
    let held = chat_snapshot();
    let newest = held
        .rows
        .iter()
        .rev()
        .find(|row| row.role == "assistant" && !row.text.trim().is_empty())
        .map(|row| row.text.trim().to_owned());
    let text = match newest {
        Some(text) => text,
        None if held.sending => "Muse is replying…".to_owned(),
        None => "No reply yet.".to_owned(),
    };
    reply.set_text(&text);
}

/// Re-poll the host and repaint the page: the pump tick and
/// every press land here, so cards, replies and the notice never
/// go stale while the page shows.
fn refresh_localhost(ctx: &Ctx, page: &gtk4::Box) -> bool {
    let Some(chat) = ctx.chat.upgrade() else {
        return true;
    };
    chat.host().borrow_mut().poll();
    paint_localhost(ctx, page);
    true
}

/// Set the page's notice line. Controller failures that carry no
/// state change (a refused grant, a failed press) surface here
/// instead of silently doing nothing.
fn localhost_note(page: &gtk4::Box, text: &str) {
    if let Some(notice) = named_label(page, "localhost-notice") {
        notice.set_text(text);
    }
}

/// Wire the Local host page's buttons once; repainting only swaps
/// rows, never handlers. Every press repaints afterwards so the
/// notice, grants and cards always show the controller's answer.
fn wire_localhost(ctx: &Ctx, page: &gtk4::Box) {
    let ctx_find = ctx.clone();
    let page_find = page.downgrade();
    if let Some(find) = named_button(page, "localhost-find") {
        find.connect_clicked(move |_| {
            let Some(page) = page_find.upgrade() else {
                return;
            };
            let query = search_query(&page);
            run_localhost_search(&ctx_find, &page_find, &query);
        });
    }
    let ctx_enter = ctx.clone();
    let page_enter = page.downgrade();
    if let Some(entry) = named_search_entry(page, "localhost-search") {
        entry.connect_activate(move |_| {
            let Some(page) = page_enter.upgrade() else {
                return;
            };
            let query = search_query(&page);
            run_localhost_search(&ctx_enter, &page_enter, &query);
        });
    }
    let ctx_content = ctx.clone();
    let page_content = page.downgrade();
    if let Some(find) = named_button(page, "localhost-content-find") {
        find.connect_clicked(move |_| {
            let Some(page) = page_content.upgrade() else {
                return;
            };
            let query = content_query(&page);
            run_localhost_content(&ctx_content, &page_content, &query);
        });
    }
    let ctx_content_enter = ctx.clone();
    let page_content_enter = page.downgrade();
    if let Some(entry) = named_search_entry(page, "localhost-content") {
        entry.connect_activate(move |_| {
            let Some(page) = page_content_enter.upgrade() else {
                return;
            };
            let query = content_query(&page);
            run_localhost_content(&ctx_content_enter, &page_content_enter, &query);
        });
    }
    let ctx_consent = ctx.clone();
    let page_consent = page.downgrade();
    if let Some(consent) = named_check(page, "localhost-consent") {
        consent.connect_toggled(move |_| {
            let Some(page) = page_consent.upgrade() else {
                return;
            };
            paint_localhost(&ctx_consent, &page);
        });
    }
    let ctx_choose = ctx.clone();
    let page_choose = page.downgrade();
    if let Some(choose) = named_button(page, "localhost-choose") {
        choose.connect_clicked(move |_| {
            let Some(page) = page_choose.upgrade() else {
                return;
            };
            let consent = named_check(&page, "localhost-consent")
                .map(|check| check.is_active())
                .unwrap_or(false);
            let read_only = named_check(&page, "localhost-readonly")
                .map(|check| check.is_active())
                .unwrap_or(true);
            let parent = page
                .root()
                .and_then(|root| root.downcast::<gtk4::Window>().ok());
            let dialog = gtk4::FileChooserNative::new(
                Some("Grant a folder to Muse"),
                parent.as_ref(),
                gtk4::FileChooserAction::SelectFolder,
                Some("Grant"),
                Some("Cancel"),
            );
            dialog.set_select_multiple(false);
            dialog.set_modal(true);
            let ctx_done = ctx_choose.clone();
            let page_done = page_choose.clone();
            dialog.connect_response(move |dialog, response| {
                if response == gtk4::ResponseType::Accept
                    && let Some(path) = dialog
                        .files()
                        .item(0)
                        .and_then(|file| file.downcast::<gtk4::gio::File>().ok())
                        .and_then(|file| file.path())
                    && let Some(chat) = ctx_done.chat.upgrade()
                {
                    if let Err(e) = chat.host().borrow().grant(path, consent, !read_only)
                        && let Some(page) = page_done.upgrade()
                    {
                        localhost_note(&page, e);
                    }
                    if let Some(page) = page_done.upgrade() {
                        refresh_localhost(&ctx_done, &page);
                    }
                }
                dialog.destroy();
            });
            dialog.show();
        });
    }
    let ctx_start = ctx.clone();
    let page_start = page.downgrade();
    if let Some(start) = named_button(page, "localhost-start") {
        start.connect_clicked(move |_| {
            let Some(page) = page_start.upgrade() else {
                return;
            };
            let Some(chat) = ctx_start.chat.upgrade() else {
                return;
            };
            let Some(client) = chat.client_handle() else {
                localhost_note(&page, "Link your account first.");
                return;
            };
            let consent = named_check(&page, "localhost-consent")
                .map(|check| check.is_active())
                .unwrap_or(false);
            let config = client.bridge_config();
            if let Err(e) = chat.host().borrow_mut().start(Some(config), consent) {
                localhost_note(&page, e);
            }
            // The saved permission belongs to the folders: reflect
            // it in the switch now that a session exists to hold it.
            let policies = chat.host().borrow().snapshot().policies;
            if let Some(allow) = named_check(&page, "localhost-allow-writes") {
                *chat.local_host_sync.borrow_mut() = true;
                allow.set_active(!policies.is_empty());
                *chat.local_host_sync.borrow_mut() = false;
            }
            refresh_localhost(&ctx_start, &page);
        });
    }
    let ctx_stop = ctx.clone();
    let page_stop = page.downgrade();
    if let Some(stop) = named_button(page, "localhost-stop") {
        stop.connect_clicked(move |_| {
            let Some(page) = page_stop.upgrade() else {
                return;
            };
            let Some(chat) = ctx_stop.chat.upgrade() else {
                return;
            };
            chat.host().borrow_mut().stop();
            if let Some(consent) = named_check(&page, "localhost-consent") {
                consent.set_active(false);
            }
            refresh_localhost(&ctx_stop, &page);
        });
    }
    let ctx_writes = ctx.clone();
    let page_writes = page.downgrade();
    if let Some(allow) = named_check(page, "localhost-allow-writes") {
        allow.connect_toggled(move |button| {
            let Some(page) = page_writes.upgrade() else {
                return;
            };
            let Some(chat) = ctx_writes.chat.upgrade() else {
                return;
            };
            if *chat.local_host_sync.borrow() {
                return;
            }
            let active = button.is_active();
            if let Err(e) = chat.host().borrow_mut().set_write_policy(active) {
                localhost_note(&page, e);
                // Revert the switch to the saved state: with no
                // session the press cannot take effect, and a stuck
                // switch would claim a permission nobody holds.
                let saved = !chat.host().borrow().snapshot().policies.is_empty();
                *chat.local_host_sync.borrow_mut() = true;
                button.set_active(saved);
                *chat.local_host_sync.borrow_mut() = false;
            }
            refresh_localhost(&ctx_writes, &page);
        });
    }
    let ctx_clear_policy = ctx.clone();
    let page_clear_policy = page.downgrade();
    if let Some(clear) = named_button(page, "localhost-clear-policy") {
        clear.connect_clicked(move |_| {
            let Some(page) = page_clear_policy.upgrade() else {
                return;
            };
            let Some(chat) = ctx_clear_policy.chat.upgrade() else {
                return;
            };
            if let Err(error) = chat.host().borrow_mut().clear_folder_policies() {
                localhost_note(&page, error);
            }
            refresh_localhost(&ctx_clear_policy, &page);
        });
    }
    let ctx_clear = ctx.clone();
    let page_clear = page.downgrade();
    if let Some(clear) = named_button(page, "localhost-clear") {
        clear.connect_clicked(move |_| {
            let Some(page) = page_clear.upgrade() else {
                return;
            };
            let Some(chat) = ctx_clear.chat.upgrade() else {
                return;
            };
            chat.host().borrow_mut().clear_log();
            refresh_localhost(&ctx_clear, &page);
        });
    }
}

/// Render the host snapshot: notice, grants, approval cards and
/// the activity log. Rows are rebuilt, so card buttons below are
/// wired fresh on every repaint and never dangle at old cards.
fn paint_localhost(ctx: &Ctx, page: &gtk4::Box) {
    let Some(chat) = ctx.chat.upgrade() else {
        return;
    };
    let snap = chat.host().borrow().snapshot();
    // The web view reads this, so every paint keeps the projection current --
    // and the page follows the same 250 ms pump the native section does.
    project_localhost(&snap);
    if let Some(notice) = named_label(page, "localhost-notice") {
        notice.set_text(&snap.notice);
    }
    if let Some(device) = named_label(page, "localhost-device") {
        match snap.node_id.as_deref() {
            Some(id) => {
                device.set_text(&format!("Device {id}"));
                device.set_visible(true);
            }
            None => device.set_visible(false),
        }
    }
    if let Some(grants) = named_list(page, "localhost-grants") {
        clear_list(&grants);
        if snap.grants.is_empty() {
            let row = gtk4::ListBoxRow::new();
            row.set_selectable(false);
            let dim = gtk4::Label::new(Some("No folders granted."));
            dim.set_xalign(0.0);
            dim.add_css_class("dim-label");
            row.set_child(Some(&dim));
            grants.append(&row);
        }
        for grant in &snap.grants {
            let row = gtk4::ListBoxRow::new();
            row.set_selectable(false);
            let line = gtk4::Label::new(Some(&grant_row_text(
                &grant.label,
                &grant.root,
                grant.writable,
                snap.policies.iter().any(|root| root == &grant.root),
            )));
            line.set_xalign(0.0);
            line.set_wrap(true);
            row.set_child(Some(&line));
            grants.append(&row);
        }
    }
    if let Some(hint) = named_label(page, "localhost-search-hint") {
        hint.set_text(&search_summary(&snap.search, snap.searching));
    }
    if let Some(hits) = named_list(page, "localhost-hits") {
        clear_list(&hits);
        for hit in snap
            .search
            .as_ref()
            .map(|search| search.hits.as_slice())
            .unwrap_or(&[])
        {
            let row = gtk4::ListBoxRow::new();
            row.set_selectable(false);
            // The row opens the file's text: the broker's own bounded read,
            // never a shell "open" and never a path outside the grant.
            let button = gtk4::Button::with_label(&format!("{} · {}", hit.folder, hit.path));
            button.add_css_class("flat");
            button.set_halign(gtk4::Align::Start);
            if let Some(label) = button
                .child()
                .and_then(|child| child.downcast::<gtk4::Label>().ok())
            {
                label.set_xalign(0.0);
                label.set_wrap(true);
            }
            let ctx_hit = ctx.clone();
            let page_hit = page.downgrade();
            let folder = hit.folder.clone();
            let path = hit.path.clone();
            button.connect_clicked(move |_| {
                open_localhost_preview(&ctx_hit, &page_hit, &folder, &path);
            });
            row.set_child(Some(&button));
            hits.append(&row);
        }
    }
    if let Some(hint) = named_label(page, "localhost-content-hint") {
        hint.set_text(&content_summary(&snap.content, snap.searching_content));
    }
    if let Some(hits) = named_list(page, "localhost-content-hits") {
        clear_list(&hits);
        for hit in snap
            .content
            .as_ref()
            .map(|search| search.hits.as_slice())
            .unwrap_or(&[])
        {
            let row = gtk4::ListBoxRow::new();
            row.set_selectable(false);
            // A matching line opens the file it lives in: the same bounded
            // read a filename hit makes, so both cards end in the same place.
            let button = gtk4::Button::with_label(&format!(
                "{} · {}:{} · {}",
                hit.folder, hit.path, hit.line, hit.text
            ));
            button.add_css_class("flat");
            button.set_halign(gtk4::Align::Start);
            if let Some(label) = button
                .child()
                .and_then(|child| child.downcast::<gtk4::Label>().ok())
            {
                label.set_xalign(0.0);
                label.set_wrap(true);
            }
            let ctx_hit = ctx.clone();
            let page_hit = page.downgrade();
            let folder = hit.folder.clone();
            let path = hit.path.clone();
            button.connect_clicked(move |_| {
                open_localhost_preview(&ctx_hit, &page_hit, &folder, &path);
            });
            row.set_child(Some(&button));
            hits.append(&row);
        }
    }
    if let Some(cards) = named_list(page, "localhost-cards") {
        clear_list(&cards);
        if snap.cards.is_empty() {
            let row = gtk4::ListBoxRow::new();
            row.set_selectable(false);
            let dim = gtk4::Label::new(Some("No pending approvals."));
            dim.set_xalign(0.0);
            dim.add_css_class("dim-label");
            row.set_child(Some(&dim));
            cards.append(&row);
        }
        for card in &snap.cards {
            let row = gtk4::ListBoxRow::new();
            row.set_selectable(false);
            let column = gtk4::Box::new(gtk4::Orientation::Vertical, 4);
            let head = gtk4::Label::new(Some(&format!(
                "{} · {}",
                card.request.operation, card.request.path
            )));
            head.set_xalign(0.0);
            head.set_wrap(true);
            column.append(&head);
            if let Some(target) = card.request.target_path.as_deref() {
                let dest = gtk4::Label::new(Some(&format!("→ {target}")));
                dest.set_xalign(0.0);
                dest.add_css_class("dim-label");
                column.append(&dest);
            }
            if !card.request.content.is_empty() {
                let view = gtk4::TextView::new();
                view.set_editable(false);
                view.set_wrap_mode(gtk4::WrapMode::WordChar);
                crate::widget::describe(&view, "Proposed content");
                view.buffer()
                    .set_text(&preview_content(&card.request.content));
                column.append(&view);
            }
            let expiry = gtk4::Label::new(Some(&approval_countdown(card.deadline)));
            expiry.set_xalign(0.0);
            expiry.add_css_class("dim-label");
            column.append(&expiry);
            let actions = gtk4::Box::new(gtk4::Orientation::Horizontal, 8);
            let allow = gtk4::Button::with_label("Allow once");
            allow.add_css_class("muse-cta");
            let deny = gtk4::Button::with_label("Deny");
            if card.deciding {
                allow.set_sensitive(false);
                deny.set_sensitive(false);
            }
            let approval_id = card.request.approval_id.clone();
            let ctx_allow = ctx.clone();
            let page_allow = page.downgrade();
            allow.connect_clicked(move |_| {
                decide_localhost(&ctx_allow, &page_allow, &approval_id, true);
            });
            let approval_id = card.request.approval_id.clone();
            let ctx_deny = ctx.clone();
            let page_deny = page.downgrade();
            deny.connect_clicked(move |_| {
                decide_localhost(&ctx_deny, &page_deny, &approval_id, false);
            });
            actions.append(&allow);
            actions.append(&deny);
            column.append(&actions);
            row.set_child(Some(&column));
            cards.append(&row);
        }
    }
    if let Some(log) = named_list(page, "localhost-log") {
        clear_list(&log);
        for entry in snap.log.iter().rev().take(20) {
            let line = gtk4::Label::new(Some(entry));
            line.set_xalign(0.0);
            line.set_wrap(true);
            line.set_selectable(true);
            line.add_css_class("dim-label");
            log.append(&line);
        }
    }
}

/// One approval press: exactly one decide, then a re-poll and a
/// repaint so the card's fate shows instead of being assumed.
fn decide_localhost(
    ctx: &Ctx,
    page: &gtk4::glib::WeakRef<gtk4::Box>,
    approval_id: &str,
    allow: bool,
) {
    let Some(page) = page.upgrade() else {
        return;
    };
    let Some(chat) = ctx.chat.upgrade() else {
        return;
    };
    if let Err(e) = chat.host().borrow_mut().decide(approval_id, allow) {
        localhost_note(&page, e);
    }
    refresh_localhost(ctx, &page);
}

fn fill(ctx: &Ctx, name: &str) -> bool {
    let Some(page) = ctx.stack.child_by_name(name) else {
        return true;
    };
    let page: gtk4::Box = page.downcast().expect("page box");
    match name {
        "chat" => {
            if let Some(chat) = ctx.chat.upgrade() {
                chat.refresh_panel();
            }
            true
        }
        "threads" => fill_threads(ctx, &page),
        "tasks" => {
            let dispatched = fill_tasks(ctx, &page);
            refresh_local_tasks(&page);
            dispatched
        }
        "library" => fill_library(ctx, &page),
        "upcoming" => fill_upcoming(&page),
        "search" => fill_search_hint(&page),
        "memory" => fill_memory(ctx, &page),
        "activity" => fill_activity(ctx, &page),
        "connectors" => fill_connectors(ctx, &page),
        "calendar" => fill_calendar(ctx, &page),
        "mail" => fill_mail(ctx, &page),
        "contacts" => fill_contacts(ctx, &page),
        "notes" => fill_notes(ctx, &page),
        "ideas" => fill_ideas(ctx, &page),
        "goals" => fill_goals(ctx, &page),
        "feed" => fill_feed(ctx, &page),
        "settings" => fill_settings(ctx, &page),
        "localhost" => refresh_localhost(ctx, &page),
        _ => true,
    }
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

/// Find a named widget anywhere under a page: pages wrap their
/// content in a scrolled window, so targets can sit two or three
/// levels deep. The manual first-level scans that predate the wrap
/// would silently miss.
fn find_widget(root: &gtk4::Widget, name: &str) -> Option<gtk4::Widget> {
    if root.widget_name() == name {
        return Some(root.clone());
    }
    let mut child = root.first_child();
    while let Some(next) = child {
        if let Some(found) = find_widget(&next, name) {
            return Some(found);
        }
        child = next.next_sibling();
    }
    None
}

fn named_list(page: &gtk4::Box, name: &str) -> Option<gtk4::ListBox> {
    find_widget(page.upcast_ref(), name)?
        .downcast::<gtk4::ListBox>()
        .ok()
}

fn clear_list(list: &gtk4::ListBox) {
    while let Some(child) = list.first_child() {
        list.remove(&child);
    }
}

fn named_label(page: &gtk4::Box, name: &str) -> Option<gtk4::Label> {
    find_widget(page.upcast_ref(), name)?
        .downcast::<gtk4::Label>()
        .ok()
}

pub(crate) fn named_button(page: &gtk4::Box, name: &str) -> Option<gtk4::Button> {
    find_widget(page.upcast_ref(), name)?
        .downcast::<gtk4::Button>()
        .ok()
}

/// A check button's label never wraps on its own, and these
/// are sentences: left alone, a single line sets the page's
/// minimum width and pushes the panel off the screen. Walk the
/// subtree and wrap the label like the old client did.
fn wrap_check(check: &gtk4::CheckButton) {
    let mut pending = vec![check.clone().upcast::<gtk4::Widget>()];
    while let Some(widget) = pending.pop() {
        if let Some(text) = widget.downcast_ref::<gtk4::Label>() {
            text.set_wrap(true);
            text.set_wrap_mode(gtk4::pango::WrapMode::WordChar);
            text.set_max_width_chars(80);
        }
        let mut child = widget.first_child();
        while let Some(current) = child {
            pending.push(current.clone());
            child = current.next_sibling();
        }
    }
}

fn named_search_entry(page: &gtk4::Box, name: &str) -> Option<gtk4::SearchEntry> {
    find_widget(page.upcast_ref(), name)?
        .downcast::<gtk4::SearchEntry>()
        .ok()
}

/// The local host page's filename search, in the page's own words: one title
/// for both surfaces, so the card cannot be called two things.
pub(crate) const HOST_SEARCH_HEAD: &str = "Find in your folders";

/// The content search's title, in the page's own words: the lines inside the
/// granted files, not their names.
pub(crate) const HOST_CONTENT_HEAD: &str = "Search inside your files";

fn named_check(page: &gtk4::Box, name: &str) -> Option<gtk4::CheckButton> {
    find_widget(page.upcast_ref(), name)?
        .downcast::<gtk4::CheckButton>()
        .ok()
}

/// One grant row's line: the broker's label, the folder, and the
/// promise the person set at grant time, plus whether writes ride
/// without a card. Capability tokens never render.
fn grant_row_text(label: &str, root: &std::path::Path, writable: bool, policy: bool) -> String {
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

/// An approval card's countdown, recomputed at every repaint so the
/// reader sees a live deadline, never a stale one.
fn approval_countdown(deadline: Instant) -> String {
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

/// Approval content for the card: the exact proposal text the
/// person reviews, capped for the card with the cap named.
/// Wrapping the whole result in one scrollable view would let a
/// megabyte proposal set the row height; the cap keeps the card
/// a card.
fn preview_content(content: &str) -> String {
    const LIMIT: usize = 2000;
    if content.chars().count() <= LIMIT {
        return content.to_owned();
    }
    let shown: String = content.chars().take(LIMIT).collect();
    format!("{shown}\n…(showing the first {LIMIT} characters)")
}

/// One idea row's group: the collection it belongs to, read off the
/// service's category first, then kind, then kicker. `None` means the
/// service named none and the row stands ungrouped.
pub fn idea_group(item: &ListingItem) -> Option<&str> {
    [&item.category, &item.kind, &item.kicker]
        .into_iter()
        .flatten()
        .map(String::as_str)
        .find(|text| !text.is_empty())
}

/// One idea row's second block: the body's first lines joined to a
/// glance, capped at three lines and 240 chars. Pure, so the
/// truncation is unit-tested.
pub fn idea_snippet(body: Option<&str>) -> String {
    const LIMIT: usize = 240;
    let text: String = body
        .unwrap_or("")
        .lines()
        .take(3)
        .map(str::trim)
        .filter(|line| !line.is_empty())
        .collect::<Vec<_>>()
        .join(" ");
    if text.chars().count() <= LIMIT {
        return text;
    }
    format!("{}…", text.chars().take(LIMIT).collect::<String>())
}

/// Held units per idea-laden page: rows carry only their index, so
/// the detail dialog reads the listing (plus cached heroes) from here
/// on selection. Refilled on each visit beside the rows.
struct IdeaStore {
    items: Vec<ListingItem>,
    heroes: Vec<Option<std::path::PathBuf>>,
}

thread_local! {
    static IDEA_STORE: std::cell::RefCell<std::collections::HashMap<String, IdeaStore>> =
        std::cell::RefCell::new(std::collections::HashMap::new());
}

// Fill generation for the feed: each visit takes the next number so
// the behind-the-paint hero pass touches only its own rows.
thread_local! {
    static FEED_GEN: std::cell::Cell<u64> = const { std::cell::Cell::new(0) };
}

// Fill generation for search: each visit takes the next number so
// the behind-the-paint hero pass touches only its own rows.
thread_local! {
    static SEARCH_GEN: std::cell::Cell<u64> = const { std::cell::Cell::new(0) };
}

/// Paint one idea row: icon, bold title, clamped description. The
/// row's name carries its index; a press opens the detail dialog.
fn idea_row(item: &ListingItem, index: usize) -> gtk4::ListBoxRow {
    let row = gtk4::ListBoxRow::new();
    row.set_widget_name(&format!("idea:{index}"));
    let line = gtk4::Box::new(gtk4::Orientation::Horizontal, 10);
    let icon = gtk4::Label::new(Some(item.icon.as_deref().unwrap_or("💡")));
    icon.add_css_class("muse-feed-icon");
    line.append(&icon);
    let words = gtk4::Box::new(gtk4::Orientation::Vertical, 2);
    let title = gtk4::Label::new(None);
    title.set_markup(&format!(
        "<b>{}</b>",
        super::chat::render_markup(&item.title)
            .replace("<br/>", " ")
            .replace("<br>", " ")
    ));
    title.set_wrap(true);
    title.set_xalign(0.0);
    title.set_hexpand(true);
    words.append(&title);
    let snippet = idea_snippet(item.body.as_deref());
    if !snippet.is_empty() {
        let sub = gtk4::Label::new(Some(&snippet));
        sub.set_wrap(true);
        sub.set_xalign(0.0);
        sub.set_lines(3);
        sub.set_ellipsize(gtk4::pango::EllipsizeMode::End);
        sub.add_css_class("dim-label");
        words.append(&sub);
    }
    line.append(&words);
    row.set_child(Some(&line));
    row
}

/// What the reader hears after an idea write: acceptance names what
/// happens next, anything else owns that nothing changed.
pub fn execute_notice(accepted: bool) -> &'static str {
    if accepted {
        "Started — find it under Tasks."
    } else {
        "The service did not start it. Nothing changed."
    }
}

/// What the reader hears after a reaction write: the web answers a
/// reaction inline, never with proof, so the words stay modest.
pub fn react_notice(reaction: &str, accepted: bool) -> String {
    if !accepted {
        return "The service did not record it. Nothing changed.".to_owned();
    }
    if reaction == "👎" {
        "Noted — you will not see this again.".to_owned()
    } else {
        "Noted — more like this.".to_owned()
    }
}

/// Open the idea detail dialog: title, close, full description, the
/// service's own action row — an overflow button and the blue
/// "Let's do it". Writes dispatch on press and report acceptance;
/// rows without a service id explain themselves instead of
/// dispatching nothing.
fn open_idea_dialog(ctx: &Ctx, list: &gtk4::ListBox, row: &gtk4::ListBoxRow) {
    let page = list.widget_name().to_string();
    let page = page.strip_suffix("-list").unwrap_or(&page).to_owned();
    let index: usize = match row
        .widget_name()
        .as_str()
        .strip_prefix("idea:")
        .and_then(|id| id.parse().ok())
    {
        Some(index) => index,
        None => return,
    };
    let held = IDEA_STORE.with(|store| {
        store.borrow().get(&page).map(|data| {
            (
                data.items.get(index).cloned(),
                data.heroes.get(index).and_then(|hero| hero.clone()),
            )
        })
    });
    let Some((Some(item), hero)) = held else {
        return;
    };
    if ctx.chat.upgrade().is_none() {
        return;
    }
    let window = gtk4::Window::new();
    window.set_modal(true);
    window.set_default_size(560, -1);
    window.set_title(Some(&item.title));
    if let Some(root) = list
        .root()
        .and_then(|root| root.downcast::<gtk4::Window>().ok())
    {
        window.set_transient_for(Some(&root));
    }
    let body = gtk4::Box::new(gtk4::Orientation::Vertical, 16);
    body.set_margin_start(24);
    body.set_margin_end(24);
    body.set_margin_top(20);
    body.set_margin_bottom(20);
    let head = gtk4::Box::new(gtk4::Orientation::Horizontal, 12);
    let title = gtk4::Label::new(None);
    title.set_markup(&format!(
        "<b>{}</b>",
        super::chat::render_markup(&item.title)
            .replace("<br/>", " ")
            .replace("<br>", " ")
    ));
    title.set_wrap(true);
    title.set_xalign(0.0);
    title.set_hexpand(true);
    head.append(&title);
    let close = gtk4::Button::with_label("✕");
    close.add_css_class("flat");
    close.set_valign(gtk4::Align::Start);
    head.append(&close);
    body.append(&head);
    let words = gtk4::Label::new(None);
    words.set_markup(&feed_body_markup(item.body.as_deref().unwrap_or("")));
    words.set_wrap(true);
    words.set_xalign(0.0);
    body.append(&words);
    if let Some(hero) = hero.as_deref() {
        let picture = gtk4::Picture::for_filename(hero);
        picture.set_can_shrink(true);
        picture.set_halign(gtk4::Align::Start);
        body.append(&picture);
    }
    let notice = gtk4::Label::new(None);
    notice.set_wrap(true);
    notice.set_xalign(0.0);
    notice.set_visible(false);
    body.append(&notice);
    let actions = gtk4::Box::new(gtk4::Orientation::Horizontal, 12);
    let more = gtk4::Button::with_label("⋯");
    more.add_css_class("circular");
    actions.append(&more);
    let go = gtk4::Button::with_label("✨ Let's do it");
    go.add_css_class("muse-cta");
    go.set_hexpand(true);
    actions.append(&go);
    body.append(&actions);
    let scrolled = gtk4::ScrolledWindow::new();
    scrolled.set_policy(gtk4::PolicyType::Never, gtk4::PolicyType::Automatic);
    scrolled.set_vexpand(true);
    scrolled.set_child(Some(&body));
    window.set_child(Some(&scrolled));
    {
        let window = window.clone();
        let list = list.clone();
        close.connect_clicked(move |_| {
            window.close();
            list.select_row(None::<&gtk4::ListBoxRow>);
        });
    }
    // The overflow menu: the web's three verbs, each a real write.
    let popover = gtk4::Popover::new();
    popover.set_parent(&more);
    let menu = gtk4::Box::new(gtk4::Orientation::Vertical, 4);
    menu.set_margin_start(8);
    menu.set_margin_end(8);
    menu.set_margin_top(8);
    menu.set_margin_bottom(8);
    let like = gtk4::Button::with_label("👍 More like this");
    like.add_css_class("flat");
    let dislike = gtk4::Button::with_label("👎 Not interested");
    dislike.add_css_class("flat");
    dislike.add_css_class("muse-danger");
    menu.append(&like);
    menu.append(&dislike);
    popover.set_child(Some(&menu));
    {
        let popover = popover.clone();
        more.connect_clicked(move |_| {
            popover.popup();
        });
    }
    // One press, one write: the id is the service's own, carried on
    // the row's unit. No id, no dispatch — a press with nothing to
    // send would be the lie this codebase avoids.
    let item_id = item.id.clone();
    let unit_id = item.id.clone();
    {
        let go_inner = go.clone();
        let notice_inner = notice.clone();
        let window_inner = window.clone();
        let ctx_inner = ctx.clone();
        let page_inner = page.clone();
        go.connect_clicked(move |_| {
            let go = go_inner.clone();
            let notice = notice_inner.clone();
            let window = window_inner.clone();
            let ctx = ctx_inner.clone();
            let page = page_inner.clone();
            let Some(id) = item_id.clone() else {
                notice.set_text("This unit carries no service id, so there is nothing to start.");
                notice.set_visible(true);
                return;
            };
            go.set_sensitive(false);
            go.set_label("Starting…");
            let Some(chat) = ctx.chat.upgrade() else {
                return;
            };
            let Some(client) = chat.client_handle() else {
                notice.set_text("Link your account first.");
                notice.set_visible(true);
                go.set_sensitive(true);
                go.set_label("✨ Let's do it");
                return;
            };
            super::app::dispatch(
                &chat,
                move || client.idea_execute(&id),
                move |chat, answer| {
                    let accepted = answer.as_ref().map(|ok| ok.accepted).unwrap_or(false);
                    notice.set_text(execute_notice(accepted));
                    notice.set_visible(true);
                    if accepted {
                        window.close();
                        show(&ctx, &page);
                    } else {
                        go.set_sensitive(true);
                        go.set_label("✨ Let's do it");
                    }
                    let _ = chat;
                },
            );
        });
    }
    // The overflow menu: the web's own verbs. "More like this"
    // records an engagement, "Not interested" records feedback
    // (which dismisses the card) — each a single live-probed
    // write. Proof is the next visit, never the answer alone.
    for (button, glyph) in [(like, "👍"), (dislike, "👎")] {
        let notice_held = notice.clone();
        let popover_held = popover.clone();
        let ctx_held = ctx.clone();
        let page_held = page.clone();
        let window_held = window.clone();
        let unit_held = unit_id.clone();
        button.connect_clicked(move |_| {
            let notice = notice_held.clone();
            let popover = popover_held.clone();
            let ctx = ctx_held.clone();
            let page = page_held.clone();
            let window = window_held.clone();
            let unit = unit_held.clone();
            popover.popdown();
            let Some(id) = unit.clone() else {
                notice.set_text("This unit carries no service id, so there is nothing to record.");
                notice.set_visible(true);
                return;
            };
            let Some(chat) = ctx.chat.upgrade() else {
                return;
            };
            let Some(client) = chat.client_handle() else {
                notice.set_text("Link your account first.");
                notice.set_visible(true);
                return;
            };
            let negative = glyph == "👎";
            super::app::dispatch(
                &chat,
                {
                    let client = client.clone();
                    let id = id.clone();
                    move || {
                        if negative {
                            client.idea_feedback(&id).map(|answer| answer.accepted)
                        } else {
                            client.idea_engagement(&id).map(|answer| answer.accepted)
                        }
                    }
                },
                move |chat, answer| {
                    let accepted = answer.as_ref().map(|ok| *ok).unwrap_or(false);
                    notice.set_text(&react_notice(glyph, accepted));
                    notice.set_visible(true);
                    if accepted && negative {
                        window.close();
                        show(&ctx, &page);
                    }
                    let _ = chat;
                },
            );
        });
    }
    // The dialog's lower sections read live: "What's included" and
    // "How it works" ride the detail route, not the listing, so
    // they fill in after the dialog presents. A failed read owns
    // that plainly instead of leaving a hole.
    if let (Some(chat), Some(id)) = (ctx.chat.upgrade(), item.id.clone())
        && let Some(client) = chat.client_handle()
    {
        let body_for_done = body.clone();
        super::app::dispatch(
            &chat,
            {
                let client = client.clone();
                move || client.idea_detail(&id)
            },
            move |chat, answer| {
                match answer {
                    Ok(detail) => {
                        if !detail.items.is_empty() {
                            let header = gtk4::Label::new(Some("What's included"));
                            header.set_xalign(0.0);
                            header.add_css_class("muse-section");
                            body_for_done.append(&header);
                            for included in &detail.items {
                                let name = included.title.clone().unwrap_or_default();
                                if !name.trim().is_empty() {
                                    let line = gtk4::Label::new(None);
                                    line.set_markup(&format!(
                                        "<b>{}</b>",
                                        super::chat::render_markup(&name)
                                            .replace("<br/>", " ")
                                            .replace("<br>", " ")
                                    ));
                                    line.set_wrap(true);
                                    line.set_xalign(0.0);
                                    body_for_done.append(&line);
                                }
                                if let Some(summary) = included.summary.clone()
                                    && !summary.trim().is_empty()
                                {
                                    let sub = gtk4::Label::new(Some(&summary));
                                    sub.set_wrap(true);
                                    sub.set_xalign(0.0);
                                    sub.add_css_class("dim-label");
                                    body_for_done.append(&sub);
                                }
                            }
                        }
                        if let Some(how) = detail.content.build_summary.clone()
                            && !how.trim().is_empty()
                        {
                            let header = gtk4::Label::new(Some("How it works"));
                            header.set_xalign(0.0);
                            header.add_css_class("muse-section");
                            body_for_done.append(&header);
                            let words = gtk4::Label::new(None);
                            words.set_markup(&super::chat::render_markup(&how));
                            words.set_wrap(true);
                            words.set_xalign(0.0);
                            body_for_done.append(&words);
                        }
                    }
                    Err(_) => {
                        body_for_done.append(&card_note("Details did not load."));
                    }
                }
                let _ = chat;
            },
        );
    }
    window.present();
}

/// Open one goal's detail dialog: the row's own id travels from the
/// listing, so a press with nothing to read never dispatches.
fn open_goal_dialog(ctx: &Ctx, list: &gtk4::ListBox, row: &gtk4::ListBoxRow) {
    let index: usize = match row
        .widget_name()
        .as_str()
        .strip_prefix("goal:")
        .and_then(|id| id.parse().ok())
    {
        Some(index) => index,
        None => return,
    };
    // The store key follows the list: the Tracking section keeps
    // its own rows beside the main listing's.
    let page = list.widget_name().to_string();
    let page = page.strip_suffix("-list").unwrap_or(&page).to_owned();
    let held = IDEA_STORE.with(|store| {
        store
            .borrow()
            .get(&page)
            .and_then(|data| data.items.get(index).cloned())
    });
    let Some(item) = held else {
        return;
    };
    let Some(goal_id) = item.id.clone() else {
        return;
    };
    open_goal_detail(ctx, list, goal_id);
}

/// Read one goal and present its detail: status, description,
/// updates and links. The parent button re-enters here with the
/// parent's own id: one user press, one read.
fn open_goal_detail(ctx: &Ctx, list: &gtk4::ListBox, goal_id: String) {
    let Some(chat) = ctx.chat.upgrade() else {
        return;
    };
    let Some(client) = chat.client_handle() else {
        return;
    };
    let ctx_owned = ctx.clone();
    let list_owned = list.clone();
    super::app::dispatch(
        &chat,
        {
            let client = client.clone();
            move || client.goal_get(&goal_id)
        },
        move |chat, answer| {
            let Ok(detail) = answer else {
                return;
            };
            let goal = &detail.goal;
            let title = goal.title.clone().unwrap_or_default();
            let window = gtk4::Window::new();
            window.set_modal(true);
            window.set_default_size(560, -1);
            window.set_title(Some(if title.is_empty() {
                "Goal"
            } else {
                title.as_str()
            }));
            if let Some(root) = list_owned
                .root()
                .and_then(|root| root.downcast::<gtk4::Window>().ok())
            {
                window.set_transient_for(Some(&root));
            }
            let body = gtk4::Box::new(gtk4::Orientation::Vertical, 12);
            body.set_margin_start(24);
            body.set_margin_end(24);
            body.set_margin_top(20);
            body.set_margin_bottom(20);
            let head = gtk4::Box::new(gtk4::Orientation::Horizontal, 12);
            let heading = gtk4::Label::new(None);
            heading.set_markup(&format!(
                "<b>{}</b>",
                super::chat::render_markup(&title)
                    .replace("<br/>", " ")
                    .replace("<br>", " ")
            ));
            heading.set_wrap(true);
            heading.set_xalign(0.0);
            heading.set_hexpand(true);
            head.append(&heading);
            let close = gtk4::Button::with_label("✕");
            close.add_css_class("flat");
            close.set_valign(gtk4::Align::Start);
            head.append(&close);
            body.append(&head);
            let status = goal.status.clone().unwrap_or_else(|| "unknown".to_owned());
            let momentum = goal.momentum_status.clone().unwrap_or_default();
            let state = if momentum.trim().is_empty() {
                format!("Status: {status}")
            } else {
                format!("Status: {status} · {momentum}")
            };
            let state_label = gtk4::Label::new(Some(&state));
            state_label.set_xalign(0.0);
            state_label.add_css_class("dim-label");
            body.append(&state_label);
            let words = goal
                .description
                .clone()
                .or_else(|| goal.summary.clone())
                .unwrap_or_default();
            if !words.trim().is_empty() {
                let description = gtk4::Label::new(None);
                description.set_markup(&super::chat::render_markup(&words));
                description.set_wrap(true);
                description.set_xalign(0.0);
                body.append(&description);
            }
            if let Some(parent) = goal.parent_goal_id.clone() {
                let parent_row = gtk4::Box::new(gtk4::Orientation::Horizontal, 8);
                let note = gtk4::Label::new(Some("Part of a larger goal."));
                note.set_xalign(0.0);
                note.add_css_class("dim-label");
                note.set_hexpand(true);
                parent_row.append(&note);
                let open = gtk4::Button::with_label("Open parent");
                open.add_css_class("flat");
                parent_row.append(&open);
                body.append(&parent_row);
                let ctx_for_parent = ctx_owned.clone();
                let list_for_parent = list_owned.clone();
                {
                    let window = window.clone();
                    open.connect_clicked(move |_| {
                        window.close();
                        open_goal_detail(&ctx_for_parent, &list_for_parent, parent.clone());
                    });
                }
            }
            if !detail.updates.is_empty() {
                let header = gtk4::Label::new(Some(&format!("Updates ({})", detail.updates.len())));
                header.set_xalign(0.0);
                header.add_css_class("muse-section");
                body.append(&header);
                for update in detail.updates.iter().take(10) {
                    let entry = gtk4::Box::new(gtk4::Orientation::Vertical, 2);
                    let date = update
                        .effective_at
                        .as_deref()
                        .map(|stamp| stamp.chars().take(10).collect::<String>())
                        .unwrap_or_default();
                    let headline = match (update.title.clone().unwrap_or_default(), date) {
                        (text, day) if !text.is_empty() && !day.is_empty() => {
                            format!("{text} — {day}")
                        }
                        (text, _) if !text.is_empty() => text,
                        (_, day) => day,
                    };
                    if !headline.is_empty() {
                        let name = gtk4::Label::new(None);
                        name.set_markup(&format!(
                            "<b>{}</b>",
                            super::chat::render_markup(&headline)
                                .replace("<br/>", " ")
                                .replace("<br>", " ")
                        ));
                        name.set_wrap(true);
                        name.set_xalign(0.0);
                        entry.append(&name);
                    }
                    let snippet =
                        idea_snippet(update.summary.as_deref().or(update.description.as_deref()));
                    if !snippet.is_empty() {
                        let sub = gtk4::Label::new(Some(&snippet));
                        sub.set_wrap(true);
                        sub.set_xalign(0.0);
                        sub.add_css_class("dim-label");
                        entry.append(&sub);
                    }
                    body.append(&entry);
                }
                if detail.updates.len() > 10 {
                    let more = gtk4::Label::new(Some(&format!(
                        "…and {} more.",
                        detail.updates.len() - 10
                    )));
                    more.set_xalign(0.0);
                    more.add_css_class("dim-label");
                    body.append(&more);
                }
            }
            if !detail.associations.is_empty() {
                let header = gtk4::Label::new(Some("Linked"));
                header.set_xalign(0.0);
                header.add_css_class("muse-section");
                body.append(&header);
                for link in &detail.associations {
                    let line = match (
                        link.association_type.clone().unwrap_or_default(),
                        link.title.clone().unwrap_or_default(),
                    ) {
                        (kind, text) if !kind.is_empty() && !text.is_empty() => {
                            format!("{kind} task: {text}")
                        }
                        (kind, _) if !kind.is_empty() => kind,
                        (_, text) => text,
                    };
                    if line.is_empty() {
                        continue;
                    }
                    let row = gtk4::Label::new(Some(&line));
                    row.set_wrap(true);
                    row.set_xalign(0.0);
                    body.append(&row);
                }
            }
            let scrolled = gtk4::ScrolledWindow::new();
            scrolled.set_policy(gtk4::PolicyType::Never, gtk4::PolicyType::Automatic);
            scrolled.set_vexpand(true);
            scrolled.set_child(Some(&body));
            window.set_child(Some(&scrolled));
            {
                let window = window.clone();
                let list = list_owned.clone();
                close.connect_clicked(move |_| {
                    window.close();
                    list.select_row(None::<&gtk4::ListBoxRow>);
                });
            }
            window.present();
            let _ = chat;
        },
    );
}

/// Said once above the schedule rows, so a reader learns what the press does
/// before making it: the service starts the schedule, and the history beneath
/// is what confirms it did.
const RUN_NOW_HINT: &str =
    "Run now asks the service to start that schedule once; the history below is what confirms it.";

/// Fill the tasks page: schedules with a Run now press each, plus the run
/// history. A press asks the service to start that schedule once; acceptance
/// is not a run, so the page reads the listing again and the runs it paints
/// are the proof one started.
/// Paint Upcoming from the state the panel holds: the next run the last Tasks
/// read named and the approvals the last approvals read painted. No wire read
/// of its own, so opening the page cannot queue behind a listing -- and a
/// listing nobody has read says so instead of claiming an idle account.
fn fill_upcoming(page: &gtk4::Box) -> bool {
    let held = tasks_snapshot();
    let approvals = approvals_view();
    if let Some(list) = named_list(page, "upcoming-next-run") {
        clear_list(&list);
        match (held.loaded, &held.next_run) {
            (true, Some(run)) => {
                list.append(&detail_row(&run.title, Some(&run.when)));
            }
            (true, None) => list.append(&detail_row("No run scheduled.", None)),
            (false, _) => list.append(&detail_row(
                "The schedule listing has not been read yet.",
                None,
            )),
        }
    }
    let Some(list) = named_list(page, "upcoming-approvals") else {
        return true;
    };
    clear_list(&list);
    if !approvals.loaded {
        // The panel's own link-first sentence, not a quieter copy of "none".
        list.append(&detail_row(
            approvals
                .note
                .as_deref()
                .unwrap_or("The approvals have not been read yet."),
            None,
        ));
    } else if approvals.cards.is_empty() {
        list.append(&detail_row("No pending approvals.", None));
    } else {
        for card in &approvals.cards {
            let row = detail_row(&card.headline, Some(&card.summary));
            row.set_activatable(true);
            row.set_tooltip_text(Some("Open in Chat"));
            list.append(&row);
        }
    }
    true
}

/// One row of Upcoming: a headline and, when there is one, the panel's dim
/// detail under it. Both lists read this one shape, and a row that is only a
/// sentence (not read yet, nothing waiting) is dim throughout.
fn detail_row(headline: &str, detail: Option<&str>) -> gtk4::ListBoxRow {
    let row = gtk4::ListBoxRow::new();
    row.set_selectable(false);
    let line = gtk4::Box::new(gtk4::Orientation::Vertical, 2);
    let head = gtk4::Label::new(Some(headline));
    head.set_halign(gtk4::Align::Start);
    head.set_wrap(true);
    if detail.is_none() {
        head.add_css_class("dim-label");
    }
    line.append(&head);
    if let Some(detail) = detail {
        let text = gtk4::Label::new(Some(detail));
        text.add_css_class("dim-label");
        text.set_halign(gtk4::Align::Start);
        text.set_wrap(true);
        line.append(&text);
    }
    row.set_child(Some(&line));
    row
}

fn fill_tasks(ctx: &Ctx, page: &gtk4::Box) -> bool {
    let Some(schedules) = named_list(page, "tasks-schedules") else {
        return true;
    };
    let Some(runs) = named_list(page, "tasks-runs") else {
        return true;
    };
    let Some(chat) = ctx.chat.upgrade() else {
        return true;
    };
    let ticket = match chat.page_begin(Op::Tasks) {
        Some(ticket) => ticket,
        None => return false,
    };
    let Some(client) = chat.client_handle() else {
        chat.page_accept(&ticket);
        return false;
    };
    let chat_strong = chat.clone();
    // Held by value for the answer closure: the web view's entry point waits
    // on a read, and the cache is the rows the paint just showed. The pages
    // context rides along too, so the answer can refill Upcoming if it is the
    // page on screen when the read lands.
    let page_owned = page.clone();
    let pages = ctx.clone();
    dispatch(
        &chat,
        move || client.tasks(),
        move |chat, answer| {
            if !chat.page_accept(&ticket) {
                return;
            }
            let snapshot = match answer {
                Ok(snapshot) => snapshot,
                Err(error) => {
                    // A failed read is kept beside the rows already shown,
                    // so the web view can report it instead of showing an
                    // empty Tasks page.
                    TASK_STORE.with(|store| {
                        store.borrow_mut().error = Some(error.to_string());
                    });
                    return;
                }
            };
            clear_list(&schedules);
            for schedule in &snapshot.schedules {
                let row = gtk4::ListBoxRow::new();
                let line = gtk4::Box::new(gtk4::Orientation::Horizontal, 8);
                let label = gtk4::Label::new(Some(&schedule_label(schedule)));
                label.set_hexpand(true);
                label.set_xalign(0.0);
                // Bounded like the run rows: a single-line label's minimum
                // width is its whole text, which can widen the window.
                label.set_wrap(true);
                label.set_wrap_mode(gtk4::pango::WrapMode::WordChar);
                label.set_ellipsize(gtk4::pango::EllipsizeMode::End);
                label.set_lines(2);
                line.append(&label);
                let run = gtk4::Button::with_label("Run now");
                {
                    let weak_chat = Rc::downgrade(&chat_strong);
                    let job = schedule.id.clone();
                    let pages_for_run = pages.clone();
                    let button = run.clone();
                    let line_for_run = line.clone();
                    run.connect_clicked(move |_| {
                        let Some(chat) = weak_chat.upgrade() else {
                            return;
                        };
                        let Some(client) = chat.client_handle() else {
                            line_for_run.append(&card_note("Link your account first."));
                            return;
                        };
                        let job = job.clone();
                        let pages_for_done = pages_for_run.clone();
                        let button_for_done = button.clone();
                        let line_for_done = line_for_run.clone();
                        button.set_sensitive(false);
                        dispatch(
                            &chat,
                            move || client.tasks_run(&job),
                            move |chat, answer| {
                                button_for_done.set_sensitive(true);
                                match answer {
                                    // Acceptance is the service's word, not the
                                    // run: the page is read again and the runs
                                    // it paints are the proof one started.
                                    Ok(ok) if ok.accepted => show(&pages_for_done, "tasks"),
                                    Ok(_) => line_for_done
                                        .append(&card_note("The service did not start it.")),
                                    Err(failure) => {
                                        line_for_done.append(&card_note(&failure.to_string()))
                                    }
                                }
                                let _ = chat;
                            },
                        );
                    });
                }
                line.append(&run);
                // Deleting a schedule is the app's own two-press rule, the
                // same one the concrete conversation rows carry: the first
                // press arms this row and writes nothing, the second sends
                // the one `tasks.delete` and the page reads the listing again.
                let delete = gtk4::Button::with_label("Delete");
                delete.add_css_class("flat");
                delete.add_css_class("muse-danger");
                {
                    let weak_chat = Rc::downgrade(&chat_strong);
                    let job = schedule.id.clone();
                    let pages_for_delete = pages.clone();
                    let button = delete.clone();
                    delete.connect_clicked(move |_| {
                        if !crate::pages::task_delete_press(&job) {
                            button.set_label("Confirm delete");
                            return;
                        }
                        button.set_label("Delete");
                        let Some(chat) = weak_chat.upgrade() else {
                            return;
                        };
                        let Some(client) = chat.client_handle() else {
                            return;
                        };
                        let job = job.clone();
                        let pages_for_done = pages_for_delete.clone();
                        dispatch(
                            &chat,
                            move || client.delete_task(&job),
                            move |chat, answer| {
                                let accepted = matches!(answer, Ok(ref ok) if ok.accepted);
                                if accepted {
                                    // The Tasks page rebuilt is its own read of
                                    // the service, which is the proof the row
                                    // is gone rather than the answer's word.
                                    show(&pages_for_done, "tasks");
                                }
                                let _ = chat;
                            },
                        );
                    });
                }
                line.append(&delete);
                row.set_child(Some(&line));
                schedules.append(&row);
            }
            clear_list(&runs);
            for run in &snapshot.runs {
                // A run's summary can be a paragraph. An unwrapped label takes
                // its whole text as its minimum width, and the window grows
                // with it -- past the screen on this account -- so the row is
                // clamped to two wrapped lines.
                let label = gtk4::Label::new(Some(&run_label(run)));
                label.set_hexpand(true);
                label.set_xalign(0.0);
                label.set_wrap(true);
                label.set_wrap_mode(gtk4::pango::WrapMode::WordChar);
                label.set_ellipsize(gtk4::pango::EllipsizeMode::End);
                label.set_lines(2);
                runs.append(&label);
            }
            // The web view opens on exactly these rows; the local reminders
            // are re-read from their store when a page or a reply asks.
            tasks_cache(held_tasks_from(&snapshot));
            // Upcoming names this read's run: an open Upcoming re-asks its held
            // state instead of keeping the sentence from before the read.
            crate::webui::upcoming_changed();
            refresh_upcoming(&pages);
            if let Some(button) = find_widget(page_owned.upcast_ref(), "tasks-web")
                .and_then(|widget| widget.downcast::<gtk4::Button>().ok())
            {
                button.set_sensitive(crate::webui::available());
            }
        },
    );
    true
}

/// One local reminder row: title, the due words the schedule
/// rows use, status, and whether the runner already notified.
/// Pure over an explicit now so the wording stays unit-tested.
fn reminder_row_text(task: &muse_tasks::Task, now_unix_secs: u64) -> String {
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

/// Re-read the local reminder store and repaint its list. Local
/// only: the store lock serializes against the runner, so no page
/// ticket is needed and nothing touches the service.
/// Refill Upcoming when it is the page on screen: a Tasks read that just
/// landed moved the run it names, and the page paints only held state.
fn refresh_upcoming(ctx: &Ctx) {
    if ctx.stack.visible_child_name().as_deref() != Some("upcoming") {
        return;
    }
    if let Some(page) = ctx.stack.child_by_name("upcoming")
        && let Ok(page) = page.downcast::<gtk4::Box>()
    {
        fill_upcoming(&page);
    }
}

fn refresh_local_tasks(page: &gtk4::Box) -> bool {
    let Some(list) = named_list(page, "tasks-local") else {
        return true;
    };
    clear_list(&list);
    let Some(dir) = muse_tasks::default_store_dir() else {
        list.append(&dim_row("Local reminders need a home directory."));
        return true;
    };
    let store = match muse_tasks::TaskStore::open(&dir) {
        Ok(store) => store,
        Err(_) => {
            list.append(&dim_row("Local reminders unavailable."));
            return true;
        }
    };
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);
    let mut tasks = store.list();
    tasks.sort_by_key(|task| task.due_unix_secs);
    if tasks.is_empty() {
        list.append(&dim_row("No local reminders."));
    }
    for task in &tasks {
        let row = gtk4::ListBoxRow::new();
        row.set_selectable(false);
        let line = gtk4::Box::new(gtk4::Orientation::Horizontal, 8);
        let words = gtk4::Label::new(Some(&reminder_row_text(task, now)));
        words.set_hexpand(true);
        words.set_xalign(0.0);
        words.set_wrap(true);
        line.append(&words);
        // Cancellation is permanent and has no undo, so the first
        // press only arms; the second press cancels for good.
        let cancel = gtk4::Button::with_label("Cancel");
        cancel.add_css_class("muse-danger");
        let armed = cancel.clone();
        let id = task.id;
        let page_weak = page.downgrade();
        cancel.connect_clicked(move |_| {
            if armed.label().as_deref() != Some("Confirm cancel") {
                armed.set_label("Confirm cancel");
                return;
            }
            armed.set_label("Cancel");
            let Some(page) = page_weak.upgrade() else {
                return;
            };
            if let Some(dir) = muse_tasks::default_store_dir()
                && let Ok(mut store) = muse_tasks::TaskStore::open(&dir)
            {
                let _ = store.cancel(id);
            }
            refresh_local_tasks(&page);
        });
        line.append(&cancel);
        row.set_child(Some(&line));
        list.append(&row);
    }
    true
}

fn dim_row(text: &str) -> gtk4::ListBoxRow {
    let row = gtk4::ListBoxRow::new();
    row.set_selectable(false);
    let dim = gtk4::Label::new(Some(text));
    dim.set_xalign(0.0);
    dim.add_css_class("dim-label");
    row.set_child(Some(&dim));
    row
}

/// The new-reminder dialog: title, optional details, and minutes
/// from now. A spin button instead of a date picker: no date
/// parsing to get wrong, and the bounds are the widget's own.
fn show_reminder_dialog(page: &gtk4::Box) {
    let window = gtk4::Window::new();
    window.set_modal(true);
    window.set_default_size(480, -1);
    window.set_title(Some("New reminder"));
    if let Some(root) = page
        .root()
        .and_then(|root| root.downcast::<gtk4::Window>().ok())
    {
        window.set_transient_for(Some(&root));
    }
    let body = gtk4::Box::new(gtk4::Orientation::Vertical, 12);
    body.set_margin_start(24);
    body.set_margin_end(24);
    body.set_margin_top(20);
    body.set_margin_bottom(20);
    let title = gtk4::Entry::new();
    title.set_placeholder_text(Some("Title (1–200 characters)"));
    crate::widget::describe(&title, "Title");
    body.append(&title);
    let details = gtk4::Entry::new();
    details.set_placeholder_text(Some("Details, optional"));
    crate::widget::describe(&details, "Details");
    body.append(&details);
    let when_row = gtk4::Box::new(gtk4::Orientation::Horizontal, 8);
    let when_label = gtk4::Label::new(Some("In minutes:"));
    when_row.append(&when_label);
    let minutes = gtk4::SpinButton::with_range(1.0, 525600.0, 1.0);
    minutes.set_value(60.0);
    crate::widget::describe(&minutes, "Minutes from now");
    when_row.append(&minutes);
    body.append(&when_row);
    let note = gtk4::Label::new(None);
    note.set_wrap(true);
    note.set_xalign(0.0);
    note.add_css_class("dim-label");
    body.append(&note);
    let actions = gtk4::Box::new(gtk4::Orientation::Horizontal, 8);
    let create = gtk4::Button::with_label("Create");
    create.add_css_class("muse-cta");
    let cancel = gtk4::Button::with_label("Cancel");
    actions.append(&create);
    actions.append(&cancel);
    body.append(&actions);
    window.set_child(Some(&body));
    {
        let window = window.clone();
        cancel.connect_clicked(move |_| {
            window.close();
        });
    }
    {
        let window = window.clone();
        let page_weak = page.downgrade();
        create.connect_clicked(move |_| {
            let title_text = title.text().to_string();
            let body_text = details.text().to_string();
            let due = SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .map(|d| d.as_secs())
                .unwrap_or(0)
                .saturating_add((minutes.value() as u64).saturating_mul(60));
            let created = match muse_tasks::default_store_dir() {
                Some(dir) => match muse_tasks::TaskStore::open(&dir) {
                    Ok(mut store) => {
                        let body = (!body_text.is_empty()).then_some(body_text.as_str());
                        store.create(&title_text, body.unwrap_or(""), due)
                    }
                    Err(_) => Err(muse_tasks::TaskError::Io("store unavailable")),
                },
                None => Err(muse_tasks::TaskError::Io("no home directory")),
            };
            match created {
                Ok(_) => {
                    window.close();
                    if let Some(page) = page_weak.upgrade() {
                        refresh_local_tasks(&page);
                    }
                }
                Err(e) => {
                    note.set_text(&format!("{e}"));
                }
            }
        });
    }
    window.present();
}

/// Start exactly one run of a schedule: the ticket makes a double
/// press wait, and the refill proves what actually started.
/// Fill the library page: the artifact listing, pinned first.
/// Tabs the library offers: All, Spaces when any space row rides
/// along, then each file kind in visit order. Buttons exist only for
/// data in hand, never for imagined kinds.
pub fn library_tabs(artifacts: &[ArtifactSummary]) -> Vec<String> {
    let mut tabs = vec!["All".to_owned()];
    if artifacts
        .iter()
        .any(|artifact| artifact.target_kind.as_deref() == Some("space"))
    {
        tabs.push("Spaces".to_owned());
    }
    for artifact in artifacts {
        if artifact.target_kind.as_deref() == Some("space") {
            continue;
        }
        if let Some(kind) = artifact.kind.as_deref().filter(|kind| !kind.is_empty())
            && !tabs.contains(&kind.to_owned())
        {
            tabs.push(kind.to_owned());
        }
    }
    tabs
}

/// Whether a library row survives the active tab and Quick Open query.
pub fn library_visible(artifact: &ArtifactSummary, tab: &str, query: &str) -> bool {
    let tab_ok = match tab {
        "All" => true,
        "Spaces" => artifact.target_kind.as_deref() == Some("space"),
        kind => {
            artifact.target_kind.as_deref() != Some("space")
                && artifact.kind.as_deref() == Some(kind)
        }
    };
    tab_ok
        && (query.is_empty()
            || artifact
                .title
                .to_lowercase()
                .contains(&query.to_lowercase()))
}

/// The quiet meta line under a file row: kind and activity, skipping
/// whatever the service did not send.
pub fn artifact_meta(artifact: &ArtifactSummary, now: i64) -> String {
    let mut parts = Vec::new();
    if let Some(kind) = artifact.kind.as_deref().filter(|kind| !kind.is_empty()) {
        parts.push(kind.to_owned());
    }
    let when = relative_time_ms(artifact.updated_at_ms, now);
    if !when.is_empty() {
        parts.push(when);
    }
    parts.join(" · ")
}

/// The active library tab: the button wearing the filter class, All
/// when none does. Read from the buttons, never from side state.
fn active_tab(tabs: &gtk4::Box) -> String {
    let mut child = tabs.first_child();
    while let Some(next) = child {
        if let Ok(button) = next.clone().downcast::<gtk4::Button>()
            && button.has_css_class("muse-filter-active")
        {
            return button
                .label()
                .map(|label| label.to_string())
                .unwrap_or_default();
        }
        child = next.next_sibling();
    }
    "All".to_owned()
}

// Hold the last good artifacts beside the list: tabs and Quick Open
// repaint from here, so filtering never re-reads the wire.
thread_local! {
    static ART_STORE: std::cell::RefCell<Vec<ArtifactSummary>> =
        const { std::cell::RefCell::new(Vec::new()) };
    /// The service's own total for the listing, not this page's length:
    /// the web view must say "50 of 76", never "50 items".
    static ART_TOTAL: std::cell::Cell<u64> = const { std::cell::Cell::new(0) };
    /// The space whose unshare press is armed, by the handle the listing
    /// gave. At most one row is ever armed, and a paint of the listing
    /// clears it, so a repaint cannot leave a live confirm behind.
    static UNSHARE_ARMED: std::cell::RefCell<Option<String>> =
        const { std::cell::RefCell::new(None) };
    /// The space whose delete press is armed. Its own arm, on the same rule:
    /// deleting and unsharing are two different writes and neither may
    /// confirm the other.
    static SPACE_DELETE_ARMED: std::cell::RefCell<Option<String>> =
        const { std::cell::RefCell::new(None) };
    /// The *saved* space whose delete press is armed. A saved space
    /// is a different row class with its own route, so it gets its
    /// own arm: a press on one class never confirms the other.
    static SAVED_DELETE_ARMED: std::cell::RefCell<Option<String>> =
        const { std::cell::RefCell::new(None) };
    /// The conversation whose delete press is armed. A conversation goes for
    /// good -- the service keeps no Trash for one -- so it gets its own arm,
    /// spent only by a second press on the same row.
    static THREAD_DELETE_ARMED: std::cell::RefCell<Option<String>> =
        const { std::cell::RefCell::new(None) };
    /// The schedule whose delete press is armed. A schedule goes for good, so
    /// it gets the same two-press rule the conversation rows have, in its own
    /// arm: a conversation's delete press never spends a schedule's.
    static TASK_DELETE_ARMED: std::cell::RefCell<Option<String>> =
        const { std::cell::RefCell::new(None) };
    /// Whether a listing has been read into the store above. The shell can be
    /// the only surface, and there no native paint fills it, so a page has to
    /// tell "nothing has been read" from "the account is empty" -- the split
    /// `loaded` makes on the other pages.
    static LIBRARY_LOADED: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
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
    static SPACE_WRITES: std::cell::RefCell<Vec<SpaceWrite>> =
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
    static SPACE_READS: std::cell::RefCell<Vec<SpaceRead>> =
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

/// Read one space's content review, once. A read: no arm, and the answer's
/// own counts and flags are what the row shows.
fn connect_space_share_review(
    button: &gtk4::Button,
    ctx: &Ctx,
    line: &gtk4::Box,
    artifact: &ArtifactSummary,
) {
    let ctx = ctx.clone();
    let line_inner = line.clone();
    let slug = artifact.slug.clone();
    button.connect_clicked(move |_| {
        let Some(slug) = slug.clone() else {
            line_inner.append(&card_note("This space carries no handle."));
            return;
        };
        let Some(chat) = ctx.chat.upgrade() else {
            return;
        };
        record_space_read(SpaceRead::ShareReview { slug: slug.clone() });
        let Some(client) = chat.client_handle() else {
            line_inner.append(&card_note("Link your account first."));
            return;
        };
        let line_for_done = line_inner.clone();
        super::app::dispatch(
            &chat,
            move || client.space_share_review(&slug),
            move |_chat, answer| match answer {
                Ok(review) => {
                    line_for_done.append(&card_note(&space_share_review_text(&review)));
                }
                Err(error) => {
                    line_for_done.append(&card_note(&format!("Share review failed: {error}")));
                }
            },
        );
    });
}

/// Repair one space's published share, once. A repair, not a delete: one
/// press, one path-only POST, and the listing read again on acceptance.
fn connect_space_share_fix(
    button: &gtk4::Button,
    ctx: &Ctx,
    line: &gtk4::Box,
    artifact: &ArtifactSummary,
) {
    let ctx = ctx.clone();
    let line_inner = line.clone();
    let slug = artifact.slug.clone();
    button.connect_clicked(move |_| {
        let Some(slug) = slug.clone() else {
            line_inner.append(&card_note("This space carries no handle."));
            return;
        };
        let Some(chat) = ctx.chat.upgrade() else {
            return;
        };
        record_space_write(SpaceWrite::FixShare { slug: slug.clone() });
        let Some(client) = chat.client_handle() else {
            line_inner.append(&card_note("Link your account first."));
            return;
        };
        let line_for_done = line_inner.clone();
        let ctx_for_done = ctx.clone();
        super::app::dispatch(
            &chat,
            move || client.space_share_fix(&slug),
            move |chat, answer| {
                let accepted = answer.as_ref().map(|ok| ok.accepted).unwrap_or(false);
                if accepted {
                    show(&ctx_for_done, "library");
                } else {
                    line_for_done.append(&card_note(
                        "The service did not repair the share. Nothing changed.",
                    ));
                }
                let _ = chat;
            },
        );
    });
}

/// Render one space's runtime page into the same preview window the HTML
/// export and the web page's Open use, read-only.
fn connect_space_cvm_render(
    button: &gtk4::Button,
    ctx: &Ctx,
    line: &gtk4::Box,
    artifact: &ArtifactSummary,
) {
    let ctx = ctx.clone();
    let line_inner = line.clone();
    let slug = artifact.slug.clone();
    let name = artifact.title.clone();
    button.connect_clicked(move |_| {
        let Some(slug) = slug.clone() else {
            line_inner.append(&card_note("This space carries no handle."));
            return;
        };
        let Some(chat) = ctx.chat.upgrade() else {
            return;
        };
        record_space_read(SpaceRead::CvmRender { slug: slug.clone() });
        let Some(client) = chat.client_handle() else {
            line_inner.append(&card_note("Link your account first."));
            return;
        };
        let line_for_done = line_inner.clone();
        let name_for_done = name.clone();
        super::app::dispatch(
            &chat,
            move || client.space_cvm_render(&slug),
            move |_chat, answer| match answer {
                Ok(rendered) => show_export_dialog(&line_for_done, &name_for_done, &rendered),
                Err(error) => {
                    line_for_done.append(&card_note(&format!("Render failed: {error}")));
                }
            },
        );
    });
}

/// Read one space's share state, once. A read: no arm, and the answer's own
/// words are what the row shows.
fn connect_space_share_status(
    button: &gtk4::Button,
    ctx: &Ctx,
    line: &gtk4::Box,
    artifact: &ArtifactSummary,
) {
    let ctx = ctx.clone();
    let line_inner = line.clone();
    let slug = artifact.slug.clone();
    button.connect_clicked(move |_| {
        let Some(slug) = slug.clone() else {
            line_inner.append(&card_note("This space carries no handle."));
            return;
        };
        let Some(chat) = ctx.chat.upgrade() else {
            return;
        };
        record_space_read(SpaceRead::ShareStatus { slug: slug.clone() });
        let Some(client) = chat.client_handle() else {
            line_inner.append(&card_note("Link your account first."));
            return;
        };
        let line_for_done = line_inner.clone();
        super::app::dispatch(
            &chat,
            move || client.space_share_status(&slug),
            move |_chat, answer| match answer {
                Ok(status) => {
                    line_for_done.append(&card_note(&space_share_status_text(&status)));
                }
                Err(error) => {
                    line_for_done.append(&card_note(&format!("Share status failed: {error}")));
                }
            },
        );
    });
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
    static GOAL_STORE: std::cell::RefCell<HeldGoals> =
        std::cell::RefCell::new(HeldGoals::default());
    /// Whether a Goals listing was read into the store above: the shell can be
    /// the only surface, and there no native paint fills it.
    static GOAL_LOADED: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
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
    static IDEAS_STORE: std::cell::RefCell<HeldIdeas> =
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
    entries: VecDeque<(String, HeldChat)>,
}

impl TranscriptMemo {
    const CAP: usize = 6;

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
    static STATUS: std::cell::RefCell<Option<String>> = const { std::cell::RefCell::new(None) };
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
    static CHAT_STORE: std::cell::RefCell<HeldChat> =
        std::cell::RefCell::new(HeldChat::default());
}

thread_local! {
    static APPROVAL_STORE: std::cell::RefCell<ApprovalsView> =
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
    static COMPOSER: std::cell::RefCell<ComposerView> =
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
    static MODEL: std::cell::RefCell<ModelView> = std::cell::RefCell::new(ModelView::default());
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
    static TURN_ARMED: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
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
    static THREAD_STORE: std::cell::RefCell<HeldThreads> =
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
    static SEARCH_STORE: std::cell::RefCell<HeldSearch> =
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
    static MEMORY_STORE: std::cell::RefCell<HeldMemory> =
        std::cell::RefCell::new(HeldMemory::default());
}

/// The held memory state, for the web UI slice: the query and the opened entry
/// travel with the rows, so neither page shows rows without the words that
/// found them.
pub(crate) fn memory_snapshot() -> HeldMemory {
    MEMORY_STORE.with(|store| store.borrow().clone())
}

/// Replace the held memory state with what a read just produced.
pub(crate) fn memory_cache(held: HeldMemory) {
    MEMORY_STORE.with(|store| *store.borrow_mut() = held);
}

/// The source line a hit or an entry names: the path with its line range and
/// the service's own kind/status words, in that order -- or `remembered` when
/// the row named nothing, because a page never invents a location.
fn memory_source(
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

/// What an opened passage prints: its body, or the service's own reason it no
/// longer holds that address.
pub(crate) fn memory_entry_text(entry: &MemoryEntryView) -> String {
    if entry.found {
        return entry.text.clone();
    }
    match entry.reason.as_deref().map(str::trim) {
        Some(reason) if !reason.is_empty() => {
            format!("The service no longer holds that memory: {reason}")
        }
        _ => "The service no longer holds that memory.".to_owned(),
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

/// The words in the memory page's own query box.
fn memory_query(page: &gtk4::Box) -> String {
    find_widget(page.upcast_ref(), "memory-query")
        .and_then(|widget| widget.downcast::<gtk4::Entry>().ok())
        .map(|entry| entry.text().to_string())
        .unwrap_or_default()
}

/// Run one memory search from the native page. The words are checked here,
/// before anything goes on the wire; the answer repaints the page, and the held
/// state is what the web slice reads.
fn do_memory_search(ctx: &Ctx, page: &gtk4::Box) {
    let query = memory_query(page);
    let trimmed = query.trim();
    let mut held = memory_snapshot();
    if trimmed.is_empty() {
        held.searching = false;
        held.rows.clear();
        held.entry = None;
        held.loaded = true;
        held.error = Some("Type words to search for first.".to_owned());
        memory_cache(held);
        fill_memory(ctx, page);
        return;
    }
    if trimmed.chars().count() > 512 || trimmed.contains('\0') {
        held.searching = false;
        held.rows.clear();
        held.entry = None;
        held.loaded = true;
        held.error =
            Some("That query is longer than the 512 characters a search takes.".to_owned());
        memory_cache(held);
        fill_memory(ctx, page);
        return;
    }
    let Some(chat) = ctx.chat.upgrade() else {
        held.error = Some("Link your account first.".to_owned());
        held.loaded = true;
        memory_cache(held);
        fill_memory(ctx, page);
        return;
    };
    let Some(client) = chat.client_handle() else {
        held.error = Some("Link your account first.".to_owned());
        held.loaded = true;
        memory_cache(held);
        fill_memory(ctx, page);
        return;
    };
    held.query = trimmed.to_owned();
    held.rows.clear();
    held.entry = None;
    held.searching = true;
    held.error = None;
    held.loaded = true;
    memory_cache(held);
    fill_memory(ctx, page);
    let query_for_read = trimmed.to_owned();
    let ctx_for_done = ctx.clone();
    let page_for_done = page.downgrade();
    dispatch(
        &chat,
        move || client.memory_search(&query_for_read),
        move |_chat, answer| {
            let mut held = memory_snapshot();
            held.searching = false;
            match answer {
                Ok(found) => {
                    held.rows = memory_rows_from(&found);
                    held.recognized = found.recognized;
                    held.skipped = found.skipped;
                    held.error = None;
                }
                Err(failure) => {
                    held.rows.clear();
                    held.entry = None;
                    held.error = Some(failure.to_string());
                }
            }
            memory_cache(held);
            if let Some(page) = page_for_done.upgrade() {
                fill_memory(&ctx_for_done, &page);
            }
        },
    );
}

/// Open one hit's passage. The address comes from the hit's own `memory_uri`,
/// and only an address the held rows published is read.
fn open_memory_entry(ctx: &Ctx, page: &gtk4::Box, memory_uri: &str) {
    let held = memory_snapshot();
    let known = held.rows.iter().any(|row| row.memory_uri == memory_uri);
    if !known {
        let mut refused = held;
        refused.error = Some("That memory is not in the held results.".to_owned());
        memory_cache(refused);
        fill_memory(ctx, page);
        return;
    }
    let Some(chat) = ctx.chat.upgrade() else {
        return;
    };
    let Some(client) = chat.client_handle() else {
        let mut refused = held;
        refused.error = Some("Link your account first.".to_owned());
        memory_cache(refused);
        fill_memory(ctx, page);
        return;
    };
    let uri_for_read = memory_uri.to_owned();
    let ctx_for_done = ctx.clone();
    let page_for_done = page.downgrade();
    dispatch(
        &chat,
        move || client.memory_get(&uri_for_read),
        move |_chat, answer| {
            let mut held = memory_snapshot();
            match answer {
                Ok(entry) => {
                    held.entry = Some(memory_entry_view(&entry));
                    held.error = None;
                }
                Err(failure) => held.error = Some(failure.to_string()),
            }
            memory_cache(held);
            if let Some(page) = page_for_done.upgrade() {
                fill_memory(&ctx_for_done, &page);
            }
        },
    );
}

/// Paint the memory page from the held state: the one sentence, one pressable
/// row per hit, and the passage that was opened. No read happens here.
/// The Connectors page: the service's catalog, read-only. A visit that finds
/// it unread asks once; a row press asks for that connector's detail.
/// Repaint every Disconnect button's word from the app's own arm, so two
/// rows can never claim the confirmation at once.
fn sync_connector_arms(list: &gtk4::ListBox) {
    sync_named_arms(
        list,
        "disconnect:",
        connector_disconnect_armed(),
        connector_disconnect_words,
    );
    sync_named_arms(
        list,
        "delete-custom:",
        custom_delete_armed(),
        custom_delete_words,
    );
}

/// Repaint every arm button whose name carries `prefix` from one arm. The
/// list may wrap each row, so the walk descends rather than assuming depth.
fn sync_named_arms(
    list: &gtk4::ListBox,
    prefix: &str,
    armed: Option<String>,
    words: fn(Option<&str>, &str) -> (&'static str, Option<&'static str>),
) {
    fn walk(
        widget: &gtk4::Widget,
        prefix: &str,
        armed: Option<&str>,
        words: fn(Option<&str>, &str) -> (&'static str, Option<&'static str>),
    ) {
        let name = widget.widget_name();
        if let Some(id) = name.as_str().strip_prefix(prefix)
            && let Some(button) = widget.downcast_ref::<gtk4::Button>()
        {
            let (label, tip) = words(armed, id);
            button.set_label(label);
            button.set_tooltip_text(tip);
        }
        let mut child = widget.first_child();
        while let Some(current) = child {
            child = current.next_sibling();
            walk(&current, prefix, armed, words);
        }
    }
    let mut row = list.first_child();
    while let Some(widget) = row {
        row = widget.next_sibling();
        walk(&widget, prefix, armed.as_deref(), words);
    }
}

/// Disconnect one connector, once, behind the armed press every destructive
/// control here uses. Its own arm; acceptance is followed by a re-read of
/// the catalog, which is the only proof the connector is gone.
fn connect_connector_disconnect(
    button: &gtk4::Button,
    ctx: &Ctx,
    list: &gtk4::ListBox,
    line: &gtk4::Box,
    connector_id: &str,
) {
    let ctx = ctx.clone();
    let line_inner = line.clone();
    let list_inner = list.clone();
    let id = connector_id.to_owned();
    button.connect_clicked(move |_| {
        let Some(chat) = ctx.chat.upgrade() else {
            return;
        };
        if id.is_empty() {
            line_inner.append(&card_note("This connector carries no id."));
            return;
        }
        if !connector_disconnect_press(&id) {
            sync_connector_arms(&list_inner);
            line_inner.append(&card_note(
                "Disconnecting the connector ends its accounts. Press Confirm disconnect to send it.",
            ));
            return;
        }
        sync_connector_arms(&list_inner);
        record_connector_write(ConnectorWrite::Disconnect {
            connector_id: id.clone(),
        });
        let Some(client) = chat.client_handle() else {
            line_inner.append(&card_note("Link your account first."));
            return;
        };
        let line_for_done = line_inner.clone();
        let id_for_client = id.clone();
        super::app::dispatch(
            &chat,
            move || client.connector_disconnect(&id_for_client),
            move |chat, answer| {
                let accepted = answer.as_ref().map(|ok| ok.accepted).unwrap_or(false);
                if accepted {
                    chat.refresh_connectors();
                } else {
                    line_for_done.append(&card_note(
                        "The service did not disconnect it. Nothing changed.",
                    ));
                }
            },
        );
    });
}

/// Delete one custom connector, once, behind the armed press; its own arm.
fn connect_custom_delete(
    button: &gtk4::Button,
    ctx: &Ctx,
    list: &gtk4::ListBox,
    line: &gtk4::Box,
    name: &str,
) {
    let ctx = ctx.clone();
    let line_inner = line.clone();
    let list_inner = list.clone();
    let name = name.to_owned();
    button.connect_clicked(move |_| {
        let Some(chat) = ctx.chat.upgrade() else {
            return;
        };
        if name.is_empty() {
            line_inner.append(&card_note("This custom connector carries no name."));
            return;
        }
        if !custom_delete_press(&name) {
            sync_connector_arms(&list_inner);
            line_inner.append(&card_note(
                "Deleting the custom connector is permanent. Press Confirm delete to send it.",
            ));
            return;
        }
        sync_connector_arms(&list_inner);
        record_connector_write(ConnectorWrite::DeleteCustom { name: name.clone() });
        let Some(client) = chat.client_handle() else {
            line_inner.append(&card_note("Link your account first."));
            return;
        };
        let line_for_done = line_inner.clone();
        let name_for_client = name.clone();
        super::app::dispatch(
            &chat,
            move || client.custom_connector_delete(&name_for_client),
            move |chat, answer| {
                let accepted = answer.as_ref().map(|ok| ok.accepted).unwrap_or(false);
                if accepted {
                    chat.refresh_connectors();
                } else {
                    line_for_done.append(&card_note(
                        "The service did not delete it. Nothing changed.",
                    ));
                }
            },
        );
    });
}

pub(crate) fn fill_connectors(ctx: &Ctx, page: &gtk4::Box) -> bool {
    let held = connectors_snapshot();
    if !held.loaded
        && !held.requested
        && let Some(chat) = ctx.chat.upgrade()
    {
        connectors_requested();
        chat.refresh_connectors();
    }
    if let Some(status) = find_widget(page.upcast_ref(), "connectors-status")
        .and_then(|widget| widget.downcast::<gtk4::Label>().ok())
    {
        status.set_label(&connectors_sentence(&held));
    }
    if let Some(detail) = find_widget(page.upcast_ref(), "connectors-detail")
        .and_then(|widget| widget.downcast::<gtk4::Label>().ok())
    {
        let text = connector_detail_text(&connector_detail_snapshot());
        detail.set_label(&text);
        detail.set_visible(!text.is_empty());
    }
    let Some(list) = named_list(page, "connectors-list") else {
        return true;
    };
    connector_disconnect_forget();
    custom_delete_forget();
    clear_list(&list);
    if !held.loaded {
        empty_note(&list, &connectors_sentence(&held));
        return true;
    }
    for row in &held.connectors {
        let line = gtk4::Box::new(gtk4::Orientation::Horizontal, 8);
        let button = gtk4::Button::with_label(&connector_row_text(row));
        button.set_has_frame(false);
        button.set_tooltip_text(Some("Show connect action and permissions (read-only)"));
        button.set_halign(gtk4::Align::Start);
        button.set_hexpand(true);
        let chat = ctx.chat.clone();
        let id = row.id.clone();
        button.connect_clicked(move |_| {
            if let Some(chat) = chat.upgrade() {
                chat.load_connector_detail(id.clone());
            }
        });
        line.append(&button);
        let (label, tip) =
            connector_disconnect_words(connector_disconnect_armed().as_deref(), row.id.as_str());
        let disconnect = gtk4::Button::with_label(label);
        disconnect.set_tooltip_text(tip);
        if !row.id.is_empty() {
            disconnect.set_widget_name(&format!("disconnect:{}", row.id));
        }
        disconnect.add_css_class("flat");
        disconnect.add_css_class("muse-danger");
        disconnect.set_valign(gtk4::Align::Start);
        connect_connector_disconnect(&disconnect, ctx, &list, &line, &row.id);
        line.append(&disconnect);
        list.append(&line);
    }
    for custom in &held.custom {
        let line = gtk4::Box::new(gtk4::Orientation::Horizontal, 8);
        let row = gtk4::Label::new(Some(&format!(
            "Custom: {} \u{00b7} {} \u{00b7} {} \u{00b7} {}",
            custom.name,
            custom.hosts.join(", "),
            custom.mode,
            if custom.connected {
                "connected"
            } else {
                "not connected"
            }
        )));
        row.set_xalign(0.0);
        row.set_wrap(true);
        row.set_hexpand(true);
        line.append(&row);
        let (label, tip) = custom_delete_words(custom_delete_armed().as_deref(), &custom.name);
        let delete = gtk4::Button::with_label(label);
        delete.set_tooltip_text(tip);
        if !custom.name.is_empty() {
            delete.set_widget_name(&format!("delete-custom:{}", custom.name));
        }
        delete.add_css_class("flat");
        delete.add_css_class("muse-danger");
        delete.set_valign(gtk4::Align::Start);
        connect_custom_delete(&delete, ctx, &list, &line, &custom.name);
        line.append(&delete);
        list.append(&line);
    }
    true
}

/// The Activity page: one held log, painted day by day. A visit that finds it
/// unread asks once, and the answer repaints the page in place.
pub(crate) fn fill_activity(ctx: &Ctx, page: &gtk4::Box) -> bool {
    let held = activity_snapshot();
    if !held.loaded
        && !held.requested
        && let Some(chat) = ctx.chat.upgrade()
    {
        activity_requested();
        chat.refresh_activity();
    }
    if let Some(status) = find_widget(page.upcast_ref(), "activity-status")
        .and_then(|widget| widget.downcast::<gtk4::Label>().ok())
    {
        status.set_label(&activity_sentence(&held));
    }
    let Some(list) = named_list(page, "activity-list") else {
        return true;
    };
    clear_list(&list);
    if !held.loaded {
        empty_note(&list, &activity_sentence(&held));
        return true;
    }
    for day in &held.days {
        let head = gtk4::Label::new(Some(&format!(
            "{} \u{00b7} {} event(s)",
            day.date, day.count
        )));
        head.set_xalign(0.0);
        head.set_wrap(true);
        head.add_css_class("dim-label");
        list.append(&head);
        for entry in &day.activities {
            let row = gtk4::Label::new(Some(&activity_row_text(entry)));
            row.set_xalign(0.0);
            row.set_wrap(true);
            row.set_selectable(true);
            list.append(&row);
        }
    }
    true
}

pub(crate) fn fill_memory(ctx: &Ctx, page: &gtk4::Box) -> bool {
    let held = memory_snapshot();
    if let Some(status) = find_widget(page.upcast_ref(), "memory-status")
        .and_then(|widget| widget.downcast::<gtk4::Label>().ok())
    {
        status.set_label(&memory_sentence(&held));
    }
    if let Some(opened) = find_widget(page.upcast_ref(), "memory-entry")
        .and_then(|widget| widget.downcast::<gtk4::Label>().ok())
    {
        let text = held
            .entry
            .as_ref()
            .map(memory_entry_text)
            .unwrap_or_default();
        opened.set_label(&text);
        opened.set_visible(!text.is_empty());
    }
    let Some(list) = named_list(page, "memory-list") else {
        return true;
    };
    clear_list(&list);
    if held.searching {
        empty_note(&list, "Searching memory\u{2026}");
        return true;
    }
    if held.rows.is_empty() {
        let note = if !held.loaded {
            "No memory search yet."
        } else if held.error.is_some() {
            "Nothing to show: the search did not answer."
        } else {
            "No memories matched."
        };
        empty_note(&list, note);
        return true;
    }
    for row in &held.rows {
        let line = gtk4::Box::new(gtk4::Orientation::Vertical, 2);
        let text = gtk4::Label::new(Some(&row.text));
        text.set_halign(gtk4::Align::Start);
        text.set_wrap(true);
        text.set_lines(3);
        text.set_ellipsize(gtk4::pango::EllipsizeMode::End);
        line.append(&text);
        let source = gtk4::Label::new(Some(&row.source));
        source.set_halign(gtk4::Align::Start);
        source.add_css_class("dim-label");
        line.append(&source);
        let wrap = gtk4::ListBoxRow::new();
        if row.memory_uri.is_empty() {
            // A hit with no address cannot be opened, so it is shown unpressed
            // rather than guessing a path for it.
            wrap.set_child(Some(&line));
            list.append(&wrap);
            continue;
        }
        let button = gtk4::Button::new();
        button.add_css_class("flat");
        button.set_halign(gtk4::Align::Fill);
        button.set_child(Some(&line));
        let uri = row.memory_uri.clone();
        let ctx_for_row = ctx.clone();
        let page_for_row = page.downgrade();
        button.connect_clicked(move |_| {
            let Some(page) = page_for_row.upgrade() else {
                return;
            };
            open_memory_entry(&ctx_for_row, &page, &uri);
        });
        wrap.set_child(Some(&button));
        list.append(&wrap);
    }
    true
}

// -- the connector pages: calendar and mail ---------------------------------

/// The heading both connector pages share: the page's name and the shell's own
/// window for it, so a page that exists here also exists in the web slice.
fn connector_head(heading: &str, web_name: &'static str, page: &'static str) -> gtk4::Box {
    let head = gtk4::Box::new(gtk4::Orientation::Horizontal, 8);
    let title = gtk4::Label::new(Some(heading));
    title.add_css_class("muse-page-title");
    title.set_halign(gtk4::Align::Start);
    title.set_hexpand(true);
    head.append(&title);
    let web_view = gtk4::Button::with_label("Web view");
    web_view.set_widget_name(web_name);
    web_view.set_valign(gtk4::Align::Center);
    web_view.set_sensitive(crate::webui::available());
    web_view.set_tooltip_text(Some(if !crate::webui::available() {
        "WebKit helpers are unavailable in this build"
    } else {
        match page {
            "calendar" => "Open Calendar in the web UI slice of the port",
            "contacts" => "Open Contacts in the web UI slice of the port",
            "notes" => "Open Notes in the web UI slice of the port",
            _ => "Open Mail in the web UI slice of the port",
        }
    }));
    web_view.connect_clicked(move |_| {
        let opened = match page {
            "calendar" => {
                crate::webui::open_calendar_window(crate::connectors::calendar_snapshot())
            }
            "contacts" => {
                crate::webui::open_contacts_window(crate::connectors::contacts_snapshot())
            }
            "notes" => crate::webui::open_notes_window(crate::connectors::notes_snapshot()),
            _ => crate::webui::open_mail_window(crate::connectors::mail_snapshot()),
        };
        if !opened {
            eprintln!("muse: web view unavailable in this build");
        }
    });
    head.append(&web_view);
    head
}

/// One labelled entry of a connector sheet.
fn connector_field(name: &str, label: &str, placeholder: &str) -> gtk4::Box {
    let row = gtk4::Box::new(gtk4::Orientation::Horizontal, 8);
    let caption = gtk4::Label::new(Some(label));
    caption.set_halign(gtk4::Align::Start);
    caption.set_width_chars(26);
    caption.add_css_class("dim-label");
    row.append(&caption);
    let entry = gtk4::Entry::new();
    entry.set_widget_name(name);
    entry.set_hexpand(true);
    entry.set_placeholder_text(Some(placeholder));
    // The caption is a sibling label and GTK4 hands AT-SPI no LabelledBy
    // relation, so the entry carries the caption as its own name: an
    // anonymous "text" node in the tree is a field nobody can navigate to.
    crate::widget::describe(&entry, label);
    row.append(&entry);
    row
}

/// The password entry: hidden as it is typed, and cleared the moment the link
/// is taken or forgotten -- the session keeps it, the widget does not.
fn connector_password(name: &str, label: &str) -> gtk4::Box {
    let row = connector_field(name, label, "kept in memory for this session");
    if let Some(entry) =
        find_widget(row.upcast_ref(), name).and_then(|widget| widget.downcast::<gtk4::Entry>().ok())
    {
        entry.set_visibility(false);
        entry.set_input_purpose(gtk4::InputPurpose::Password);
    }
    row
}

fn connector_status(name: &str) -> gtk4::Label {
    let status = gtk4::Label::new(None);
    status.set_widget_name(name);
    status.set_halign(gtk4::Align::Start);
    status.set_wrap(true);
    status.add_css_class("dim-label");
    status
}

/// The staged-write half of a connector page: the fields a draft needs, one
/// press that stages it, the exact preview, and the press that approves it.
fn connector_compose(
    fields: &[(&str, &str, &str)],
    stage_name: &str,
    stage_label: &str,
    staged_name: &str,
    approve_name: &str,
    approve_label: &str,
) -> gtk4::Box {
    let compose = gtk4::Box::new(gtk4::Orientation::Vertical, 6);
    for (name, label, placeholder) in fields {
        compose.append(&connector_field(name, label, placeholder));
    }
    let presses = gtk4::Box::new(gtk4::Orientation::Horizontal, 8);
    let stage = gtk4::Button::with_label(stage_label);
    stage.set_widget_name(stage_name);
    stage.set_tooltip_text(Some("Check the draft locally; nothing is sent yet"));
    let approve = gtk4::Button::with_label(approve_label);
    approve.set_widget_name(approve_name);
    approve.set_visible(false);
    approve.set_tooltip_text(Some("Send the staged draft exactly as previewed"));
    presses.append(&stage);
    presses.append(&approve);
    compose.append(&presses);
    let staged = gtk4::Label::new(None);
    staged.set_widget_name(staged_name);
    staged.set_halign(gtk4::Align::Start);
    staged.set_wrap(true);
    staged.set_visible(false);
    staged.add_css_class("dim-label");
    compose.append(&staged);
    compose
}

/// The text of one connector entry.
fn connector_text(page: &gtk4::Box, name: &str) -> String {
    find_widget(page.upcast_ref(), name)
        .and_then(|widget| widget.downcast::<gtk4::Entry>().ok())
        .map(|entry| entry.text().to_string())
        .unwrap_or_default()
}

/// Take the typed password out of its widget once the session holds it.
fn clear_connector_secret(page: &gtk4::Box, name: &str) {
    if let Some(entry) = find_widget(page.upcast_ref(), name)
        .and_then(|widget| widget.downcast::<gtk4::Entry>().ok())
    {
        entry.set_text("");
    }
}

/// Run one blocking connector job off the loop when there is a panel to
/// marshal back through, and in place when there is not (a window with no
/// sign-in has no panel, and no page to paint).
fn connector_work<F>(ctx: &Ctx, page: &gtk4::Box, job: F, paint: fn(&Ctx, &gtk4::Box) -> bool)
where
    F: FnOnce() + Send + 'static,
{
    match ctx.chat.upgrade() {
        Some(chat) => {
            let ctx_for_done = ctx.clone();
            let page_for_done = page.downgrade();
            let paint: fn(&Ctx, &gtk4::Box) -> bool = paint;
            super::app::dispatch(
                &chat,
                move || {
                    job();
                },
                move |_chat, ()| {
                    if let Some(page) = page_for_done.upgrade() {
                        paint(&ctx_for_done, &page);
                    }
                },
            );
        }
        None => {
            job();
            paint(ctx, page);
        }
    }
}

fn do_calendar_connect(ctx: &Ctx, page: &gtk4::Box) {
    let linked = crate::connectors::link_calendar(
        &connector_text(page, "calendar-host"),
        &connector_text(page, "calendar-port"),
        &connector_text(page, "calendar-user"),
        &connector_text(page, "calendar-path"),
        &connector_text(page, "calendar-password"),
    );
    match linked {
        Err(error) => {
            let mut held = crate::connectors::calendar_snapshot();
            held.loaded = true;
            held.busy = false;
            held.error = Some(error);
            crate::connectors::calendar_cache(held);
            fill_calendar(ctx, page);
        }
        Ok(_) => {
            clear_connector_secret(page, "calendar-password");
            let mut held = crate::connectors::calendar_snapshot();
            held.busy = true;
            crate::connectors::calendar_cache(held);
            fill_calendar(ctx, page);
            connector_work(
                ctx,
                page,
                || {
                    crate::connectors::read_calendar_agenda();
                },
                fill_calendar,
            );
        }
    }
}

/// Read the agenda again from the link this process holds: the press a linked
/// page needs, because Connect has already spent the sheet's password.
fn do_calendar_read(ctx: &Ctx, page: &gtk4::Box) {
    let mut held = crate::connectors::calendar_snapshot();
    held.busy = true;
    crate::connectors::calendar_cache(held);
    fill_calendar(ctx, page);
    connector_work(
        ctx,
        page,
        || {
            crate::connectors::read_calendar_agenda();
        },
        fill_calendar,
    );
}

fn do_calendar_stage(ctx: &Ctx, page: &gtk4::Box) {
    // The picker's own selection is the target; the path travels into the
    // draft, so the approving PUT cannot land in another calendar.
    let choice = find_widget(page.upcast_ref(), "calendar-choice")
        .and_then(|widget| widget.downcast::<gtk4::DropDown>().ok())
        .and_then(|picker| {
            crate::connectors::calendar_snapshot()
                .choices
                .get(picker.selected() as usize)
                .map(|choice| choice.path.clone())
        })
        .unwrap_or_default();
    let staged = crate::connectors::stage_calendar_event(
        &connector_text(page, "calendar-title"),
        &connector_text(page, "calendar-start"),
        &connector_text(page, "calendar-end"),
        &connector_text(page, "calendar-desc"),
        &choice,
    );
    if let Err(error) = staged {
        let mut held = crate::connectors::calendar_snapshot();
        // A refused stage is not a failed read: it keeps its own field, so the
        // page paints the event's refusal instead of the agenda's.
        held.stage_error = Some(error);
        held.add_error = None;
        crate::connectors::calendar_cache(held);
    }
    fill_calendar(ctx, page);
}

fn do_calendar_add(ctx: &Ctx, page: &gtk4::Box) {
    connector_work(
        ctx,
        page,
        || {
            crate::connectors::add_calendar_event();
        },
        fill_calendar,
    );
}

fn do_mail_connect(ctx: &Ctx, page: &gtk4::Box) {
    let linked = crate::connectors::link_mail(
        &connector_text(page, "mail-host"),
        &connector_text(page, "mail-port"),
        &connector_text(page, "mail-user"),
        &connector_text(page, "mail-password"),
    );
    match linked {
        Err(error) => {
            let mut held = crate::connectors::mail_snapshot();
            held.loaded = true;
            held.busy = false;
            held.error = Some(error);
            crate::connectors::mail_cache(held);
            fill_mail(ctx, page);
        }
        Ok(_) => {
            clear_connector_secret(page, "mail-password");
            let mut held = crate::connectors::mail_snapshot();
            held.busy = true;
            crate::connectors::mail_cache(held);
            fill_mail(ctx, page);
            connector_work(
                ctx,
                page,
                || {
                    crate::connectors::read_mail_inbox();
                },
                fill_mail,
            );
        }
    }
}

/// Read the inbox again from the link this process holds. `Mail`'s own rows are
/// replaced by what this read answers with; a message that is open stays open.
fn do_mail_read(ctx: &Ctx, page: &gtk4::Box) {
    let mut held = crate::connectors::mail_snapshot();
    held.busy = true;
    crate::connectors::mail_cache(held);
    fill_mail(ctx, page);
    connector_work(
        ctx,
        page,
        || {
            crate::connectors::read_mail_inbox();
        },
        fill_mail,
    );
}

fn do_mail_stage(ctx: &Ctx, page: &gtk4::Box) {
    let staged = crate::connectors::stage_mail(
        &connector_text(page, "mail-to"),
        &connector_text(page, "mail-subject"),
        &connector_text(page, "mail-body"),
    );
    if let Err(error) = staged {
        let mut held = crate::connectors::mail_snapshot();
        // A refused stage is not a failed read.
        held.stage_error = Some(error);
        held.send_error = None;
        crate::connectors::mail_cache(held);
    }
    fill_mail(ctx, page);
}

/// Open one message's body: a worker read like the inbox read, from the same
/// process-held credentials. Nothing is written and nothing is sent.
fn do_mail_open(ctx: &Ctx, page: &gtk4::Box, uid: u32) {
    let mut held = crate::connectors::mail_snapshot();
    held.opening = true;
    held.open_error = None;
    crate::connectors::mail_cache(held);
    fill_mail(ctx, page);
    connector_work(
        ctx,
        page,
        move || {
            crate::connectors::open_mail_message(uid);
        },
        fill_mail,
    );
}

fn do_mail_send(ctx: &Ctx, page: &gtk4::Box) {
    connector_work(
        ctx,
        page,
        || {
            crate::connectors::send_mail();
        },
        fill_mail,
    );
}

/// Paint the calendar page from the held state: the one sentence, the agenda
/// rows the service answered with, and the staged draft's exact preview.
fn fill_calendar(ctx: &Ctx, page: &gtk4::Box) -> bool {
    let _ = ctx;
    let held = crate::connectors::calendar_snapshot();
    if let Some(status) = find_widget(page.upcast_ref(), "calendar-status")
        .and_then(|widget| widget.downcast::<gtk4::Label>().ok())
    {
        status.set_label(&crate::connectors::calendar_sentence(&held));
    }
    if let Some(staged) = find_widget(page.upcast_ref(), "calendar-staged")
        .and_then(|widget| widget.downcast::<gtk4::Label>().ok())
    {
        match &held.staged {
            Some(entry) => {
                staged.set_label(&format!(
                    "Staged: {} on {} {} ({}). Nothing has been sent yet.",
                    entry.title, entry.calendar, entry.calendar_path, entry.when
                ));
                staged.set_visible(true);
            }
            None => staged.set_visible(false),
        }
    }
    if let Some(add) = find_widget(page.upcast_ref(), "calendar-add")
        .and_then(|widget| widget.downcast::<gtk4::Button>().ok())
    {
        add.set_visible(held.staged.is_some());
    }
    // The picker offers exactly the calendars the last read named, and holds
    // the path the next draft will target.
    if let Some(picker) = find_widget(page.upcast_ref(), "calendar-choice")
        .and_then(|widget| widget.downcast::<gtk4::DropDown>().ok())
    {
        if held.choices.is_empty() {
            picker.set_model(Some(&gtk4::StringList::new(&["No calendars read yet"])));
            picker.set_sensitive(false);
        } else {
            let labels: Vec<String> = held
                .choices
                .iter()
                .map(|choice| format!("{} ({})", choice.name, choice.path))
                .collect();
            let refs: Vec<&str> = labels.iter().map(String::as_str).collect();
            picker.set_model(Some(&gtk4::StringList::new(&refs)));
            let index = held
                .choices
                .iter()
                .position(|choice| choice.path == held.selected)
                .unwrap_or(0);
            picker.set_selected(index as u32);
            picker.set_sensitive(true);
        }
    }
    let Some(list) = named_list(page, "calendar-list") else {
        return true;
    };
    clear_list(&list);
    if held.rows.is_empty() {
        let note = if held.busy {
            "Reading the agenda…"
        } else if !held.linked {
            "No calendar linked yet."
        } else if held.error.is_some() {
            "Nothing to show: the calendar read did not answer."
        } else if !held.loaded {
            "Press Read again to fetch it."
        } else {
            "No events in the next seven days."
        };
        empty_note(&list, note);
        return true;
    }
    for row in &held.rows {
        let line = gtk4::Box::new(gtk4::Orientation::Vertical, 2);
        let title = gtk4::Label::new(Some(&row.title));
        title.set_halign(gtk4::Align::Start);
        title.set_wrap(true);
        line.append(&title);
        let meta = gtk4::Label::new(Some(&format!("{} · {}", row.when, row.calendar)));
        meta.set_halign(gtk4::Align::Start);
        meta.add_css_class("dim-label");
        line.append(&meta);
        let wrap = gtk4::ListBoxRow::new();
        wrap.set_child(Some(&line));
        list.append(&wrap);
    }
    true
}

/// Paint the mail page the same way.
fn fill_mail(ctx: &Ctx, page: &gtk4::Box) -> bool {
    let held = crate::connectors::mail_snapshot();
    if let Some(status) = find_widget(page.upcast_ref(), "mail-status")
        .and_then(|widget| widget.downcast::<gtk4::Label>().ok())
    {
        status.set_label(&crate::connectors::mail_sentence(&held));
    }
    if let Some(staged) = find_widget(page.upcast_ref(), "mail-staged")
        .and_then(|widget| widget.downcast::<gtk4::Label>().ok())
    {
        match &held.staged {
            Some(draft) => {
                staged.set_label(&format!(
                    "Staged ({} bytes): to {} · subject “{}”. Nothing has been sent yet.",
                    draft.bytes, draft.to, draft.subject
                ));
                staged.set_visible(true);
            }
            None => staged.set_visible(false),
        }
    }
    if let Some(send) = find_widget(page.upcast_ref(), "mail-send")
        .and_then(|widget| widget.downcast::<gtk4::Button>().ok())
    {
        send.set_visible(held.staged.is_some());
    }
    // The body pane: its own sentence, and the crate's text when there is one.
    if let Some(head) = find_widget(page.upcast_ref(), "mail-body-head")
        .and_then(|widget| widget.downcast::<gtk4::Label>().ok())
    {
        head.set_label(&crate::connectors::mail_body_sentence(&held));
    }
    if let Some(text) = find_widget(page.upcast_ref(), "mail-body-text")
        .and_then(|widget| widget.downcast::<gtk4::Label>().ok())
    {
        let body = held
            .body
            .as_ref()
            .map(|body| body.text.clone())
            .unwrap_or_default();
        text.set_label(&body);
        text.set_visible(!body.is_empty());
    }
    let Some(list) = named_list(page, "mail-list") else {
        return true;
    };
    clear_list(&list);
    if held.rows.is_empty() {
        let note = if held.busy {
            "Reading the mailbox…"
        } else if !held.linked {
            "No mailbox linked yet."
        } else if held.error.is_some() {
            "Nothing to show: the mail read did not answer."
        } else if !held.loaded {
            "Press Connect to read the inbox."
        } else {
            "The inbox is empty."
        };
        empty_note(&list, note);
        return true;
    }
    for row in &held.rows {
        let line = gtk4::Box::new(gtk4::Orientation::Vertical, 2);
        let subject = gtk4::Label::new(Some(&row.subject));
        subject.set_halign(gtk4::Align::Start);
        subject.set_wrap(true);
        line.append(&subject);
        let meta = gtk4::Label::new(Some(&format!("{} · {}", row.from, row.date)));
        meta.set_halign(gtk4::Align::Start);
        meta.add_css_class("dim-label");
        line.append(&meta);
        // A row opens its own message: the body is fetched on the worker, so
        // the row press itself performs no network work.
        let button = gtk4::Button::new();
        button.add_css_class("flat");
        button.set_halign(gtk4::Align::Fill);
        button.set_child(Some(&line));
        let uid = row.uid;
        let ctx_for_row = ctx.clone();
        let page_for_row = page.downgrade();
        button.connect_clicked(move |_| {
            let Some(page) = page_for_row.upgrade() else {
                return;
            };
            do_mail_open(&ctx_for_row, &page, uid);
        });
        let wrap = gtk4::ListBoxRow::new();
        wrap.set_child(Some(&button));
        list.append(&wrap);
    }
    true
}

fn do_contacts_connect(ctx: &Ctx, page: &gtk4::Box) {
    let linked = crate::connectors::link_contacts(
        &connector_text(page, "contacts-host"),
        &connector_text(page, "contacts-port"),
        &connector_text(page, "contacts-user"),
        &connector_text(page, "contacts-path"),
        &connector_text(page, "contacts-password"),
    );
    match linked {
        Err(error) => {
            let mut held = crate::connectors::contacts_snapshot();
            held.loaded = true;
            held.busy = false;
            held.error = Some(error);
            crate::connectors::contacts_cache(held);
            fill_contacts(ctx, page);
        }
        Ok(_) => {
            clear_connector_secret(page, "contacts-password");
            let mut held = crate::connectors::contacts_snapshot();
            held.busy = true;
            crate::connectors::contacts_cache(held);
            fill_contacts(ctx, page);
            connector_work(
                ctx,
                page,
                || {
                    crate::connectors::read_contacts();
                },
                fill_contacts,
            );
        }
    }
}

fn do_contacts_read(ctx: &Ctx, page: &gtk4::Box) {
    if !crate::connectors::contacts_linked() {
        let mut held = crate::connectors::contacts_snapshot();
        held.error = Some(
            "Link an address book first: this page keeps no credentials of its own.".to_owned(),
        );
        crate::connectors::contacts_cache(held);
        fill_contacts(ctx, page);
        return;
    }
    let mut held = crate::connectors::contacts_snapshot();
    held.busy = true;
    held.error = None;
    crate::connectors::contacts_cache(held);
    fill_contacts(ctx, page);
    connector_work(
        ctx,
        page,
        || {
            crate::connectors::read_contacts();
        },
        fill_contacts,
    );
}

/// Stage the add-contact sheet: the book the picker names travels into the
/// draft, so the approving PUT cannot land in another address book.
fn do_contacts_stage(ctx: &Ctx, page: &gtk4::Box) {
    let choice = find_widget(page.upcast_ref(), "contacts-book")
        .and_then(|widget| widget.downcast::<gtk4::DropDown>().ok())
        .and_then(|picker| {
            crate::connectors::contacts_snapshot()
                .books
                .get(picker.selected() as usize)
                .map(|book| book.path.clone())
        })
        .unwrap_or_default();
    let staged = crate::connectors::stage_contact(
        &connector_text(page, "contacts-given"),
        &connector_text(page, "contacts-family"),
        &connector_text(page, "contacts-email"),
        &connector_text(page, "contacts-phone"),
        &choice,
    );
    if let Err(error) = staged {
        let mut held = crate::connectors::contacts_snapshot();
        // A refused stage is not a failed read: it keeps its own field, so the
        // page paints the card's refusal rather than the books'.
        held.stage_error = Some(error);
        held.add_error = None;
        crate::connectors::contacts_cache(held);
    }
    fill_contacts(ctx, page);
}

/// Approve the staged card: one PUT of the bytes staged, then the address
/// books read again, because the receipt is not the card being listed.
fn do_contacts_add(ctx: &Ctx, page: &gtk4::Box) {
    connector_work(
        ctx,
        page,
        || {
            crate::connectors::add_contact();
        },
        fill_contacts,
    );
}

/// Open one card: a worker read like the listing, from the same process-held
/// credentials. Nothing is written and nothing is sent.
fn do_contacts_open(ctx: &Ctx, page: &gtk4::Box, href: String) {
    let mut held = crate::connectors::contacts_snapshot();
    held.opening = true;
    held.open_error = None;
    crate::connectors::contacts_cache(held);
    fill_contacts(ctx, page);
    connector_work(
        ctx,
        page,
        move || {
            crate::connectors::open_contact(&href);
        },
        fill_contacts,
    );
}

/// One card's fields as the native page prints them: only what the vCard
/// carried, in the reader's own order.
fn contact_card_text(card: &crate::connectors::ContactCard) -> String {
    let mut lines = vec![card.name.clone()];
    if !card.organization.is_empty() {
        lines.push(card.organization.clone());
    }
    if !card.title.is_empty() {
        lines.push(card.title.clone());
    }
    for email in &card.emails {
        lines.push(format!("email: {email}"));
    }
    for phone in &card.phones {
        lines.push(format!("phone: {phone}"));
    }
    if !card.note.is_empty() {
        lines.push(String::new());
        lines.push(card.note.clone());
    }
    lines.join("\n")
}

/// Paint the contacts page: the one sentence, the rows the address books
/// answered with, and the opened card's fields.
fn fill_contacts(ctx: &Ctx, page: &gtk4::Box) -> bool {
    let held = crate::connectors::contacts_snapshot();
    if let Some(status) = find_widget(page.upcast_ref(), "contacts-status")
        .and_then(|widget| widget.downcast::<gtk4::Label>().ok())
    {
        status.set_label(&crate::connectors::contacts_sentence(&held));
    }
    if let Some(staged) = find_widget(page.upcast_ref(), "contacts-staged")
        .and_then(|widget| widget.downcast::<gtk4::Label>().ok())
    {
        match &held.staged {
            Some(entry) => {
                let mut line = format!(
                    "Staged: {} in {} ({}). Nothing has been sent yet.",
                    entry.name, entry.book, entry.book_path
                );
                if !entry.email.is_empty() {
                    line.push_str(&format!(" Email {}. ", entry.email));
                }
                if !entry.phone.is_empty() {
                    line.push_str(&format!(" Phone {}. ", entry.phone));
                }
                staged.set_label(line.trim_end());
                staged.set_visible(true);
            }
            None => staged.set_visible(false),
        }
    }
    if let Some(add) = find_widget(page.upcast_ref(), "contacts-add")
        .and_then(|widget| widget.downcast::<gtk4::Button>().ok())
    {
        add.set_visible(held.staged.is_some());
    }
    // The picker offers exactly the books the last read named, and holds the
    // path the next draft will target.
    if let Some(picker) = find_widget(page.upcast_ref(), "contacts-book")
        .and_then(|widget| widget.downcast::<gtk4::DropDown>().ok())
    {
        if held.books.is_empty() {
            picker.set_model(Some(&gtk4::StringList::new(&["No address books read yet"])));
            picker.set_sensitive(false);
        } else {
            let labels: Vec<String> = held
                .books
                .iter()
                .map(|book| format!("{} ({})", book.name, book.path))
                .collect();
            let refs: Vec<&str> = labels.iter().map(String::as_str).collect();
            picker.set_model(Some(&gtk4::StringList::new(&refs)));
            let index = held
                .books
                .iter()
                .position(|book| book.path == held.selected)
                .unwrap_or(0);
            picker.set_selected(index as u32);
            picker.set_sensitive(true);
        }
    }
    if let Some(head) = find_widget(page.upcast_ref(), "contacts-card-head")
        .and_then(|widget| widget.downcast::<gtk4::Label>().ok())
    {
        head.set_label(&crate::connectors::contact_detail_sentence(&held));
    }
    if let Some(text) = find_widget(page.upcast_ref(), "contacts-card-text")
        .and_then(|widget| widget.downcast::<gtk4::Label>().ok())
    {
        let card = held
            .detail
            .as_ref()
            .map(contact_card_text)
            .unwrap_or_default();
        text.set_label(&card);
        text.set_visible(!card.is_empty());
    }
    let Some(list) = named_list(page, "contacts-list") else {
        return true;
    };
    clear_list(&list);
    if held.rows.is_empty() {
        let note = if held.busy {
            "Reading the address books…"
        } else if !held.linked {
            "No address book linked yet."
        } else if held.error.is_some() {
            "Nothing to show: the contacts read did not answer."
        } else if !held.loaded {
            "Press Connect to read the address books."
        } else if held.books.is_empty() {
            "The service named no address books on this account."
        } else {
            "No contacts in these address books."
        };
        empty_note(&list, note);
        return true;
    }
    for row in &held.rows {
        let line = gtk4::Box::new(gtk4::Orientation::Vertical, 2);
        let name = gtk4::Label::new(Some(&row.name));
        name.set_halign(gtk4::Align::Start);
        name.set_wrap(true);
        line.append(&name);
        let meta = gtk4::Label::new(Some(&if row.organization.is_empty() {
            row.email.clone()
        } else {
            format!("{} · {}", row.organization, row.email)
        }));
        meta.set_halign(gtk4::Align::Start);
        meta.add_css_class("dim-label");
        line.append(&meta);
        // A row opens its own card: the fetch runs on the worker, so the row
        // press itself performs no network work.
        let button = gtk4::Button::new();
        button.add_css_class("flat");
        button.set_halign(gtk4::Align::Fill);
        button.set_child(Some(&line));
        let href = row.href.clone();
        let ctx_for_row = ctx.clone();
        let page_for_row = page.downgrade();
        button.connect_clicked(move |_| {
            let Some(page) = page_for_row.upgrade() else {
                return;
            };
            do_contacts_open(&ctx_for_row, &page, href.clone());
        });
        let wrap = gtk4::ListBoxRow::new();
        wrap.set_child(Some(&button));
        list.append(&wrap);
    }
    true
}

/// The note id the Notes editor was last filled from. A repaint rewrites the
/// editor only when the selection changed, so an unrelated paint never
/// overwrites what the reader is typing.
static NOTES_EDITOR_ID: std::sync::Mutex<Option<u64>> = std::sync::Mutex::new(None);

/// Whether this process has already started the notes page's own first read.
static NOTES_AUTO_READ: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

fn notes_editor_id() -> Option<u64> {
    NOTES_EDITOR_ID.lock().ok().and_then(|id| *id)
}

fn set_notes_editor_id(id: Option<u64>) {
    if let Ok(mut slot) = NOTES_EDITOR_ID.lock() {
        *slot = id;
    }
}

/// A multi-line connector field's text.
fn connector_body_text(page: &gtk4::Box, name: &str) -> String {
    find_widget(page.upcast_ref(), name)
        .and_then(|widget| widget.downcast::<gtk4::TextView>().ok())
        .map(|view| {
            let buffer = view.buffer();
            buffer
                .text(&buffer.start_iter(), &buffer.end_iter(), false)
                .to_string()
        })
        .unwrap_or_default()
}

fn set_connector_body_text(page: &gtk4::Box, name: &str, text: &str) {
    if let Some(view) = find_widget(page.upcast_ref(), name)
        .and_then(|widget| widget.downcast::<gtk4::TextView>().ok())
    {
        view.buffer().set_text(text);
    }
}

/// Start a new note: the editor is cleared and nothing is selected, so the
/// next save writes a new note instead of replacing one.
fn do_notes_new(ctx: &Ctx, page: &gtk4::Box) {
    if let Some(entry) = find_widget(page.upcast_ref(), "notes-title")
        .and_then(|widget| widget.downcast::<gtk4::Entry>().ok())
    {
        entry.set_text("");
        entry.grab_focus();
    }
    set_connector_body_text(page, "notes-body-view", "");
    set_notes_editor_id(None);
    crate::connectors::clear_note_selection();
    fill_notes(ctx, page);
}

/// Save the editor: it replaces the selected note, or writes a new one when
/// nothing is selected. The store's own validator decides what a note is.
fn do_notes_save(ctx: &Ctx, page: &gtk4::Box) {
    let title = connector_text(page, "notes-title");
    let body = connector_body_text(page, "notes-body-view");
    let selected = crate::connectors::notes_snapshot()
        .selected
        .map(|note| note.id);
    let mut held = crate::connectors::notes_snapshot();
    held.busy = true;
    held.error = None;
    held.open_error = None;
    crate::connectors::notes_cache(held);
    fill_notes(ctx, page);
    connector_work(
        ctx,
        page,
        move || match selected {
            Some(id) => {
                crate::connectors::edit_note(id, &title, &body);
            }
            None => {
                crate::connectors::create_note(&title, &body);
            }
        },
        fill_notes,
    );
}

/// Delete the selected note, in two presses: the first arms the row and the
/// second one removes it. The worker never sees an unarmed id.
fn do_notes_delete(ctx: &Ctx, page: &gtk4::Box) {
    let held = crate::connectors::notes_snapshot();
    let Some(id) = held.selected.as_ref().map(|note| note.id) else {
        let mut held = held;
        held.open_error = Some("Choose a note first: there is nothing to delete.".to_owned());
        crate::connectors::notes_cache(held);
        fill_notes(ctx, page);
        return;
    };
    if held.armed_delete != Some(id) {
        crate::connectors::arm_note_delete(id);
        fill_notes(ctx, page);
        return;
    }
    let mut held = crate::connectors::notes_snapshot();
    held.busy = true;
    crate::connectors::notes_cache(held);
    fill_notes(ctx, page);
    connector_work(
        ctx,
        page,
        move || {
            crate::connectors::delete_note(id);
        },
        fill_notes,
    );
}

/// Open one note: a worker read of the same file the page wrote.
fn do_notes_open(ctx: &Ctx, page: &gtk4::Box, id: u64) {
    let mut held = crate::connectors::notes_snapshot();
    held.opening = true;
    held.open_error = None;
    held.armed_delete = None;
    crate::connectors::notes_cache(held);
    fill_notes(ctx, page);
    connector_work(
        ctx,
        page,
        move || {
            crate::connectors::open_note(id);
        },
        fill_notes,
    );
}

/// Paint the notes page: the one sentence, the rows the store answered with,
/// the selected note's fields, and the editor kept in step with the selection.
fn fill_notes(ctx: &Ctx, page: &gtk4::Box) -> bool {
    let held = crate::connectors::notes_snapshot();
    // Opening the page in a fresh process has read nothing yet. Start the
    // store read here, once, so the page shows the notebook rather than an
    // unread state -- and so a store failure reaches the sentence and the
    // list instead of waiting for a press the reader may never make.
    if !held.loaded
        && !held.busy
        && held.error.is_none()
        && !NOTES_AUTO_READ.swap(true, std::sync::atomic::Ordering::SeqCst)
    {
        let mut busy = held;
        busy.busy = true;
        crate::connectors::notes_cache(busy);
        connector_work(
            ctx,
            page,
            || {
                crate::connectors::read_notes();
            },
            fill_notes,
        );
        return true;
    }
    let held = crate::connectors::notes_snapshot();
    if let Some(status) = find_widget(page.upcast_ref(), "notes-status")
        .and_then(|widget| widget.downcast::<gtk4::Label>().ok())
    {
        status.set_label(&crate::connectors::notes_sentence(&held));
    }
    if let Some(head) = find_widget(page.upcast_ref(), "notes-detail-head")
        .and_then(|widget| widget.downcast::<gtk4::Label>().ok())
    {
        head.set_label(&crate::connectors::note_detail_sentence(&held));
    }
    if let Some(title) = find_widget(page.upcast_ref(), "notes-note-title")
        .and_then(|widget| widget.downcast::<gtk4::Label>().ok())
    {
        let text = held
            .selected
            .as_ref()
            .map(|note| note.title.clone())
            .unwrap_or_default();
        title.set_label(&text);
        title.set_visible(!text.is_empty());
    }
    if let Some(body) = find_widget(page.upcast_ref(), "notes-note-body")
        .and_then(|widget| widget.downcast::<gtk4::Label>().ok())
    {
        let text = held
            .selected
            .as_ref()
            .map(|note| note.body.clone())
            .unwrap_or_default();
        body.set_label(&text);
        body.set_visible(!text.is_empty());
    }
    // The editor follows the selection only when it changed; a repaint from an
    // arm press or a read does not discard the reader's typing.
    let selected_id = held.selected.as_ref().map(|note| note.id);
    if notes_editor_id() != selected_id {
        if let Some(note) = &held.selected {
            if let Some(entry) = find_widget(page.upcast_ref(), "notes-title")
                .and_then(|widget| widget.downcast::<gtk4::Entry>().ok())
            {
                entry.set_text(&note.title);
            }
            set_connector_body_text(page, "notes-body-view", &note.body);
        }
        set_notes_editor_id(selected_id);
    }
    let Some(list) = named_list(page, "notes-list") else {
        return true;
    };
    clear_list(&list);
    if held.rows.is_empty() {
        let note = if held.busy {
            "Reading your notes…"
        } else if held.error.is_some() {
            "Nothing to show: the notes read did not answer."
        } else if !held.loaded {
            "No notes read yet."
        } else {
            "No notes yet. Write the first one above."
        };
        empty_note(&list, note);
        return true;
    }
    for row in &held.rows {
        let line = gtk4::Box::new(gtk4::Orientation::Vertical, 2);
        let name = gtk4::Label::new(Some(&row.title));
        name.set_halign(gtk4::Align::Start);
        name.set_wrap(true);
        line.append(&name);
        let preview = if row.preview.is_empty() {
            format!("{} · empty", row.updated)
        } else {
            format!("{} · {}", row.updated, row.preview)
        };
        let meta = gtk4::Label::new(Some(&preview));
        meta.set_halign(gtk4::Align::Start);
        meta.add_css_class("dim-label");
        line.append(&meta);
        // A row opens its own note from the worker, and the open does the
        // disk read; the press itself does no I/O.
        let button = gtk4::Button::new();
        button.add_css_class("flat");
        button.set_halign(gtk4::Align::Fill);
        button.set_child(Some(&line));
        let id = row.id;
        let ctx_for_row = ctx.clone();
        let page_for_row = page.downgrade();
        button.connect_clicked(move |_| {
            let Some(page) = page_for_row.upgrade() else {
                return;
            };
            do_notes_open(&ctx_for_row, &page, id);
        });
        let wrap = gtk4::ListBoxRow::new();
        wrap.set_child(Some(&button));
        list.append(&wrap);
    }
    true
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

/// The update, sign-in and first-run surfaces' own words, shared with their
/// pages so a page cannot describe the same step differently from the window
/// that still draws it.
pub(crate) const UPDATE_CHECK_LABEL: &str = "Check for updates";
pub(crate) const UPDATE_DOWNLOAD_LABEL: &str = "Download update";
pub(crate) const UPDATE_RESTART_LABEL: &str = "Restart to update";
pub(crate) const UPDATE_NOT_APPIMAGE: &str =
    "This copy updates through its own channel (store or checkout), not here.";
pub(crate) const UPDATE_ROLLING: &str = "Updates come from the rolling AppImage release.";
/// The check's running status and the sentence a second press gets instead.
/// One copy each, so the paint that decides what the card offers and the
/// refusal it may show cannot drift apart.
const CHECKING_STATUS: &str = "Checking for updates…";
const CHECK_REFUSAL: &str = "An update check is already running.";
/// The whole check answers within this. The fetch has its own timeouts, but a
/// name lookup or a peer that accepts the connection and never speaks can sit
/// outside them; the cards must report something either way, so the busy step
/// is bounded here rather than by whatever the network does.
const CHECK_DEADLINE: std::time::Duration = std::time::Duration::from_secs(45);
const CHECK_TIMEOUT_STATUS: &str =
    "Update check failed: the feed did not answer within 45 seconds.";
pub(crate) const SIGNIN_TITLE: &str = "Sign in to Muse";
pub(crate) const SIGNIN_HINT: &str = "The app finds your Python automatically; pick a private session folder. The app's own folder already qualifies.";
pub(crate) const SIGNIN_CONSENT: &str =
    "I approve this app using my Muse session from this folder.";
pub(crate) const SIGNIN_CONNECT: &str = "Connect";
pub(crate) const SIGNIN_BROWSER: &str = "Sign in with browser";
pub(crate) const SIGNIN_CANCEL: &str = "Cancel sign-in";
pub(crate) const SIGNIN_CHOOSE: &str = "Choose a session folder…";
pub(crate) const FIRST_RUN_HEAD: &str = "Performing first-run setup";
pub(crate) const FIRST_RUN_SUB: &str = "This may take a few moments.";

/// The two update presses, for a page that has no native card of its own to
/// repaint. They are [`do_check`] and [`do_update_action`] -- the same functions
/// the panel's buttons call -- so the page cannot run a second updater, and one
/// busy flag refuses both surfaces the same way.
pub(crate) fn update_press_routes(
    ctx: Ctx,
) -> (crate::webui::WebUpdateCheck, crate::webui::WebUpdateInstall) {
    let check_ctx = ctx.clone();
    let check =
        std::rc::Rc::new(move || do_check(&check_ctx, None)) as crate::webui::WebUpdateCheck;
    let install_ctx = ctx;
    let install = std::rc::Rc::new(move || do_update_action(&install_ctx, None))
        as crate::webui::WebUpdateInstall;
    (check, install)
}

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

impl HeldSignin {
    /// The form's own starting state: what the app detects and where it would
    /// save, so a page opens on the same defaults as the native form.
    pub(crate) fn opening() -> Self {
        Self {
            python: super::session::detect_python()
                .map(|path| path.display().to_string())
                .unwrap_or_default(),
            folder: super::session::account_dir()
                .map(|path| path.display().to_string())
                .unwrap_or_default(),
            consent: false,
            status: String::new(),
            error: String::new(),
            browser_open: false,
            title: SIGNIN_TITLE.to_owned(),
            hint: SIGNIN_HINT.to_owned(),
            consent_sentence: SIGNIN_CONSENT.to_owned(),
            connect_label: SIGNIN_CONNECT.to_owned(),
            browser_label: SIGNIN_BROWSER.to_owned(),
            cancel_label: SIGNIN_CANCEL.to_owned(),
            choose_label: SIGNIN_CHOOSE.to_owned(),
        }
    }
}

thread_local! {
    static SIGNIN_STORE: std::cell::RefCell<HeldSignin> =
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
fn sign_out_in(dir: &std::path::Path) -> Result<(), String> {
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
    static FIRST_RUN_STORE: std::cell::RefCell<HeldFirstRun> =
        std::cell::RefCell::new(HeldFirstRun::default());
}

pub(crate) fn first_run_snapshot() -> HeldFirstRun {
    FIRST_RUN_STORE.with(|store| store.borrow().clone())
}

pub(crate) fn first_run_cache(view: HeldFirstRun) {
    FIRST_RUN_STORE.with(|store| *store.borrow_mut() = view);
}

/// The first-run step as the modal shows it: the same two sentences, and
/// `done` once the setup returned.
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
    static LOCALHOST_STORE: std::cell::RefCell<HeldLocalHost> =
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

/// One policy row on the settings page: the service's own label and value,
/// plus the flip the chat panel offers for it. The page is read-only, so the
/// flip is named and never offered -- the words travel as data.
#[derive(Clone, Debug, Default, PartialEq, serde::Serialize)]
pub(crate) struct PolicyRowView {
    pub label: String,
    pub value: String,
    pub flip: Option<String>,
}

/// The policy projection the settings page carries: what the chat panel last
/// read, with the connector names whose grants can be reset there.
#[derive(Clone, Debug, Default, PartialEq, serde::Serialize)]
pub(crate) struct PolicyView {
    pub loaded: bool,
    pub rows: Vec<PolicyRowView>,
    pub connectors: Vec<String>,
    pub withheld: u64,
    pub note: Option<String>,
}

/// The saved account link as the settings page shows it. Paths only: the
/// session jar's contents never reach a page.
#[derive(Clone, Debug, Default, serde::Serialize)]
pub(crate) struct LinkView {
    pub linked: bool,
    pub interpreter: String,
    pub session_folder: String,
}

/// The updater's last state as the settings page shows it. The controls that
/// write carry the native card's own labels, so the page offers the press the
/// window offers, word for word.
#[derive(Clone, Debug, Default, PartialEq, serde::Serialize)]
pub(crate) struct UpdatesView {
    pub appimage: bool,
    pub status: String,
    pub busy: bool,
    /// Whether a verified download is waiting: the action becomes Restart.
    pub staged: bool,
    pub check_label: String,
    pub action_label: Option<String>,
}

/// The Settings page as the web view opens it: three things the page cannot
/// read on its own, each already held by the native side.
#[derive(Clone, Debug, Default, serde::Serialize)]
pub(crate) struct HeldSettings {
    pub link: LinkView,
    pub updates: UpdatesView,
    pub policy: PolicyView,
    /// The voice picker's held inventory: read-only, so the page names voices
    /// without ever selecting one.
    pub voices: HeldVoices,
    /// The sentence the four route-less panes print, so both surfaces say the
    /// service's reason in the same words
    pub pane_note: String,
    /// The Freebuff card's explanation, worded once in `freebuff::CARD_NOTE`:
    /// the native card and the shell print the same string.
    pub freebuff_note: String,
    /// The two small handoffs' words and address, worded once in
    /// `handoffs`: Settings prints the same strings the command answers with.
    pub extension_title: String,
    pub extension_note: String,
    pub extension_url: String,
    pub invite_note: String,
}

thread_local! {
    static SETTINGS_UPDATES: std::cell::RefCell<UpdatesView> =
        std::cell::RefCell::new(UpdatesView::default());
    static SETTINGS_POLICY: std::cell::RefCell<PolicyView> =
        std::cell::RefCell::new(PolicyView::default());
    /// The updater's state where the app keeps it. The Settings page reads this
    /// projection when it exists, so a page opened in the shell window -- which
    /// has no native card to paint -- still offers the check, the download and
    /// the restart instead of an empty section.
    static UPDATES_SOURCE: std::cell::RefCell<
        Option<std::rc::Rc<std::cell::RefCell<super::update::UpdateCheck>>>,
    > = const { std::cell::RefCell::new(None) };
}

/// Hold the updater's state for the Settings page to read. Called where the app
/// builds its panel, once per process, so both window paths answer from the
/// same state the update presses change.
pub(crate) fn hold_updates(source: std::rc::Rc<std::cell::RefCell<super::update::UpdateCheck>>) {
    UPDATES_SOURCE.with(|slot| *slot.borrow_mut() = Some(source));
}

/// The settings surface as the web view opens it: the link this clone saved,
/// the updater's last answer, and the policy the chat panel last read. The
/// link is read now (it is one small file); the other two come from their own
/// paints, so the page never claims a read the app has not made.
pub(crate) fn settings_snapshot() -> HeldSettings {
    let link = match super::session::load_saved_link() {
        Some(link) => LinkView {
            linked: true,
            interpreter: link.python.display().to_string(),
            session_folder: link.config_dir.display().to_string(),
        },
        None => LinkView::default(),
    };
    // The live updater state when the app has one: a page that opens before
    // any paint -- the shell window's Settings -- offers the presses the app
    // can actually take. The last paint is the fallback for a clone that never
    // built a panel.
    let updates = UPDATES_SOURCE
        .with(|slot| {
            slot.borrow().as_ref().map(|source| {
                updates_view_from(&source.borrow(), super::update::running_as_appimage())
            })
        })
        .unwrap_or_else(|| SETTINGS_UPDATES.with(|store| store.borrow().clone()));
    HeldSettings {
        link,
        updates,
        policy: SETTINGS_POLICY.with(|store| store.borrow().clone()),
        voices: voices_snapshot(),
        pane_note: SETTINGS_PANE_NO_ROUTE.to_owned(),
        freebuff_note: crate::freebuff::CARD_NOTE.to_owned(),
        extension_title: crate::handoffs::EXTENSION_TITLE.to_owned(),
        extension_note: crate::handoffs::EXTENSION_NOTE.to_owned(),
        extension_url: crate::handoffs::EXTENSION_URL.to_owned(),
        invite_note: crate::handoffs::INVITE_NOTE.to_owned(),
    }
}

/// Hold the updater's state beside the panel that paints it, so the page and
/// the native section read the same answer. Say whether it changed: a repaint
/// that carries the same answer, such as a visit to Settings, must not nudge a
/// page that already shows it.
pub(crate) fn settings_updates_cache(view: UpdatesView) -> bool {
    SETTINGS_UPDATES.with(|store| {
        let mut store = store.borrow_mut();
        if *store == view {
            return false;
        }
        *store = view;
        true
    })
}

/// Hold the policy the chat panel just painted. `flip` is the panel's own
/// table of accepted flips, so the page names exactly what a press there
/// would offer.
pub(crate) fn held_policy_from(
    policy: &muse_account::PolicySettings,
    flip: impl Fn(&str, &str) -> Option<String>,
) -> PolicyView {
    PolicyView {
        loaded: true,
        rows: policy
            .entries
            .iter()
            .map(|entry| PolicyRowView {
                label: entry.label.clone(),
                value: entry.value.clone(),
                flip: flip(&entry.label, &entry.value),
            })
            .collect(),
        connectors: policy.connectors.clone(),
        withheld: policy.withheld,
        note: None,
    }
}

/// Hold a policy projection, including the link-first and failed states the
/// panel paints instead of a read.
/// Replace the projection and say whether it changed: a repaint that paints
/// the same policy again must not nudge a page that already shows it.
pub(crate) fn settings_policy_cache(view: PolicyView) -> bool {
    SETTINGS_POLICY.with(|store| {
        let mut store = store.borrow_mut();
        if *store == view {
            return false;
        }
        *store = view;
        true
    })
}

/// Project one search listing into the page's rows, with the native wording.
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
    static FEED_STORE: std::cell::RefCell<HeldFeed> =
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
fn cache_feed_for_web(listing: &muse_account::ServiceListing) {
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
    static TASK_STORE: std::cell::RefCell<HeldTasks> =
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
fn local_task_rows() -> Vec<TaskRow> {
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

/// Paint the library from held rows: tab bar, Spaces and Recent
/// sections on All, flat rows under a filter. The tab and query ride
/// in so every repaint is one call.
fn paint_library(
    ctx: &Ctx,
    list: &gtk4::ListBox,
    tabs: &gtk4::Box,
    entry: &gtk4::Entry,
    artifacts: &[ArtifactSummary],
    tab: &str,
    query: &str,
) {
    // A repaint disarms: the confirm a reader was looking at belongs to the
    // rows they were looking at.
    unshare_forget();
    space_delete_forget();
    saved_delete_forget();
    clear_list(list);
    while let Some(child) = tabs.first_child() {
        tabs.remove(&child);
    }
    for name in library_tabs(artifacts) {
        let button = gtk4::Button::with_label(&name);
        button.add_css_class("flat");
        if name == tab {
            button.add_css_class("muse-filter-active");
        }
        let ctx_inner = ctx.clone();
        let list_inner = list.clone();
        let tabs_inner = tabs.clone();
        let entry_inner = entry.clone();
        let artifacts_inner = artifacts.to_vec();
        let name_inner = name.clone();
        button.connect_clicked(move |_| {
            let query = entry_inner.text().to_string();
            paint_library(
                &ctx_inner,
                &list_inner,
                &tabs_inner,
                &entry_inner,
                &artifacts_inner,
                &name_inner,
                &query,
            );
        });
        tabs.append(&button);
    }
    let spaces: Vec<&ArtifactSummary> = artifacts
        .iter()
        .filter(|artifact| library_visible(artifact, tab, query))
        .filter(|artifact| artifact.target_kind.as_deref() == Some("space"))
        .collect();
    let files: Vec<&ArtifactSummary> = artifacts
        .iter()
        .filter(|artifact| library_visible(artifact, tab, query))
        .filter(|artifact| artifact.target_kind.as_deref() != Some("space"))
        .collect();
    if tab == "All" {
        if !spaces.is_empty() {
            let head = gtk4::Label::new(Some("Spaces"));
            head.set_halign(gtk4::Align::Start);
            head.add_css_class("muse-section");
            list.append(&head);
        }
        for artifact in &spaces {
            list.append(&space_row(ctx, artifact, list));
        }
        if !files.is_empty() {
            let head = gtk4::Label::new(Some("Recent"));
            head.set_halign(gtk4::Align::Start);
            head.add_css_class("muse-section");
            list.append(&head);
        }
        for artifact in &files {
            list.append(&file_row(ctx, artifact));
        }
    } else {
        for artifact in spaces.iter().chain(files.iter()) {
            if artifact.target_kind.as_deref() == Some("space") {
                list.append(&space_row(ctx, artifact, list));
            } else {
                list.append(&file_row(ctx, artifact));
            }
        }
    }
    if spaces.is_empty() && files.is_empty() {
        empty_note(list, "Nothing here yet.");
    }
}

/// One space row: title plus recency, with the writes the protocol offers.
/// Export reports what came back; unshare and delete report acceptance, and
/// both are gated by one armed press. Open is omitted: its mechanism was
/// never observed.
/// The word and tooltip one row's unshare press wears for the app's arm. One
/// row at a time: a press that arms a new row must take the word off the old
/// one, or two rows would both claim the confirmation.
fn unshare_words(armed: Option<&str>, slug: &str) -> (&'static str, Option<&'static str>) {
    if armed == Some(slug) {
        ("Confirm unshare", Some("Press again to unshare"))
    } else {
        ("Unshare", None)
    }
}

/// The delete press's word and tooltip, on the same one-row rule.
fn delete_words(armed: Option<&str>, slug: &str) -> (&'static str, Option<&'static str>) {
    if armed == Some(slug) {
        ("Confirm delete", Some("Press again to delete this space"))
    } else {
        ("Delete space", None)
    }
}

/// The saved row's delete press's word and tooltip, on the same one-row rule.
fn saved_delete_words(armed: Option<&str>, slug: &str) -> (&'static str, Option<&'static str>) {
    if armed == Some(slug) {
        (
            "Confirm remove",
            Some("Press again to remove this saved space"),
        )
    } else {
        ("Remove saved", None)
    }
}

/// Repaint every named arm button in the listing from the app's own arm. A
/// press is the only thing that moves an arm without a repaint, so each press
/// calls this; rows name their buttons `<kind>:<slug>` where they are built.
fn sync_arms(
    list: &gtk4::ListBox,
    prefix: &str,
    armed: Option<String>,
    words: fn(Option<&str>, &str) -> (&'static str, Option<&'static str>),
) {
    let mut row = list.first_child();
    while let Some(row_widget) = row {
        row = row_widget.next_sibling();
        let Some(line) = row_widget.first_child() else {
            continue;
        };
        let mut widget = line.first_child();
        while let Some(entry) = widget {
            widget = entry.next_sibling();
            let name = entry.widget_name();
            let Some(slug) = name.as_str().strip_prefix(prefix) else {
                continue;
            };
            let Ok(button) = entry.downcast::<gtk4::Button>() else {
                continue;
            };
            let (label, tip) = words(armed.as_deref(), slug);
            button.set_label(label);
            button.set_tooltip_text(tip);
        }
    }
}

/// Every arm in the listing, from the app's state: both writes live on the
/// same rows, and a press of either can move only its own arm.
pub(crate) fn sync_space_arms(list: &gtk4::ListBox) {
    sync_arms(list, "unshare:", unshare_armed(), unshare_words);
    sync_arms(list, "delete:", space_delete_armed(), delete_words);
    sync_arms(
        list,
        "saved-delete:",
        saved_delete_armed(),
        saved_delete_words,
    );
}

fn space_row(ctx: &Ctx, artifact: &ArtifactSummary, list: &gtk4::ListBox) -> gtk4::ListBoxRow {
    let row = gtk4::ListBoxRow::new();
    let line = gtk4::Box::new(gtk4::Orientation::Horizontal, 10);
    let words = gtk4::Box::new(gtk4::Orientation::Vertical, 2);
    let title = gtk4::Label::new(None);
    title.set_markup(&format!(
        "<b>{}</b>",
        super::chat::render_markup(&artifact.title)
            .replace("<br/>", " ")
            .replace("<br>", " ")
    ));
    title.set_wrap(true);
    title.set_xalign(0.0);
    title.set_hexpand(true);
    words.append(&title);
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|span| span.as_secs() as i64)
        .unwrap_or(0);
    let mut meta = vec!["Space".to_owned()];
    let when = relative_time_ms(artifact.updated_at_ms, now);
    if !when.is_empty() {
        meta.push(when);
    }
    let sub = gtk4::Label::new(Some(&meta.join(" · ")));
    sub.set_xalign(0.0);
    sub.add_css_class("dim-label");
    words.append(&sub);
    line.append(&words);
    let spacer = gtk4::Box::new(gtk4::Orientation::Horizontal, 0);
    spacer.set_hexpand(true);
    line.append(&spacer);
    let export = gtk4::Button::with_label("Export");
    export.add_css_class("flat");
    export.set_valign(gtk4::Align::Start);
    line.append(&export);
    // The listing names which spaces may be shared; the service
    // decides anyway, so a row without the bit offers no button.
    // "cloudflare" is the share_type the service named itself on
    // a wrong value, sent on both presses of the round-trip.
    let share: Option<gtk4::Button> = artifact.can_share.then(|| {
        let share = gtk4::Button::with_label("Share");
        share.add_css_class("flat");
        share.set_valign(gtk4::Align::Start);
        share
    });
    if let Some(share) = share.as_ref() {
        line.append(share);
    }
    // One armed press: the first press arms this row and sends nothing, the
    // second sends the path-only DELETE. A row painted while armed says so,
    // because the label comes from the app's own arm rather than a local flag.
    let slug_row = artifact.slug.as_deref().unwrap_or("");
    let (unshare_label, unshare_tip) = unshare_words(unshare_armed().as_deref(), slug_row);
    let unshare = gtk4::Button::with_label(unshare_label);
    unshare.set_tooltip_text(unshare_tip);
    if let Some(slug) = &artifact.slug {
        // Named so a press can repaint every row's word from the one arm.
        unshare.set_widget_name(&format!("unshare:{slug}"));
    }
    unshare.add_css_class("flat");
    unshare.add_css_class("muse-danger");
    unshare.set_valign(gtk4::Align::Start);
    line.append(&unshare);
    let (delete_label, delete_tip) = delete_words(space_delete_armed().as_deref(), slug_row);
    let delete = gtk4::Button::with_label(delete_label);
    delete.set_tooltip_text(delete_tip);
    if let Some(slug) = &artifact.slug {
        delete.set_widget_name(&format!("delete:{slug}"));
    }
    delete.add_css_class("flat");
    delete.add_css_class("muse-danger");
    delete.set_valign(gtk4::Align::Start);
    line.append(&delete);
    let save = gtk4::Button::with_label("Save");
    save.add_css_class("flat");
    save.set_valign(gtk4::Align::Start);
    if let Some(slug) = &artifact.slug {
        save.set_widget_name(&format!("save:{slug}"));
    }
    line.append(&save);
    let share_status = gtk4::Button::with_label("Share status");
    share_status.add_css_class("flat");
    share_status.set_valign(gtk4::Align::Start);
    if let Some(slug) = &artifact.slug {
        share_status.set_widget_name(&format!("share-status:{slug}"));
    }
    line.append(&share_status);
    connect_space_share_status(&share_status, ctx, &line, artifact);
    let share_review = gtk4::Button::with_label("Share review");
    share_review.add_css_class("flat");
    share_review.set_valign(gtk4::Align::Start);
    if let Some(slug) = &artifact.slug {
        share_review.set_widget_name(&format!("share-review:{slug}"));
    }
    line.append(&share_review);
    connect_space_share_review(&share_review, ctx, &line, artifact);
    let cvm_render = gtk4::Button::with_label("Preview runtime");
    cvm_render.add_css_class("flat");
    cvm_render.set_valign(gtk4::Align::Start);
    if let Some(slug) = &artifact.slug {
        cvm_render.set_widget_name(&format!("cvm-render:{slug}"));
    }
    line.append(&cvm_render);
    connect_space_cvm_render(&cvm_render, ctx, &line, artifact);
    let fix_share = gtk4::Button::with_label("Fix share");
    fix_share.add_css_class("flat");
    fix_share.set_valign(gtk4::Align::Start);
    if let Some(slug) = &artifact.slug {
        fix_share.set_widget_name(&format!("fix-share:{slug}"));
    }
    line.append(&fix_share);
    connect_space_share_fix(&fix_share, ctx, &line, artifact);
    // Removing from saved is the saved-space route, not `spaces.delete`:
    // only a row the listing marked saved wears it, so the two deletes
    // can never be aimed at each other's space.
    let saved_delete: Option<gtk4::Button> = artifact.saved_space.then(|| {
        let (label, tip) = saved_delete_words(saved_delete_armed().as_deref(), slug_row);
        let button = gtk4::Button::with_label(label);
        button.set_tooltip_text(tip);
        if let Some(slug) = &artifact.slug {
            button.set_widget_name(&format!("saved-delete:{slug}"));
        }
        button.add_css_class("flat");
        button.add_css_class("muse-danger");
        button.set_valign(gtk4::Align::Start);
        button
    });
    if let Some(button) = saved_delete.as_ref() {
        line.append(button);
    }
    connect_space_delete(&delete, ctx, list, &line, artifact);
    connect_space_save(&save, ctx, &line, artifact);
    if let Some(button) = saved_delete.as_ref() {
        connect_space_saved_delete(button, ctx, list, &line, artifact);
    }
    row.set_child(Some(&line));
    let slug = artifact.slug.clone();
    let name = artifact.title.clone();
    {
        let ctx = ctx.clone();
        let line_inner = line.clone();
        let slug_inner = slug.clone();
        let name_inner = name.clone();
        export.connect_clicked(move |_| {
            let Some(slug) = slug_inner.clone() else {
                line_inner.append(&card_note("This space carries no handle."));
                return;
            };
            let Some(chat) = ctx.chat.upgrade() else {
                return;
            };
            let Some(client) = chat.client_handle() else {
                line_inner.append(&card_note("Link your account first."));
                return;
            };
            let line_for_done = line_inner.clone();
            let name_for_done = name_inner.clone();
            super::app::dispatch(
                &chat,
                move || client.space_export(&slug),
                move |chat, answer| {
                    match answer {
                        Ok(exported) => {
                            show_export_dialog(&line_for_done, &name_for_done, &exported);
                        }
                        Err(error) => {
                            line_for_done.append(&card_note(&format!("Export failed: {error}")));
                        }
                    }
                    let _ = chat;
                },
            );
        });
    }
    if let Some(share) = share.clone() {
        let ctx = ctx.clone();
        let line_inner = line.clone();
        let slug_inner = slug.clone();
        share.connect_clicked(move |_| {
            let Some(slug) = slug_inner.clone() else {
                line_inner.append(&card_note("This space carries no handle."));
                return;
            };
            let Some(chat) = ctx.chat.upgrade() else {
                return;
            };
            let Some(client) = chat.client_handle() else {
                line_inner.append(&card_note("Link your account first."));
                return;
            };
            let line_for_done = line_inner.clone();
            let ctx_for_done = ctx.clone();
            super::app::dispatch(
                &chat,
                move || client.space_share(&slug, "cloudflare", None),
                move |chat, answer| {
                    match answer {
                        Ok(shared) if shared.accepted && shared.url.is_some() => {
                            line_for_done.append(&card_note(&format!(
                                "Published: {}",
                                shared.url.as_deref().unwrap_or("")
                            )));
                        }
                        Ok(shared) if shared.accepted && shared.needs_disclosure => {
                            show_share_confirm_dialog(&line_for_done, &ctx_for_done, &shared);
                        }
                        _ => {
                            line_for_done.append(&card_note(
                                "The service did not share it. Nothing changed.",
                            ));
                        }
                    }
                    let _ = chat;
                },
            );
        });
    }
    {
        let ctx = ctx.clone();
        let line_inner = line.clone();
        let list_inner = list.clone();
        unshare.connect_clicked(move |_| {
            let Some(slug) = slug.clone() else {
                line_inner.append(&card_note("This space carries no handle."));
                return;
            };
            let Some(chat) = ctx.chat.upgrade() else {
                return;
            };
            let Some(client) = chat.client_handle() else {
                line_inner.append(&card_note("Link your account first."));
                return;
            };
            // The gate, before anything leaves the app: the first press only
            // arms the row, and the second press on that same row is the
            // confirmation. Unsharing is not undoable from here.
            if !unshare_press(&slug) {
                // The arm moved to this row, so the row that held it before
                // cannot keep the confirmation's word.
                sync_space_arms(&list_inner);
                line_inner.append(&card_note(
                    "The space becomes private. Press Confirm unshare to send it.",
                ));
                return;
            }
            // The confirm spends the arm: every row goes back to "Unshare"
            // before the DELETE leaves, whatever its answer turns out to be.
            sync_space_arms(&list_inner);
            let line_for_done = line_inner.clone();
            let ctx_for_done = ctx.clone();
            super::app::dispatch(
                &chat,
                move || client.space_unshare(&slug),
                move |chat, answer| {
                    let accepted = answer.as_ref().map(|ok| ok.accepted).unwrap_or(false);
                    if accepted {
                        // Acceptance is not the change: the page is refilled
                        // from the service's listing again, so the row is what
                        // that read says it is.
                        show(&ctx_for_done, "library");
                    } else {
                        line_for_done.append(&card_note(
                            "The service did not unshare it. Nothing changed.",
                        ));
                    }
                    let _ = chat;
                },
            );
        });
    }
    row
}

/// The delete press: permanent, one armed press, then the listing read again
/// as the only proof the row is gone.
fn connect_space_delete(
    delete: &gtk4::Button,
    ctx: &Ctx,
    list: &gtk4::ListBox,
    line: &gtk4::Box,
    artifact: &ArtifactSummary,
) {
    let ctx = ctx.clone();
    let line_inner = line.clone();
    let slug = artifact.slug.clone();
    let list_inner = list.clone();
    delete.connect_clicked(move |_| {
        let Some(slug) = slug.clone() else {
            line_inner.append(&card_note("This space carries no handle."));
            return;
        };
        let Some(chat) = ctx.chat.upgrade() else {
            return;
        };
        let Some(client) = chat.client_handle() else {
            line_inner.append(&card_note("Link your account first."));
            return;
        };
        // Its own arm, on the same one-press rule: the first press sends
        // nothing, the second on this row is the confirmation.
        if !space_delete_press(&slug) {
            sync_space_arms(&list_inner);
            line_inner.append(&card_note(
                "Deleting the space is permanent. Press Confirm delete to send it.",
            ));
            return;
        }
        sync_space_arms(&list_inner);
        let line_for_done = line_inner.clone();
        let ctx_for_done = ctx.clone();
        super::app::dispatch(
            &chat,
            move || client.space_delete(&slug),
            move |chat, answer| {
                let accepted = answer.as_ref().map(|ok| ok.accepted).unwrap_or(false);
                if accepted {
                    // Acceptance is not the change: the page is refilled from
                    // the service's listing again, and the row is gone from
                    // it or still there exactly as that read says.
                    show(&ctx_for_done, "library");
                } else {
                    line_for_done.append(&card_note(
                        "The service did not delete it. Nothing changed.",
                    ));
                }
                let _ = chat;
            },
        );
    });
}

/// Save one space, once. One press, one path-only POST; the row is saved
/// or the service's refusal is the answer, and the listing read again
/// after acceptance is what proves the row appeared.
fn connect_space_save(
    save: &gtk4::Button,
    ctx: &Ctx,
    line: &gtk4::Box,
    artifact: &ArtifactSummary,
) {
    let ctx = ctx.clone();
    let line_inner = line.clone();
    let slug = artifact.slug.clone();
    save.connect_clicked(move |_| {
        let Some(slug) = slug.clone() else {
            line_inner.append(&card_note("This space carries no handle."));
            return;
        };
        let Some(chat) = ctx.chat.upgrade() else {
            return;
        };
        record_space_write(SpaceWrite::Save { slug: slug.clone() });
        let Some(client) = chat.client_handle() else {
            line_inner.append(&card_note("Link your account first."));
            return;
        };
        let line_for_done = line_inner.clone();
        let ctx_for_done = ctx.clone();
        super::app::dispatch(
            &chat,
            move || client.space_save(&slug),
            move |chat, answer| {
                let accepted = answer.as_ref().map(|ok| ok.accepted).unwrap_or(false);
                if accepted {
                    show(&ctx_for_done, "library");
                } else {
                    line_for_done
                        .append(&card_note("The service did not save it. Nothing changed."));
                }
                let _ = chat;
            },
        );
    });
}

/// Remove one saved space, once, behind the same armed press the other
/// destructive rows use. Its own arm, spent only by a second press on the
/// same saved row.
fn connect_space_saved_delete(
    button: &gtk4::Button,
    ctx: &Ctx,
    list: &gtk4::ListBox,
    line: &gtk4::Box,
    artifact: &ArtifactSummary,
) {
    let ctx = ctx.clone();
    let line_inner = line.clone();
    let slug = artifact.slug.clone();
    let list_inner = list.clone();
    button.connect_clicked(move |_| {
        let Some(slug) = slug.clone() else {
            line_inner.append(&card_note("This space carries no handle."));
            return;
        };
        let Some(chat) = ctx.chat.upgrade() else {
            return;
        };
        if !saved_delete_press(&slug) {
            sync_space_arms(&list_inner);
            line_inner.append(&card_note(
                "Removing the saved space is permanent. Press Confirm remove to send it.",
            ));
            return;
        }
        sync_space_arms(&list_inner);
        record_space_write(SpaceWrite::SavedDelete { slug: slug.clone() });
        let Some(client) = chat.client_handle() else {
            line_inner.append(&card_note("Link your account first."));
            return;
        };
        let line_for_done = line_inner.clone();
        let ctx_for_done = ctx.clone();
        super::app::dispatch(
            &chat,
            move || client.space_saved_delete(&slug),
            move |chat, answer| {
                let accepted = answer.as_ref().map(|ok| ok.accepted).unwrap_or(false);
                if accepted {
                    show(&ctx_for_done, "library");
                } else {
                    line_for_done.append(&card_note(
                        "The service did not remove it. Nothing changed.",
                    ));
                }
                let _ = chat;
            },
        );
    });
}

/// The export result, read-only: what came back and how big, with the
/// page text capped and the cap stated.
fn show_export_dialog(line: &gtk4::Box, name: &str, exported: &muse_account::SpaceExportAnswer) {
    let parent = line
        .root()
        .and_then(|root| root.downcast::<gtk4::Window>().ok());
    space_preview_window(name, exported, parent.as_ref());
}

/// A space's exported HTML in its own window: the native row's Export and the
/// web page's Open both land here, so the two windows preview one space the
/// same way. The parent is the dialog's transient owner when the native row
/// asked; the web page's press has none, because it is not a GTK widget.
pub(crate) fn space_preview_window(
    name: &str,
    exported: &muse_account::SpaceExportAnswer,
    parent: Option<&gtk4::Window>,
) {
    let window = gtk4::Window::new();
    window.set_modal(true);
    window.set_default_size(560, -1);
    window.set_title(Some(name));
    if let Some(root) = parent {
        window.set_transient_for(Some(root));
    }
    let body = gtk4::Box::new(gtk4::Orientation::Vertical, 12);
    body.set_margin_start(24);
    body.set_margin_end(24);
    body.set_margin_top(20);
    body.set_margin_bottom(20);
    let head = gtk4::Label::new(Some(&format!(
        "{} · {} bytes",
        exported.format, exported.size
    )));
    head.set_xalign(0.0);
    head.add_css_class("title-4");
    body.append(&head);
    if let Some(html) = exported.html.as_deref() {
        const LIMIT: usize = 4000;
        let shown = html.chars().take(LIMIT).collect::<String>();
        let words = gtk4::Label::new(Some(&shown));
        words.set_wrap(true);
        words.set_xalign(0.0);
        words.set_selectable(true);
        body.append(&words);
        if html.chars().count() > LIMIT {
            let capped =
                gtk4::Label::new(Some(&format!("…(showing the first {LIMIT} characters)")));
            capped.set_xalign(0.0);
            capped.add_css_class("dim-label");
            body.append(&capped);
        }
    }
    let close = gtk4::Button::with_label("Close");
    close.add_css_class("muse-cta");
    body.append(&close);
    window.set_child(Some(&body));
    {
        let window = window.clone();
        close.connect_clicked(move |_| {
            window.close();
        });
    }
    window.present();
}

/// The Publish round-trip behind a space row's Share button: the
/// service answered the first press with the disclosure the reader
/// must accept instead of a link. The summary and flag names are
/// the service's own words about what publishing exposes; Publish
/// hands the confirmation object back verbatim and Cancel changes
/// nothing. The token inside is never display text.
fn show_share_confirm_dialog(line: &gtk4::Box, ctx: &Ctx, shared: &muse_account::SpaceShareAnswer) {
    let window = gtk4::Window::new();
    window.set_modal(true);
    window.set_default_size(480, -1);
    window.set_title(Some(&format!("Share {}", shared.slug)));
    if let Some(root) = line
        .root()
        .and_then(|root| root.downcast::<gtk4::Window>().ok())
    {
        window.set_transient_for(Some(&root));
    }
    let body = gtk4::Box::new(gtk4::Orientation::Vertical, 12);
    body.set_margin_start(24);
    body.set_margin_end(24);
    body.set_margin_top(20);
    body.set_margin_bottom(20);
    let head = gtk4::Label::new(Some("Before publishing, review what becomes public:"));
    head.set_xalign(0.0);
    head.add_css_class("title-4");
    body.append(&head);
    if let Some(summary) = shared.disclosure_summary.as_deref() {
        let words = gtk4::Label::new(Some(summary));
        words.set_wrap(true);
        words.set_xalign(0.0);
        body.append(&words);
    }
    for flag in shared.flag_names() {
        let item = gtk4::Label::new(Some(&format!("\u{2022} {flag}")));
        item.set_xalign(0.0);
        item.add_css_class("dim-label");
        body.append(&item);
    }
    let actions = gtk4::Box::new(gtk4::Orientation::Horizontal, 8);
    let publish = gtk4::Button::with_label("Publish");
    publish.add_css_class("muse-cta");
    let cancel = gtk4::Button::with_label("Cancel");
    actions.append(&publish);
    actions.append(&cancel);
    body.append(&actions);
    window.set_child(Some(&body));
    {
        let window = window.clone();
        cancel.connect_clicked(move |_| {
            window.close();
        });
    }
    {
        let window = window.clone();
        let line_for_done = line.clone();
        let ctx = ctx.clone();
        let slug = shared.slug.clone();
        let share_type = shared
            .share_type
            .clone()
            .unwrap_or_else(|| "cloudflare".to_owned());
        let confirmation = shared.disclosure_confirmation.clone();
        publish.connect_clicked(move |_| {
            let slug = slug.clone();
            let share_type = share_type.clone();
            let confirmation = confirmation.clone();
            let Some(chat) = ctx.chat.upgrade() else {
                return;
            };
            let Some(client) = chat.client_handle() else {
                line_for_done.append(&card_note("Link your account first."));
                return;
            };
            let window_for_done = window.clone();
            let line_for_done = line_for_done.clone();
            super::app::dispatch(
                &chat,
                move || client.space_share(&slug, &share_type, confirmation.clone()),
                move |chat, answer| {
                    window_for_done.close();
                    match answer {
                        Ok(shared) if shared.accepted && shared.url.is_some() => {
                            line_for_done.append(&card_note(&format!(
                                "Published: {}",
                                shared.url.as_deref().unwrap_or("")
                            )));
                        }
                        _ => {
                            line_for_done.append(&card_note(
                                "The service did not share it. Nothing changed.",
                            ));
                        }
                    }
                    let _ = chat;
                },
            );
        });
    }
    window.present();
}

/// One file row: title plus kind and recency, with the web's own ⋯
/// verbs, observed live in the user's session: pin or unpin, and
/// delete. Pin toggles through the live-probed artifacts.pin body;
/// delete asks first, then dispatches the live-probed fs.delete
/// body. Both re-read the Library on acceptance, so the row's new
/// state is proven, not assumed.
fn file_row(ctx: &Ctx, artifact: &ArtifactSummary) -> gtk4::ListBoxRow {
    let row = gtk4::ListBoxRow::new();
    let line = gtk4::Box::new(gtk4::Orientation::Horizontal, 10);
    let words = gtk4::Box::new(gtk4::Orientation::Vertical, 2);
    let title = gtk4::Label::new(None);
    title.set_markup(&format!(
        "<b>{}</b>",
        super::chat::render_markup(&artifact.title)
            .replace("<br/>", " ")
            .replace("<br>", " ")
    ));
    title.set_wrap(true);
    title.set_xalign(0.0);
    title.set_hexpand(true);
    words.append(&title);
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|span| span.as_secs() as i64)
        .unwrap_or(0);
    let meta = artifact_meta(artifact, now);
    if !meta.is_empty() {
        let sub = gtk4::Label::new(Some(&meta));
        sub.set_xalign(0.0);
        sub.add_css_class("dim-label");
        words.append(&sub);
    }
    line.append(&words);
    let spacer = gtk4::Box::new(gtk4::Orientation::Horizontal, 0);
    spacer.set_hexpand(true);
    line.append(&spacer);
    let more = gtk4::Button::with_label("⋯");
    more.add_css_class("flat");
    more.add_css_class("circular");
    more.set_valign(gtk4::Align::Start);
    describe(&more, "File options");
    line.append(&more);
    row.set_child(Some(&line));
    let popover = gtk4::Popover::new();
    popover.set_parent(&more);
    let menu = gtk4::Box::new(gtk4::Orientation::Vertical, 4);
    menu.set_margin_start(8);
    menu.set_margin_end(8);
    menu.set_margin_top(8);
    menu.set_margin_bottom(8);
    let pin_label = if artifact.pinned { "Unpin" } else { "Pin" };
    let pin_button = gtk4::Button::with_label(pin_label);
    pin_button.add_css_class("flat");
    menu.append(&pin_button);
    let delete_button = gtk4::Button::with_label("Delete");
    delete_button.add_css_class("flat");
    delete_button.add_css_class("muse-danger");
    menu.append(&delete_button);
    popover.set_child(Some(&menu));
    {
        let ctx = ctx.clone();
        let line_inner = line.clone();
        let popover_held = popover.clone();
        let artifact_ref = artifact.artifact_ref.clone();
        let pinned = artifact.pinned;
        pin_button.connect_clicked(move |_| {
            popover_held.popdown();
            if artifact_ref.is_empty() {
                line_inner.append(&card_note("This row carries no service reference."));
                return;
            };
            let Some(chat) = ctx.chat.upgrade() else {
                return;
            };
            let Some(client) = chat.client_handle() else {
                line_inner.append(&card_note("Link your account first."));
                return;
            };
            let line_for_done = line_inner.clone();
            let ctx_for_done = ctx.clone();
            super::app::dispatch(
                &chat,
                {
                    let client = client.clone();
                    let artifact_ref = artifact_ref.clone();
                    move || client.artifact_pin(&artifact_ref, !pinned)
                },
                move |chat, answer| {
                    let accepted = answer.as_ref().map(|ok| ok.accepted).unwrap_or(false);
                    if accepted {
                        show(&ctx_for_done, "library");
                    } else {
                        line_for_done.append(&card_note(
                            "The service did not change it. Nothing changed.",
                        ));
                    }
                    let _ = chat;
                },
            );
        });
    }
    {
        let ctx = ctx.clone();
        let line_inner = line.clone();
        let popover_held = popover.clone();
        let path = artifact.path.clone();
        let name = artifact.title.clone();
        delete_button.connect_clicked(move |_| {
            popover_held.popdown();
            let Some(path) = path.clone() else {
                line_inner.append(&card_note("This row carries no service path."));
                return;
            };
            let Some(chat) = ctx.chat.upgrade() else {
                return;
            };
            let Some(client) = chat.client_handle() else {
                line_inner.append(&card_note("Link your account first."));
                return;
            };
            let window = gtk4::Window::new();
            window.set_modal(true);
            window.set_default_size(420, -1);
            window.set_title(Some("Delete file"));
            if let Some(root) = line_inner
                .root()
                .and_then(|root| root.downcast::<gtk4::Window>().ok())
            {
                window.set_transient_for(Some(&root));
            }
            let body = gtk4::Box::new(gtk4::Orientation::Vertical, 12);
            body.set_margin_start(24);
            body.set_margin_end(24);
            body.set_margin_top(20);
            body.set_margin_bottom(20);
            let words = gtk4::Label::new(Some(&format!(
                "Delete “{}” from your library? This cannot be undone.",
                name
            )));
            words.set_wrap(true);
            words.set_xalign(0.0);
            body.append(&words);
            let buttons = gtk4::Box::new(gtk4::Orientation::Horizontal, 8);
            let cancel = gtk4::Button::with_label("Cancel");
            cancel.add_css_class("flat");
            buttons.append(&cancel);
            let confirm = gtk4::Button::with_label("Delete");
            confirm.add_css_class("muse-danger");
            buttons.append(&confirm);
            body.append(&buttons);
            window.set_child(Some(&body));
            {
                let window = window.clone();
                cancel.connect_clicked(move |_| {
                    window.close();
                });
            }
            {
                let window = window.clone();
                let line_for_done = line_inner.clone();
                let ctx_for_done = ctx.clone();
                confirm.connect_clicked(move |_| {
                    window.close();
                    let line_for_done = line_for_done.clone();
                    let ctx_for_done = ctx_for_done.clone();
                    super::app::dispatch(
                        &chat,
                        {
                            let client = client.clone();
                            let path = path.clone();
                            move || client.file_delete(&path)
                        },
                        move |chat, answer| {
                            let accepted = answer.as_ref().map(|ok| ok.accepted).unwrap_or(false);
                            if accepted {
                                show(&ctx_for_done, "library");
                            } else {
                                line_for_done.append(&card_note(
                                    "The service did not delete it. Nothing changed.",
                                ));
                            }
                            let _ = chat;
                        },
                    );
                });
            }
            window.present();
        });
    }
    more.connect_clicked(move |_| {
        popover.popup();
    });
    row
}

/// Repaint the library from held rows with the live tab and query:
/// the single path tab presses and Quick Open share.
fn repaint_library(ctx: &Ctx, page: &gtk4::Box, query: &str) {
    let (Some(list), Some(tabs), Some(entry)) = (
        named_list(page, "library-list"),
        find_widget(page.upcast_ref(), "library-tabs")
            .and_then(|widget| widget.downcast::<gtk4::Box>().ok()),
        find_widget(page.upcast_ref(), "library-search")
            .and_then(|widget| widget.downcast::<gtk4::Entry>().ok()),
    ) else {
        return;
    };
    let tab = active_tab(&tabs);
    let artifacts = ART_STORE.with(|store| store.borrow().clone());
    paint_library(ctx, &list, &tabs, &entry, &artifacts, &tab, query);
}

fn fill_library(ctx: &Ctx, page: &gtk4::Box) -> bool {
    let (Some(list), Some(tabs), Some(entry)) = (
        named_list(page, "library-list"),
        find_widget(page.upcast_ref(), "library-tabs")
            .and_then(|widget| widget.downcast::<gtk4::Box>().ok()),
        find_widget(page.upcast_ref(), "library-search")
            .and_then(|widget| widget.downcast::<gtk4::Entry>().ok()),
    ) else {
        return true;
    };
    // A fresh fill resets the view: stale queries against new rows
    // read as broken, never as empty.
    entry.set_text("");
    let Some(chat) = ctx.chat.upgrade() else {
        return true;
    };
    let ctx_owned = ctx.clone();
    fill_log("library", "visit", "");
    let ticket = match chat.page_begin(Op::Library) {
        Some(ticket) => ticket,
        None => {
            fill_log("library", "skip-no-ticket", "");
            return false;
        }
    };
    let Some(client) = chat.client_handle() else {
        chat.page_accept(&ticket);
        clear_list(&list);
        empty_note(&list, "Link your account first.");
        return true;
    };
    // Held by value so the answer closure can enable the web view's entry
    // point once a listing exists, without borrowing the page.
    let web_button = find_widget(page.upcast_ref(), "library-web")
        .and_then(|widget| widget.downcast::<gtk4::Button>().ok());
    clear_list(&list);
    let loading = gtk4::Label::new(Some("Loading the library…"));
    loading.add_css_class("dim-label");
    loading.set_xalign(0.0);
    list.append(&loading);
    dispatch(
        &chat,
        move || {
            let start = Instant::now();
            let listing = client.artifacts();
            let request_ms = start.elapsed().as_millis() as u64;
            listing.map(|listing| (listing, request_ms))
        },
        move |chat, answer| {
            if !chat.page_accept(&ticket) {
                fill_log("library", "stale-answer-dropped", "");
                return;
            }
            let Ok((listing, request_ms)) = answer else {
                // Errors read, never vanish: the page names the
                // failure so the reader isn't left guessing.
                if let Err(error) = answer {
                    fill_log("library", "failed", &format!("error=\"{error}\""));
                    listing_failure(&list, "Library", &error);
                }
                return;
            };
            ART_STORE.with(|store| {
                *store.borrow_mut() = listing.artifacts.clone();
            });
            ART_TOTAL.with(|total| total.set(listing.total_count));
            if let Some(button) = &web_button {
                button.set_sensitive(!listing.artifacts.is_empty() && crate::webui::available());
            }
            paint_library(
                &ctx_owned,
                &list,
                &tabs,
                &entry,
                &listing.artifacts,
                "All",
                "",
            );
            fill_log(
                "library",
                "painted",
                &format!("rows={} request_ms={request_ms}", listing.artifacts.len(),),
            );
        },
    );
    true
}

/// A thread row's day (`YYYY-MM-DD`) from its update stamp, when the
/// stamp carries one. Pure, so malformed stamps group as undated.
fn thread_day(updated_at: Option<&str>) -> Option<String> {
    let stamp = updated_at?;
    if stamp.len() >= 10 && stamp.as_bytes()[4] == b'-' && stamp.as_bytes()[7] == b'-' {
        Some(stamp.chars().take(10).collect())
    } else {
        None
    }
}

/// A thread row's clock time (`HH:MM`) from an ISO update stamp, when
/// the stamp carries one. The day itself lives in the group header.
fn thread_time(updated_at: Option<&str>) -> Option<String> {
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

/// A thread row's group header against the local today: Today,
/// Yesterday, the date itself for older days, Earlier when undated.
/// Reuses the panel's calendar buckets, so the two lists agree.
fn thread_group_label(updated_at: Option<&str>, today: &str) -> String {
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
fn thread_meta(snippet: Option<&str>, updated_at: Option<&str>) -> String {
    let snippet = snippet.map(str::trim).filter(|text| !text.is_empty());
    match (snippet, thread_time(updated_at)) {
        (Some(text), Some(time)) => format!("{text} · {time}"),
        (Some(text), None) => text.to_owned(),
        (None, Some(time)) => time,
        (None, None) => String::new(),
    }
}

/// Split the listing into side chats and the main list. Only an
/// explicit non-primary flag files a side chat; order within each
/// half follows the listing (pinned first from the caller).
fn split_side_chats(
    threads: Vec<muse_account::Thread>,
) -> (Vec<muse_account::Thread>, Vec<muse_account::Thread>) {
    let (side, main): (Vec<_>, Vec<_>) = threads.into_iter().partition(|thread| !thread.is_primary);
    (side, main)
}

/// A note inside a list: "No threads yet." and its friends. The label
/// is not a row, but the list wraps it in one, and that wrapper would
/// take the keyboard and draw the focus ring around the empty box --
/// which reads as a broken panel rather than an answer. Keeping it out
/// of the Tab order is right: nothing opens from it.
fn empty_note(list: &gtk4::ListBox, text: &str) {
    let note = gtk4::Label::new(Some(text));
    list.append(&note);
    if let Some(row) = note.parent().and_downcast::<gtk4::ListBoxRow>() {
        row.set_focusable(false);
    }
}

/// One thread row: title, unread badge, snippet and time, plus the
/// row menu (rename, pin, archive — and Open full chat on side rows).
/// Row selection navigates to Chat; the ⋯ button guards its press so
/// the menu never navigates away.
fn append_thread_row(
    ctx: &Ctx,
    list: &gtk4::ListBox,
    thread: &muse_account::Thread,
    open_full: bool,
) {
    let row = gtk4::ListBoxRow::new();
    row.set_widget_name(&format!("thread:{}", thread.session_id));
    let line = gtk4::Box::new(gtk4::Orientation::Horizontal, 10);
    let words = gtk4::Box::new(gtk4::Orientation::Vertical, 2);
    let title_row = gtk4::Box::new(gtk4::Orientation::Horizontal, 8);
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
    let label = gtk4::Label::new(Some(name.as_str()));
    label.set_xalign(0.0);
    label.set_hexpand(true);
    label.set_ellipsize(gtk4::pango::EllipsizeMode::End);
    title_row.append(&label);
    if thread.unread_count > 0 {
        let badge = gtk4::Label::new(Some(&format!("{}", thread.unread_count)));
        describe(&badge, &format!("{} unread", thread.unread_count));
        badge.add_css_class("muse-unread");
        title_row.append(&badge);
    }
    words.append(&title_row);
    let meta = thread_meta(thread.snippet.as_deref(), thread.updated_at.as_deref());
    if !meta.is_empty() {
        let sub = gtk4::Label::new(Some(&meta));
        sub.set_xalign(0.0);
        sub.set_ellipsize(gtk4::pango::EllipsizeMode::End);
        sub.add_css_class("dim-label");
        words.append(&sub);
    }
    line.append(&words);
    let more = gtk4::Button::with_label("⋯");
    more.add_css_class("flat");
    more.add_css_class("circular");
    more.set_valign(gtk4::Align::Start);
    describe(&more, "Thread options");
    line.append(&more);
    row.set_child(Some(&line));
    let popover = gtk4::Popover::new();
    popover.set_parent(&more);
    let menu = gtk4::Box::new(gtk4::Orientation::Vertical, 4);
    menu.set_margin_start(8);
    menu.set_margin_end(8);
    menu.set_margin_top(8);
    menu.set_margin_bottom(8);
    if open_full {
        let open_ctx = ctx.clone();
        let open_popover = popover.clone();
        let open_id = thread.session_id.clone();
        let open = gtk4::Button::with_label("Open full chat");
        open.add_css_class("flat");
        menu.append(&open);
        open.connect_clicked(move |_| {
            open_popover.popdown();
            open_thread(&open_ctx, Some(open_id.clone()));
        });
    }
    let rename = gtk4::Button::with_label("Rename");
    rename.add_css_class("flat");
    menu.append(&rename);
    let pin_label = if thread.pinned { "Unpin" } else { "Pin" };
    let pin = gtk4::Button::with_label(pin_label);
    pin.add_css_class("flat");
    menu.append(&pin);
    let archive_label = if thread.archived {
        "Unarchive"
    } else {
        "Archive"
    };
    let archive = gtk4::Button::with_label(archive_label);
    archive.add_css_class("flat");
    menu.append(&archive);
    // The Delete the web page's rows already carry: the same app-held arm, one
    // press to owe the confirmation and one to send it, so the same row on
    // either surface behaves the same way. A conversation has no Trash.
    let delete = gtk4::Button::with_label("Delete");
    delete.add_css_class("flat");
    delete.add_css_class("muse-danger");
    menu.append(&delete);
    {
        let ctx = ctx.clone();
        let line_inner = line.clone();
        let popover_held = popover.clone();
        let session_id = thread.session_id.clone();
        let button = delete.clone();
        delete.connect_clicked(move |_| {
            if !crate::pages::thread_delete_press(&session_id) {
                button.set_label("Confirm delete");
                return;
            }
            button.set_label("Delete");
            popover_held.popdown();
            let Some(chat) = ctx.chat.upgrade() else {
                return;
            };
            let Some(client) = chat.client_handle() else {
                line_inner.append(&card_note("Link your account first."));
                return;
            };
            let ctx_for_done = ctx.clone();
            let line_for_done = line_inner.clone();
            let session_id = session_id.clone();
            super::app::dispatch(
                &chat,
                move || client.session_op(&session_id, "delete", None),
                move |_chat, answer| {
                    let accepted = answer.as_ref().map(|ok| ok.accepted).unwrap_or(false);
                    if accepted {
                        show(&ctx_for_done, "threads");
                    } else {
                        line_for_done.append(&card_note(
                            "The service did not delete it. Nothing changed.",
                        ));
                    }
                },
            );
        });
    }
    popover.set_child(Some(&menu));
    // A press inside the row activates it, and activating a thread
    // row navigates to Chat -- so the menu button unselects its row
    // on press (before the list sees it) and restores it when the
    // menu closes. The button stays a Tab stop, and Return or Space
    // opens the same menu, so the row's options are not pointer-only.
    {
        let popover_held = popover.clone();
        let row_weak = row.downgrade();
        let keys = gtk4::EventControllerKey::new();
        keys.connect_key_pressed(move |_, key, _, _| {
            if key != gtk4::gdk::Key::Return
                && key != gtk4::gdk::Key::KP_Enter
                && key != gtk4::gdk::Key::space
            {
                return gtk4::glib::Propagation::Proceed;
            }
            if let Some(row) = row_weak.upgrade() {
                row.set_selectable(false);
            }
            popover_held.popup();
            gtk4::glib::Propagation::Stop
        });
        more.add_controller(keys);
    }
    let press = gtk4::GestureClick::new();
    {
        let row_weak = row.downgrade();
        let popover_held = popover.clone();
        press.connect_pressed(move |_, _, _, _| {
            if let Some(row) = row_weak.upgrade() {
                row.set_selectable(false);
            }
            popover_held.popup();
        });
    }
    more.add_controller(press);
    {
        let row_weak = row.downgrade();
        popover.connect_closed(move |_| {
            if let Some(row) = row_weak.upgrade() {
                row.set_selectable(true);
            }
        });
    }
    {
        let ctx = ctx.clone();
        let line_inner = line.clone();
        let popover_held = popover.clone();
        let session_id = thread.session_id.clone();
        let title = thread.title.clone();
        rename.connect_clicked(move |_| {
            popover_held.popdown();
            // Per-click locals: the dialog below (and its Save)
            // is built fresh on every press, so everything Save
            // moves must die with the press, never with the row.
            let session_id = session_id.clone();
            let title = title.clone();
            let Some(chat) = ctx.chat.upgrade() else {
                return;
            };
            let Some(client) = chat.client_handle() else {
                line_inner.append(&card_note("Link your account first."));
                return;
            };
            let window = gtk4::Window::new();
            window.set_modal(true);
            window.set_default_size(420, -1);
            window.set_title(Some("Rename thread"));
            if let Some(root) = line_inner
                .root()
                .and_then(|root| root.downcast::<gtk4::Window>().ok())
            {
                window.set_transient_for(Some(&root));
            }
            let body = gtk4::Box::new(gtk4::Orientation::Vertical, 12);
            body.set_margin_start(24);
            body.set_margin_end(24);
            body.set_margin_top(20);
            body.set_margin_bottom(20);
            let entry = gtk4::Entry::new();
            entry.set_text(&title);
            entry.set_hexpand(true);
            crate::widget::describe(&entry, "Thread title");
            body.append(&entry);
            let buttons = gtk4::Box::new(gtk4::Orientation::Horizontal, 8);
            let cancel = gtk4::Button::with_label("Cancel");
            cancel.add_css_class("flat");
            buttons.append(&cancel);
            let save = gtk4::Button::with_label("Save");
            save.add_css_class("muse-cta");
            buttons.append(&save);
            body.append(&buttons);
            window.set_child(Some(&body));
            {
                let window = window.clone();
                cancel.connect_clicked(move |_| {
                    window.close();
                });
            }
            {
                let window = window.clone();
                let line_for_done = line_inner.clone();
                let ctx_for_done = ctx.clone();
                save.connect_clicked(move |_| {
                    let name = entry.text().to_string();
                    if name.trim().is_empty() {
                        line_for_done.append(&card_note("A thread needs a non-blank title."));
                        return;
                    }
                    window.close();
                    let line_for_done = line_for_done.clone();
                    let ctx_for_done = ctx_for_done.clone();
                    super::app::dispatch(
                        &chat,
                        {
                            let client = client.clone();
                            let session_id = session_id.clone();
                            move || client.session_op(&session_id, "rename", Some(&name))
                        },
                        move |chat, answer| {
                            let accepted = answer.as_ref().map(|ok| ok.accepted).unwrap_or(false);
                            if accepted {
                                show(&ctx_for_done, "threads");
                            } else {
                                line_for_done.append(&card_note(
                                    "The service did not rename it. Nothing changed.",
                                ));
                            }
                            let _ = chat;
                        },
                    );
                });
            }
            window.present();
        });
    }
    for (button, kind) in [(pin, "pin"), (archive, "archive")] {
        let ctx = ctx.clone();
        let line_inner = line.clone();
        let popover_held = popover.clone();
        let session_id = thread.session_id.clone();
        let pinned = thread.pinned;
        let archived = thread.archived;
        // The words the row prints, so the Archived section reads the same as
        // the listing did.
        let thread_title_for_archive = if thread.title.trim().is_empty() {
            "(untitled)".to_owned()
        } else {
            thread.title.trim().to_owned()
        };
        button.connect_clicked(move |_| {
            popover_held.popdown();
            let Some(chat) = ctx.chat.upgrade() else {
                return;
            };
            let Some(client) = chat.client_handle() else {
                line_inner.append(&card_note("Link your account first."));
                return;
            };
            let flip = if kind == "pin" { !pinned } else { !archived };
            let verb = if kind == "pin" {
                if flip { "pin" } else { "unpin" }
            } else if flip {
                "archive"
            } else {
                "unarchive"
            };
            let line_for_done = line_inner.clone();
            let ctx_for_done = ctx.clone();
            // The service stops listing an archived session, so the app's
            // memory is what keeps its Unarchive reachable; unarchiving is
            // what lets the listing name it again, so the memory forgets it.
            let session_for_done = session_id.clone();
            let title_for_done = thread_title_for_archive.clone();
            let verb_for_done = verb.to_owned();
            super::app::dispatch(
                &chat,
                {
                    let client = client.clone();
                    let session_id = session_id.clone();
                    let verb = verb.to_owned();
                    move || client.session_op(&session_id, &verb, None)
                },
                move |chat, answer| {
                    let accepted = answer.as_ref().map(|ok| ok.accepted).unwrap_or(false);
                    if accepted {
                        match verb_for_done.as_str() {
                            "archive" => {
                                crate::archived::remember(&session_for_done, &title_for_done)
                            }
                            "unarchive" => crate::archived::forget(&session_for_done),
                            _ => {}
                        }
                        show(&ctx_for_done, "threads");
                    } else {
                        line_for_done.append(&card_note(
                            "The service did not change it. Nothing changed.",
                        ));
                    }
                    let _ = chat;
                },
            );
        });
    }
    list.append(&row);
}

fn fill_threads(ctx: &Ctx, page: &gtk4::Box) -> bool {
    let Some(list) = named_list(page, "threads-list") else {
        return true;
    };
    while let Some(child) = list.first_child() {
        list.remove(&child);
    }
    let Some(chat) = ctx.chat.upgrade() else {
        empty_note(&list, "Link your account first.");
        return true;
    };
    // The service stops listing an archived session, so the app's own memory
    // puts it back: without that row nothing could offer its Unarchive.
    let mut threads = crate::archived::with_archived(&chat.threads());
    threads.sort_by_key(|thread| (thread.archived, std::cmp::Reverse(thread.pinned)));
    // The web slice opens on exactly these rows: one cache fill per paint,
    // built by the same helpers that word the native rows, so the two
    // renderers cannot drift on groups, clock times or pin order.
    threads_cache(held_threads_from(&threads, &super::app::local_today()));
    if let Some(button) = named_button(page, "threads-web") {
        button.set_sensitive(!threads.is_empty() && crate::webui::available());
    }
    if threads.is_empty() {
        empty_note(&list, "No threads yet.");
        return true;
    }
    let (side, main) = split_side_chats(threads);
    // Pinned threads keep their pride of place above the day groups;
    // the rest file under Today / Yesterday / date / Earlier headers.
    let today = super::app::local_today();
    let mut group: Option<String> = None;
    for thread in main {
        if !thread.pinned {
            // An archived row files under its own header rather than a day:
            // the service stopped listing it and the app's memory put it back,
            // so a "Today" or "Earlier" header would be about a listing it is
            // no longer part of.
            let label = if thread.archived {
                crate::archived::GROUP.to_owned()
            } else {
                thread_group_label(thread.updated_at.as_deref(), &today)
            };
            if group.as_deref() != Some(label.as_str()) {
                let head = gtk4::Label::new(Some(&label));
                head.set_halign(gtk4::Align::Start);
                head.add_css_class("muse-section");
                list.append(&head);
                group = Some(label);
            }
        }
        append_thread_row(ctx, &list, &thread, false);
    }
    if !side.is_empty() {
        let head = gtk4::Label::new(Some("Side chats"));
        head.set_halign(gtk4::Align::Start);
        head.add_css_class("muse-section");
        list.append(&head);
        for thread in &side {
            append_thread_row(ctx, &list, thread, true);
        }
    }
    true
}

/// Open a thread from the sidebar history (or a fresh one for a `None`
/// id): switch, then land on the chat page. A repeat press on the open
/// thread only lands; it never reloads what is already showing.
pub fn open_thread(ctx: &Ctx, id: Option<String>) {
    if let Some(chat) = ctx.chat.upgrade()
        && chat.current_thread() != id
    {
        chat.switch_thread(id);
    }
    show(ctx, "chat");
}

/// The sidebar's History section: the thread listing, pinned first,
/// with the open thread marked. Refilled on every page visit, so a
/// new or renamed thread appears without a restart. A failed connect
/// writes its own sentence instead of leaving an empty account, and
/// the profile row names the linked identity beside it.
pub(crate) fn refresh_history() {
    HISTORY_CONTEXT.with(|slot| {
        let ctx = slot.borrow().clone();
        if let Some(ctx) = ctx.as_ref() {
            fill_history(ctx);
        }
    });
}

fn fill_history(ctx: &Ctx) {
    while let Some(child) = ctx.history.first_child() {
        ctx.history.remove(&child);
    }
    let Some(chat) = ctx.chat.upgrade() else {
        return;
    };
    let mut threads = chat.threads();
    threads.sort_by_key(|thread| std::cmp::Reverse(thread.pinned));
    let current = chat.current_thread();
    for thread in &threads {
        let row = gtk4::ListBoxRow::new();
        // The drawer's History is a list of Tab stops: Tab reaches it
        // and the arrow keys walk the threads.
        row.set_focusable(true);
        row.set_widget_name(&format!("thread:{}", thread.session_id));
        let text = history_text(thread);
        let label = gtk4::Label::new(Some(&text));
        label.set_xalign(0.0);
        label.set_ellipsize(gtk4::pango::EllipsizeMode::End);
        row.set_child(Some(&label));
        ctx.history.append(&row);
        // Marking the open thread is only a highlight: History opens a
        // thread on activation, so selecting a row here never navigates.
        if current.as_deref() == Some(thread.session_id.as_str()) {
            ctx.history.select_row(Some(&row));
        }
    }
    if threads.is_empty()
        && let Some(sentence) = chat.connect_failure_sentence()
    {
        // Not a thread row: no id to open, no focus stop, and no
        // selection, so the sentence cannot become a press that tries
        // to load a conversation the failed connect never read.
        let row = gtk4::ListBoxRow::new();
        row.set_selectable(false);
        row.set_activatable(false);
        row.set_focusable(false);
        let note = gtk4::Label::new(Some(&sentence));
        note.set_xalign(0.0);
        note.set_wrap(true);
        note.add_css_class("dim-label");
        row.set_child(Some(&note));
        ctx.history.append(&row);
    }
    let name = chat.session_name().unwrap_or_else(|| "Sign in".to_owned());
    ctx.profile_name.set_text(&name);
}

fn fill_settings(ctx: &Ctx, page: &gtk4::Box) -> bool {
    // The policy section of the web view is the chat panel's own read, so a
    // visit here asks for it: otherwise the page would sit on "not read yet"
    // until someone happened to open Chat. The panel caches what it paints,
    // and the page re-asks while it is unread.
    if !settings_snapshot().policy.loaded
        && let Some(chat) = ctx.chat.upgrade()
    {
        chat.refresh_policy();
    }
    // The voice inventory is the app's own read, not the page's: a visit
    // that finds it unread asks once, and the answer repaints this section.
    if !voices_snapshot().loaded
        && !voices_snapshot().requested
        && let Some(chat) = ctx.chat.upgrade()
    {
        voices_requested();
        chat.refresh_voices();
    }
    let Some(info) = find_widget(page.upcast_ref(), "settings-info")
        .and_then(|widget| widget.downcast::<gtk4::Label>().ok())
    else {
        return true;
    };
    match super::session::load_saved_link() {
        Some(link) => info.set_text(&format!(
            "Linked.\nInterpreter: {}\nSession folder: {}",
            link.python.display(),
            link.config_dir.display()
        )),
        None => info.set_text("No saved link."),
    }
    paint_updates(ctx, Some(page));
    paint_settings_voices(page);
    // Check on visit when due: the feed read is cheap and the result
    // waits on the settings page instead of interrupting anything.
    if super::update::running_as_appimage()
        && super::update::check_due(super::update::now_epoch())
        && !ctx.updates.borrow().busy
        && ctx.updates.borrow().info.is_none()
    {
        let _ = do_check(ctx, Some(page));
    }
    true
}

/// Paint the Settings page's voice section from the held inventory. A picker
/// names voices; it never selects one, so there is no press here.
fn paint_settings_voices(page: &gtk4::Box) {
    SETTINGS_VOICE_PAGE.with(|slot| *slot.borrow_mut() = Some(page.downgrade()));
    let held = voices_snapshot();
    let sentence = voices_sentence(&held);
    if let Some(status) = find_widget(page.upcast_ref(), "settings-voices-status")
        .and_then(|widget| widget.downcast::<gtk4::Label>().ok())
    {
        status.set_text(&sentence);
    }
    if let Some(rows) = find_widget(page.upcast_ref(), "settings-voices-rows")
        .and_then(|widget| widget.downcast::<gtk4::Label>().ok())
    {
        // The whole inventory stays in the web view; this page names the
        // current voice and the five the service suggests.
        let mut lines = Vec::new();
        if let Some(current) = &held.current {
            lines.push(format!(
                "{}: {} ({}, {})",
                current.voice_name, current.sample_line, current.voice_id, current.source
            ));
        }
        for voice in &held.suggested {
            lines.push(format!("Suggested: {} ({})", voice.name, voice.id));
        }
        rows.set_text(&lines.join("\n"));
    }
}

/// The updates section as the Settings page reads it, projected from the same
/// state the native card paints. The label comes from [`updates_action_label`],
/// so the page's card and the panel's button cannot offer different presses.
fn updates_view_from(state: &super::update::UpdateCheck, appimage: bool) -> UpdatesView {
    UpdatesView {
        appimage,
        status: state.status.clone(),
        busy: state.busy,
        staged: state.staged.is_some(),
        check_label: UPDATE_CHECK_LABEL.to_owned(),
        action_label: updates_action_label(state),
    }
}

/// The action's label, shared by the panel's button and the page's card: the
/// native rule, Restart once something is staged, Download once something is
/// offered, nothing before either.
fn updates_action_label(state: &super::update::UpdateCheck) -> Option<String> {
    if state.staged.is_some() {
        Some(UPDATE_RESTART_LABEL.to_owned())
    } else if state.info.is_some() {
        Some(UPDATE_DOWNLOAD_LABEL.to_owned())
    } else {
        None
    }
}

/// Paint the updates section from the shared panel state, and hand that same
/// state to the page's caches. One controller, two renderers: the native card
/// and the page's card offer the same press, and this is the one place a change
/// from either becomes visible, so neither surface has to poll the other.
fn paint_updates(ctx: &Ctx, page: Option<&gtk4::Box>) {
    let appimage = super::update::running_as_appimage();
    // The eligibility and the last answer travel to the web view as data, so
    // its page and this section cannot tell two different stories. This cache
    // is the only thing the Settings page reads.
    let projected = {
        let state = ctx.updates.borrow();
        updates_view_from(&state, appimage)
    };
    // A press answers before the worker does, so the page's own read can land
    // on "busy" and stay there. A changed answer tells an open page the answer
    // is in, whether the press came from its card or from this one; a repaint
    // that carries the same answer, such as a visit to Settings, tells it
    // nothing it does not already show.
    if settings_updates_cache(projected) {
        crate::webui::settings_updates_changed();
    }
    // A press can come from the page's card, which has no widget of its own:
    // the native card is found where the app keeps it, so one press leaves both
    // renderers showing the same state.
    let card = page.cloned().or_else(|| {
        ctx.stack
            .child_by_name("settings")
            .and_then(|child| child.downcast::<gtk4::Box>().ok())
    });
    let Some(card) = card else {
        return;
    };
    let find = |name: &str| find_widget(card.upcast_ref(), name);
    let state = ctx.updates.borrow();
    if let Some(widget) = find("updates-status")
        && let Ok(label) = widget.downcast::<gtk4::Label>()
    {
        let text = if state.status.is_empty() {
            if appimage {
                UPDATE_ROLLING
            } else {
                UPDATE_NOT_APPIMAGE
            }
        } else {
            &state.status
        };
        label.set_text(text);
    }
    if let Some(widget) = find("updates-check")
        && let Ok(button) = widget.downcast::<gtk4::Button>()
    {
        // A press during a check stays possible: `do_check` refuses it with
        // the app's own sentence and paints it, which is more use to a reader
        // than a button that quietly stops responding. An install or a
        // restart keeps the button out of reach, since a check's refusal would
        // name the wrong work.
        let checking = state.busy && state.status == CHECKING_STATUS;
        // A copy that updates through its own channel has no check to offer,
        // so the press is not drawn at all rather than drawn and greyed.
        button.set_visible(appimage);
        button.set_sensitive(!state.busy || checking);
    }
    if let Some(widget) = find("updates-action")
        && let Ok(button) = widget.downcast::<gtk4::Button>()
    {
        match updates_action_label(&state) {
            Some(label) => {
                button.set_label(&label);
                button.set_visible(true);
                button.set_sensitive(!state.busy);
            }
            None => button.set_visible(false),
        }
    }
}

/// Whether this copy may press anything in the updater at all. Only the
/// AppImage release updates itself, and a press that arrives on the page's
/// command channel is no exception: the views hide the press, but they are not
/// what decides. The sentence is the card's own, so a refused press shows
/// nothing new -- the card already says where its updates come from.
fn updates_here(appimage: bool) -> Result<(), String> {
    if appimage {
        Ok(())
    } else {
        Err(UPDATE_NOT_APPIMAGE.to_owned())
    }
}

/// Ask the feed whether a newer build exists. One worker, one answer; whichever
/// card is up repaints whatever it says, including failures. The refusal is the
/// same sentence on both surfaces.
fn do_check(ctx: &Ctx, page: Option<&gtk4::Box>) -> Result<(), String> {
    updates_here(super::update::running_as_appimage())?;
    {
        let mut state = ctx.updates.borrow_mut();
        if state.busy {
            // A second press while one runs is refused, and the sentence is
            // painted: both cards say why nothing happened rather than leaving
            // the reader with a button that seemed to do nothing.
            state.status = CHECK_REFUSAL.to_owned();
            drop(state);
            paint_updates(ctx, page);
            return Err(CHECK_REFUSAL.to_owned());
        }
        state.busy = true;
        state.status = CHECKING_STATUS.to_owned();
    }
    paint_updates(ctx, page);
    let started = std::time::Instant::now();
    let (done_tx, done_rx) =
        std::sync::mpsc::channel::<Result<super::update::ReleaseInfo, String>>();
    std::thread::spawn(move || {
        let _ = done_tx.send(super::update::fetch_latest());
    });
    let ctx = ctx.clone();
    let page_owned = page.cloned();
    // Read on the windows' cadence: an idle source would spin a core here.
    gtk4::glib::timeout_add_local(ANSWER_POLL, move || {
        if started.elapsed() > CHECK_DEADLINE {
            {
                let mut state = ctx.updates.borrow_mut();
                state.busy = false;
                state.status = CHECK_TIMEOUT_STATUS.to_owned();
                state.info = None;
            }
            paint_updates(&ctx, page_owned.as_ref());
            eprintln!(
                "muse: update check answered: {}",
                ctx.updates.borrow().status
            );
            return gtk4::glib::ControlFlow::Break;
        }
        let answer = match done_rx.try_recv() {
            Ok(answer) => answer,
            Err(std::sync::mpsc::TryRecvError::Empty) => {
                return gtk4::glib::ControlFlow::Continue;
            }
            Err(std::sync::mpsc::TryRecvError::Disconnected) => {
                let mut state = ctx.updates.borrow_mut();
                state.busy = false;
                state.status = "Update check stopped without an answer.".to_owned();
                paint_updates(&ctx, page_owned.as_ref());
                return gtk4::glib::ControlFlow::Break;
            }
        };
        {
            let mut state = ctx.updates.borrow_mut();
            state.busy = false;
            match answer {
                Ok(info) => {
                    super::update::note_check_done(super::update::now_epoch());
                    let local = super::update::local_sha();
                    // A harness copy carries no compiled-in commit, so it
                    // follows the feed it was handed instead of calling itself
                    // current.
                    let offered =
                        super::update::update_available(local, super::update::local_epoch(), &info)
                            || (local.is_none() && super::update::harness_feed().is_some());
                    if offered {
                        state.status = super::update::offered_status(&info);
                        state.info = Some(info);
                    } else {
                        state.status = "This build is up to date.".to_owned();
                        state.info = None;
                    }
                }
                Err(message) => {
                    state.status = message;
                    state.info = None;
                }
            }
        }
        paint_updates(&ctx, page_owned.as_ref());
        eprintln!(
            "muse: update check answered: {}",
            ctx.updates.borrow().status
        );
        gtk4::glib::ControlFlow::Break
    });
    Ok(())
}

/// The action button: download the staged build, or restart into it.
/// The restart is verified on a worker (the new copy must stay up
/// before this one exits); a failed restart reports in the panel with
/// the staged path instead of leaving the reader with nothing.
fn do_update_action(ctx: &Ctx, page: Option<&gtk4::Box>) -> Result<(), String> {
    // The action is gated like the check: the card offers neither press on a
    // copy that updates through its own channel, and the app agrees.
    updates_here(super::update::running_as_appimage())?;
    let (info, staged) = {
        let state = ctx.updates.borrow();
        (state.info.clone(), state.staged.clone())
    };
    if let Some(staged) = staged {
        // The harness can drive the card to Restart; a relaunch there would
        // replace the copy under test, so the press is refused before any
        // worker starts. Its `--restart` round runs a throwaway copy and asks
        // for the real thing, which is the only place the relaunch is driven.
        if super::update::harness_feed().is_some() && !super::update::restart_allowed() {
            const REFUSAL: &str = "Restart is disabled in this harness copy.";
            ctx.updates.borrow_mut().status = REFUSAL.to_owned();
            paint_updates(ctx, page);
            return Err(REFUSAL.to_owned());
        }
        {
            let mut state = ctx.updates.borrow_mut();
            if state.busy {
                return Err("The updater is already working.".to_owned());
            }
            state.busy = true;
            state.status = "Restarting into the update…".to_owned();
        }
        paint_updates(ctx, page);
        let (done_tx, done_rx) = std::sync::mpsc::channel::<Result<(), String>>();
        let staged_for_worker = staged.clone();
        std::thread::spawn(move || {
            let _ = done_tx.send(
                super::update::relaunch_verified(&staged_for_worker)
                    .map_err(|message| {
                        format!("{message} Staged file: {}", staged_for_worker.display())
                    })
                    .and_then(|()| {
                        // The new copy is verified alive: refresh the
                        // launched file so the launcher opens it next
                        // time. A refresh failure keeps this copy up
                        // and says so instead of exiting into a stale
                        // launcher.
                        super::update::refresh_launcher_copy(&staged_for_worker)
                            .map(|_| ())
                            .map_err(|message| {
                                format!(
                                    "The update is running, but the launcher copy kept its old build: {message}"
                                )
                            })
                    }),
            );
        });
        let ctx = ctx.clone();
        let page_owned = page.cloned();
        // Read on the windows' cadence: an idle source would spin a core.
        gtk4::glib::timeout_add_local(ANSWER_POLL, move || {
            let answer = match done_rx.try_recv() {
                Ok(answer) => answer,
                Err(std::sync::mpsc::TryRecvError::Empty) => {
                    return gtk4::glib::ControlFlow::Continue;
                }
                Err(std::sync::mpsc::TryRecvError::Disconnected) => {
                    let mut state = ctx.updates.borrow_mut();
                    state.busy = false;
                    state.status = "Restart check stopped without an answer.".to_owned();
                    paint_updates(&ctx, page_owned.as_ref());
                    return gtk4::glib::ControlFlow::Break;
                }
            };
            match answer {
                // The new copy proved it stays up: this one goes.
                Ok(()) => std::process::exit(0),
                Err(message) => {
                    let mut state = ctx.updates.borrow_mut();
                    state.busy = false;
                    state.status = message;
                    paint_updates(&ctx, page_owned.as_ref());
                }
            }
            gtk4::glib::ControlFlow::Break
        });
        return Ok(());
    }
    let Some(info) = info else {
        return Err("Nothing to install yet: check for updates first.".to_owned());
    };
    {
        let mut state = ctx.updates.borrow_mut();
        if state.busy {
            return Err("The updater is already working.".to_owned());
        }
        state.busy = true;
        state.status = "Downloading the update…".to_owned();
    }
    paint_updates(ctx, page);
    let (done_tx, done_rx) = std::sync::mpsc::channel::<Result<std::path::PathBuf, String>>();
    std::thread::spawn(move || {
        let _ = done_tx.send(super::update::download_staged(&info));
    });
    let ctx = ctx.clone();
    let page_owned = page.cloned();
    // Read on the windows' cadence: an idle source would spin a core.
    gtk4::glib::timeout_add_local(ANSWER_POLL, move || {
        let answer = match done_rx.try_recv() {
            Ok(answer) => answer,
            Err(std::sync::mpsc::TryRecvError::Empty) => {
                return gtk4::glib::ControlFlow::Continue;
            }
            Err(std::sync::mpsc::TryRecvError::Disconnected) => {
                let mut state = ctx.updates.borrow_mut();
                state.busy = false;
                state.status = "Update download stopped without an answer.".to_owned();
                paint_updates(&ctx, page_owned.as_ref());
                return gtk4::glib::ControlFlow::Break;
            }
        };
        {
            let mut state = ctx.updates.borrow_mut();
            state.busy = false;
            match answer {
                Ok(staged) => {
                    state.status = format!(
                        "Update downloaded to {}. Restart to switch to it.",
                        staged.display()
                    );
                    state.staged = Some(staged);
                }
                Err(message) => {
                    state.status = message;
                }
            }
        }
        paint_updates(&ctx, page_owned.as_ref());
        gtk4::glib::ControlFlow::Break
    });
    Ok(())
}

/// One feed card: the title plus whatever framing the service gave
/// (kicker, kind, stamp), each optional.
pub fn feed_item_label(item: &ListingItem) -> String {
    let meta: Vec<&str> = [&item.kicker, &item.kind, &item.stamp]
        .into_iter()
        .flatten()
        .map(String::as_str)
        .filter(|text| !text.is_empty())
        .collect();
    let title = match item.icon.as_deref() {
        Some(icon) if !icon.is_empty() => format!("{icon} {}", item.title),
        _ => item.title.clone(),
    };
    if meta.is_empty() {
        title
    } else {
        format!("{title}\n{}", meta.join(" \u{00b7} "))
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
fn relative_time_epoch(epoch: Option<i64>, now: i64) -> String {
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

/// Recency over millisecond epoch stamps (the library's
/// `updated_at_ms`): same buckets as the string stamps, day granularity
/// below.
pub fn relative_time_ms(ms: Option<i64>, now: i64) -> String {
    relative_time_epoch(ms.map(|ms| ms.div_euclid(1000)), now)
}

/// A link address made safe to sit inside the double quotes of an
/// `href`. The body's escape pass has already handled `&`, `<`, `>`
/// before addresses are lifted out of the text, but a `"` inside an
/// address would close the attribute early and let the rest of the
/// address be read as attributes on the anchor -- in the web page,
/// which renders this markup as HTML, that is an injected event
/// handler. Both link passes interpolate through here.
fn escape_href(url: &str) -> String {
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

/// The hero picture for a landed file, shared by the first paint and
/// the behind-the-paint download pass so both hang the same frame.
fn hero_picture(path: &std::path::Path) -> gtk4::Picture {
    let picture = gtk4::Picture::for_filename(path);
    picture.set_can_shrink(true);
    picture.set_halign(gtk4::Align::Start);
    picture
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

/// A small dim note hung on a card: failures, outcomes, anything the
/// reader must see inline because the row has no notice line.
fn card_note(text: &str) -> gtk4::Label {
    let label = gtk4::Label::new(Some(text));
    label.set_wrap(true);
    label.set_xalign(0.0);
    label.add_css_class("dim-label");
    label
}

/// The reason dialog behind a feed row's ⋯ menu: the service's own
/// `why_did_i_see_this`, read-only. Display only, never a write.
fn show_why_dialog(card: &gtk4::Box, title: &str, why: &str) {
    let window = gtk4::Window::new();
    window.set_modal(true);
    window.set_default_size(480, -1);
    window.set_title(Some(title));
    if let Some(root) = card
        .root()
        .and_then(|root| root.downcast::<gtk4::Window>().ok())
    {
        window.set_transient_for(Some(&root));
    }
    let body = gtk4::Box::new(gtk4::Orientation::Vertical, 12);
    body.set_margin_start(24);
    body.set_margin_end(24);
    body.set_margin_top(20);
    body.set_margin_bottom(20);
    let head = gtk4::Label::new(Some("Why this is in your feed"));
    head.set_xalign(0.0);
    head.add_css_class("title-4");
    body.append(&head);
    let words = gtk4::Label::new(None);
    words.set_markup(&feed_body_markup(why));
    words.set_wrap(true);
    words.set_xalign(0.0);
    body.append(&words);
    let close = gtk4::Button::with_label("Close");
    close.add_css_class("muse-cta");
    body.append(&close);
    window.set_child(Some(&body));
    {
        let window = window.clone();
        close.connect_clicked(move |_| {
            window.close();
        });
    }
    window.present();
}

fn feed_card(
    ctx: &Ctx,
    generation: u64,
    index: usize,
    item: &ListingItem,
    now: i64,
    hero: Option<&std::path::Path>,
    live: bool,
) -> gtk4::Widget {
    let card = gtk4::Box::new(gtk4::Orientation::Vertical, 10);
    card.add_css_class("muse-feed-card");
    // The row's name carries its fill generation and index: the
    // behind-the-paint hero pass hangs downloads only on rows from
    // the fill that requested them, never on a newer visit reusing
    // the same indices.
    card.set_widget_name(&format!("feed-card:{generation}:{index}"));
    if let Some(meta) = feed_meta_line(item) {
        let kicker = gtk4::Label::new(Some(&meta));
        kicker.set_xalign(0.0);
        kicker.add_css_class("dim-label");
        card.append(&kicker);
    }
    let head = gtk4::Box::new(gtk4::Orientation::Horizontal, 10);
    let icon = gtk4::Label::new(Some(item.icon.as_deref().unwrap_or("📰")));
    icon.add_css_class("muse-feed-icon");
    head.append(&icon);
    let title = gtk4::Label::new(None);
    title.set_markup(&format!(
        "<b>{}</b>",
        super::chat::render_markup(&item.title)
            .replace("<br/>", " ")
            .replace("<br>", " ")
    ));
    title.set_wrap(true);
    title.set_xalign(0.0);
    title.set_hexpand(true);
    head.append(&title);
    let when = gtk4::Label::new(Some(&relative_time(item.stamp.as_deref(), now)));
    when.add_css_class("dim-label");
    head.append(&when);
    card.append(&head);
    if let Some(body) = item.body.as_deref()
        && !body.is_empty()
    {
        let words = gtk4::Label::new(None);
        words.set_markup(&feed_body_markup(body));
        words.set_wrap(true);
        words.set_xalign(0.0);
        card.append(&words);
    }
    if let Some(hero) = hero {
        card.append(&hero_picture(hero));
    }
    if let Some(html) = item.widget_html.as_deref()
        && !html.is_empty()
    {
        if live {
            card.append(&super::widget::widget_frame(
                html,
                item.widget_text.as_deref(),
            ));
        } else if let Some(text) = item.widget_text.as_deref()
            && !text.is_empty()
        {
            let graphic = gtk4::Label::new(Some(text));
            graphic.set_wrap(true);
            graphic.set_xalign(0.0);
            graphic.add_css_class("dim-label");
            card.append(&graphic);
        }
    }
    // The web's action row: Love always, the service's labeled action
    // on actionable units, Discuss on the rest, and the ⋯ menu.
    // Failures read inline on the card; the next visit proves the rest.
    let actions = gtk4::Box::new(gtk4::Orientation::Horizontal, 8);
    let love = gtk4::Button::with_label("Love");
    love.add_css_class("flat");
    actions.append(&love);
    let cta = feed_row_cta(item);
    let second = match cta.as_deref() {
        Some(label) => {
            let go = gtk4::Button::with_label(label);
            go.add_css_class("muse-cta");
            go
        }
        None => {
            let discuss = gtk4::Button::with_label("Discuss");
            discuss.add_css_class("flat");
            discuss
        }
    };
    actions.append(&second);
    let spacer = gtk4::Box::new(gtk4::Orientation::Horizontal, 0);
    spacer.set_hexpand(true);
    actions.append(&spacer);
    let more = gtk4::Button::with_label("⋯");
    more.add_css_class("flat");
    more.add_css_class("circular");
    describe(&more, "Feed unit options");
    actions.append(&more);
    card.append(&actions);
    // One press, one write: Love records a heart reaction, the labeled
    // action executes the unit, Discuss stages a chat draft.
    let card_weak = card.downgrade();
    let unit_id = item.id.clone();
    {
        let ctx = ctx.clone();
        love.clone().connect_clicked(move |_| {
            let pressed = love.clone();
            let Some(id) = unit_id.clone() else {
                if let Some(card) = card_weak.upgrade() {
                    card.append(&card_note("This unit carries no service id."));
                }
                return;
            };
            let Some(chat) = ctx.chat.upgrade() else {
                return;
            };
            let Some(client) = chat.client_handle() else {
                if let Some(card) = card_weak.upgrade() {
                    card.append(&card_note("Link your account first."));
                }
                return;
            };
            pressed.set_sensitive(false);
            let pressed_inner = pressed.clone();
            let card_inner = card_weak.clone();
            super::app::dispatch(
                &chat,
                move || client.feed_react(&id, "❤️"),
                move |chat, answer| {
                    let accepted = answer.as_ref().map(|ok| ok.accepted).unwrap_or(false);
                    if accepted {
                        describe(&pressed_inner, "Loved");
                    } else {
                        pressed_inner.set_sensitive(true);
                        if let Some(card) = card_inner.upgrade() {
                            card.append(&card_note(
                                "The service did not record it. Nothing changed.",
                            ));
                        }
                    }
                    let _ = chat;
                },
            );
        });
    }
    {
        let ctx = ctx.clone();
        let card_weak = card.downgrade();
        let unit_id = item.id.clone();
        let title = item.title.clone();
        let label = cta.clone().unwrap_or_else(|| "Discuss".to_owned());
        second.clone().connect_clicked(move |_| {
            let pressed = second.clone();
            if cta.is_some() {
                let Some(id) = unit_id.clone() else {
                    if let Some(card) = card_weak.upgrade() {
                        card.append(&card_note("This unit carries no service id."));
                    }
                    return;
                };
                let Some(chat) = ctx.chat.upgrade() else {
                    return;
                };
                let Some(client) = chat.client_handle() else {
                    if let Some(card) = card_weak.upgrade() {
                        card.append(&card_note("Link your account first."));
                    }
                    return;
                };
                pressed.set_sensitive(false);
                pressed.set_label("Starting…");
                let card_inner = card_weak.clone();
                let label_inner = label.clone();
                let pressed_inner = pressed.clone();
                super::app::dispatch(
                    &chat,
                    move || client.idea_execute(&id),
                    move |chat, answer| {
                        let accepted = answer.as_ref().map(|ok| ok.accepted).unwrap_or(false);
                        if let Some(card) = card_inner.upgrade() {
                            card.append(&card_note(execute_notice(accepted)));
                        }
                        pressed_inner.set_label(&label_inner);
                        if !accepted {
                            pressed_inner.set_sensitive(true);
                        }
                        let _ = chat;
                    },
                );
            } else {
                let Some(chat) = ctx.chat.upgrade() else {
                    return;
                };
                show(&ctx, "chat");
                chat.propose_draft(&title);
            }
        });
    }
    // The row's ⋯ menu, exactly the web's two verbs: the reason first,
    // delete last. Why opens the service's own text; delete removes
    // the unit through the recorded path-only route, then re-reads
    // the feed so the row's absence is proven, not assumed.
    let popover = gtk4::Popover::new();
    popover.set_parent(&more);
    let menu = gtk4::Box::new(gtk4::Orientation::Vertical, 4);
    menu.set_margin_start(8);
    menu.set_margin_end(8);
    menu.set_margin_top(8);
    menu.set_margin_bottom(8);
    if let Some(why) = item.why.clone() {
        let why_button = gtk4::Button::with_label("Why I created this");
        why_button.add_css_class("flat");
        menu.append(&why_button);
        let popover_held = popover.clone();
        let card_weak = card.downgrade();
        let title = item.title.clone();
        why_button.connect_clicked(move |_| {
            popover_held.popdown();
            if let Some(card) = card_weak.upgrade() {
                show_why_dialog(&card, &title, &why);
            }
        });
    }
    let delete_button = gtk4::Button::with_label("Delete");
    delete_button.add_css_class("flat");
    delete_button.add_css_class("muse-danger");
    menu.append(&delete_button);
    {
        let ctx = ctx.clone();
        let card_weak = card.downgrade();
        let unit_id = item.id.clone();
        let popover_held = popover.clone();
        delete_button.connect_clicked(move |_| {
            popover_held.popdown();
            let Some(id) = unit_id.clone() else {
                if let Some(card) = card_weak.upgrade() {
                    card.append(&card_note("This unit carries no service id."));
                }
                return;
            };
            let Some(chat) = ctx.chat.upgrade() else {
                return;
            };
            let Some(client) = chat.client_handle() else {
                if let Some(card) = card_weak.upgrade() {
                    card.append(&card_note("Link your account first."));
                }
                return;
            };
            let card_for_done = card_weak.clone();
            let ctx_for_done = ctx.clone();
            super::app::dispatch(
                &chat,
                move || client.feed_unit_delete(&id),
                move |chat, answer| {
                    let accepted = answer.as_ref().map(|ok| ok.accepted).unwrap_or(false);
                    if accepted {
                        show(&ctx_for_done, "feed");
                    } else if let Some(card) = card_for_done.upgrade() {
                        card.append(&card_note(
                            "The service did not delete it. Nothing changed.",
                        ));
                    }
                    let _ = chat;
                },
            );
        });
    }
    popover.set_child(Some(&menu));
    more.connect_clicked(move |_| {
        popover.popup();
    });
    card.upcast()
}

/// Fill the feed page: the generating prompt card plus the units.
/// The last good feed, kept on disk: a slow service still reads
/// instantly on the next visit, then refreshes behind the paint.
#[derive(serde::Serialize, serde::Deserialize)]
struct FeedCache {
    listing: ServiceListing,
}

fn feed_cache_path() -> Option<std::path::PathBuf> {
    let base = std::env::var_os("XDG_CACHE_HOME")
        .map(std::path::PathBuf::from)
        .filter(|path| path.is_absolute())
        .or_else(|| {
            std::env::var_os("HOME")
                .map(std::path::PathBuf::from)
                .filter(|path| path.is_absolute())
                .map(|home| home.join(".cache"))
        })?;
    Some(base.join("muse-feed.json"))
}

fn read_feed_cache() -> Option<ServiceListing> {
    let path = feed_cache_path()?;
    let bytes = std::fs::read(path).ok()?;
    serde_json::from_slice::<FeedCache>(&bytes)
        .ok()
        .map(|cache| cache.listing)
}

fn write_feed_cache(listing: &ServiceListing) {
    let Some(path) = feed_cache_path() else {
        return;
    };
    let Ok(bytes) = serde_json::to_vec(&FeedCache {
        listing: listing.clone(),
    }) else {
        return;
    };
    if let Some(parent) = path.parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    let _ = std::fs::write(path, bytes);
}

/// Paint one listing's rows: prompt card plus cards with cache-only
/// heroes. Returns the rows still missing heroes so the caller can
/// chase them behind the paint. Shared by the cached first paint and
/// the fresh wire paint so both read identically.
fn paint_feed_now(
    ctx: &Ctx,
    list: &gtk4::ListBox,
    prompt_holder: Option<&gtk4::Label>,
    status_holder: Option<&gtk4::Button>,
    listing: &ServiceListing,
) -> (u64, Vec<(usize, String)>) {
    clear_list(list);
    if let Some(holder) = status_holder {
        match feed_status_line(listing.feed_status.as_ref()) {
            Some(line) => {
                holder.set_label(&line);
                holder.set_visible(true);
            }
            None => holder.set_visible(false),
        }
    }
    if let Some(holder) = prompt_holder {
        let text = listing
            .feed_prompt
            .as_ref()
            .and_then(|prompt| prompt.text.as_deref())
            .unwrap_or_default();
        holder.set_text(text);
        holder.set_visible(!text.is_empty());
    }
    FEED_PROMPT_ID.with(|slot| {
        *slot.borrow_mut() = listing
            .feed_prompt
            .as_ref()
            .map(|prompt| prompt.prompt_id.clone())
            .unwrap_or_default();
    });
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|span| span.as_secs() as i64)
        .unwrap_or(0);
    // Each fill takes a generation so the download pass below hangs
    // bytes only on its own rows.
    let generation = FEED_GEN.with(|slot| {
        let next = slot.get().wrapping_add(1);
        slot.set(next);
        next
    });
    // The paint reads cache only: rows appear the moment the listing
    // lands, and the network never holds them.
    let heroes: Vec<Option<std::path::PathBuf>> = listing
        .items
        .iter()
        .map(|item| {
            item.image_url
                .as_deref()
                .and_then(super::images::fetch_hero_cached)
        })
        .collect();
    // Widget frames need working helpers: the probe starts at launch
    // (the result caches per process) so a broken bundle paints text
    // instead of aborting on a frame; a card painted while it runs is
    // rebuilt in place (see `widget_frame`).
    let graphics = super::widget::helpers_expected();
    let mut live = 0;
    for (index, (item, hero)) in listing.items.iter().zip(heroes.iter()).enumerate() {
        // The first two graphics render live, and only where
        // the helper probe passed; the rest read from the
        // service's extracted text (see feed_card).
        let frame = item
            .widget_html
            .as_deref()
            .is_some_and(|html| !html.is_empty());
        if graphics && frame {
            live += 1;
        }
        let card = feed_card(
            ctx,
            generation,
            index,
            item,
            now,
            hero.as_deref(),
            graphics && frame && live <= 2,
        );
        // The same read the search results offer: a held card names its
        // unit, so the detail is one press away and never needs a search.
        if let Some(unit_id) = item.id.clone() {
            let holder = gtk4::Box::new(gtk4::Orientation::Vertical, 4);
            holder.append(&card);
            let read = gtk4::Button::with_label("Read this unit");
            read.set_has_frame(false);
            read.set_halign(gtk4::Align::Start);
            read.set_tooltip_text(Some("Read this unit's detail (read-only)"));
            let chat = ctx.chat.clone();
            let read_id = unit_id.clone();
            read.connect_clicked(move |_| {
                if let Some(chat) = chat.upgrade() {
                    // Opening a unit records its seen marker, then reads it.
                    send_feed_write(
                        &chat,
                        FeedWrite::Seen {
                            unit_id: read_id.clone(),
                        },
                    );
                    chat.load_feed_unit(read_id.clone());
                }
            });
            holder.append(&read);
            if index > 0 {
                let up = gtk4::Button::with_label("Move up");
                up.set_widget_name("feed-move-up");
                up.set_has_frame(false);
                up.set_halign(gtk4::Align::Start);
                up.set_tooltip_text(Some("Move this unit up one place"));
                let chat = ctx.chat.clone();
                let unit_id = unit_id.clone();
                up.connect_clicked(move |_| {
                    if let Some(chat) = chat.upgrade() {
                        send_feed_write(
                            &chat,
                            FeedWrite::Reorder {
                                unit_id: unit_id.clone(),
                                position: index as i64 - 1,
                            },
                        );
                    }
                });
                holder.append(&up);
            }
            list.append(&holder);
        } else {
            list.append(&card);
        }
    }
    if listing.items.is_empty() {
        let label = gtk4::Label::new(Some("The feed is empty."));
        label.set_xalign(0.0);
        list.append(&label);
    }
    // The network fills the first screenful behind the paint; the
    // generation names the rows this pass may touch.
    let missing: Vec<(usize, String)> = listing
        .items
        .iter()
        .enumerate()
        .filter(|(index, _)| heroes[*index].is_none())
        .filter_map(|(index, item)| item.image_url.clone().map(|url| (index, url)))
        .take(super::images::HERO_LANES)
        .collect();
    (generation, missing)
}

fn fill_feed(ctx: &Ctx, page: &gtk4::Box) -> bool {
    let Some(list) = named_list(page, "feed-list") else {
        return true;
    };
    let Some(chat) = ctx.chat.upgrade() else {
        return true;
    };
    let ticket = match chat.page_begin(Op::Feed) {
        Some(ticket) => ticket,
        None => {
            fill_log("feed", "skip-no-ticket", "");
            return false;
        }
    };
    // The prompt card lives above the list (built with the page);
    // resolve it before the worker round-trip, which cannot borrow it.
    let prompt_holder: Option<gtk4::Label> = find_widget(page.upcast_ref(), "feed-prompt")
        .and_then(|widget| widget.downcast::<gtk4::Label>().ok());
    let status: Option<gtk4::Button> = find_widget(page.upcast_ref(), "feed-status")
        .and_then(|widget| widget.downcast::<gtk4::Button>().ok());
    // Downgraded up front: the fill below outlives this call, and a
    // borrowed page cannot enter its static completion.
    let page_weak = page.downgrade();
    let ctx_owned = ctx.clone();
    // The last good feed paints instantly while the wire answers:
    // a slow service reads as its previous self, never as blank.
    let had_cache = if let Some(cached) = read_feed_cache() {
        let prompt = prompt_holder.as_ref();
        paint_feed_now(&ctx_owned, &list, prompt, status.as_ref(), &cached);
        cache_feed_for_web(&cached);
        if let Some(button) = named_button(page, "feed-web") {
            button.set_sensitive(!cached.items.is_empty() && crate::webui::available());
        }
        let refreshing = gtk4::Label::new(Some("Refreshing the feed…"));
        refreshing.add_css_class("dim-label");
        refreshing.set_xalign(0.0);
        list.append(&refreshing);
        true
    } else {
        let loading = gtk4::Label::new(Some("Loading the feed…"));
        loading.add_css_class("dim-label");
        loading.set_xalign(0.0);
        list.append(&loading);
        false
    };
    // A missing link reads, never blanks: cached rows stay with the
    // reason there is no fresher list.
    let Some(client) = chat.client_handle() else {
        chat.page_accept(&ticket);
        if had_cache {
            let note = gtk4::Label::new(Some("Couldn't refresh: link your account first."));
            note.add_css_class("dim-label");
            note.set_xalign(0.0);
            list.append(&note);
        } else {
            listing_failure(&list, "Feed", &"Link your account first.");
        }
        return false;
    };
    dispatch(
        &chat,
        move || {
            let answer = client.feed();
            if let Ok(listing) = &answer {
                write_feed_cache(listing);
            }
            answer
        },
        move |chat, answer| {
            if !chat.page_accept(&ticket) {
                return;
            }
            let Ok(listing) = answer else {
                // Errors read, never vanish. With cached rows on the
                // page the failure appends instead of replacing: the
                // reader keeps yesterday's feed plus the reason there
                // is no fresher one.
                if let Err(error) = answer {
                    if had_cache {
                        let label = gtk4::Label::new(Some(&listing_failure_text("Feed", &error)));
                        label.set_wrap(true);
                        label.set_xalign(0.0);
                        list.append(&label);
                    } else {
                        listing_failure(&list, "Feed", &error);
                    }
                }
                return;
            };
            let prompt = prompt_holder.as_ref();
            let (generation, missing) =
                paint_feed_now(&ctx_owned, &list, prompt, status.as_ref(), &listing);
            cache_feed_for_web(&listing);
            if let Some(page) = page_weak.upgrade()
                && let Some(button) = named_button(&page, "feed-web")
            {
                button.set_sensitive(!listing.items.is_empty() && crate::webui::available());
            }
            // The network fills the first screenful behind the paint:
            // no page ticket is held while downloads run, so pressing
            // elsewhere still fills at once.
            if !missing.is_empty() {
                super::app::dispatch(
                    chat,
                    move || super::images::fetch_heroes(missing),
                    move |chat, landed| {
                        let Some(page) = page_weak.upgrade() else {
                            return;
                        };
                        for (index, path) in landed {
                            let Some(path) = path else { continue };
                            let name = format!("feed-card:{generation}:{index}");
                            if let Some(card) = find_widget(page.upcast_ref(), &name)
                                .and_then(|widget| widget.downcast::<gtk4::Box>().ok())
                            {
                                card.append(&hero_picture(&path));
                            }
                        }
                        let _ = chat;
                    },
                );
            }
        },
    );
    true
}
/// A failed listing read says so on the page: a blank list with no
/// sentence is indistinguishable from an empty one, and the reader
/// cannot tell a broken fetch from a quiet service.
pub fn listing_failure_text(context: &str, error: &impl std::fmt::Display) -> String {
    format!("{context} didn't load: {error}")
}

fn listing_failure(list: &gtk4::ListBox, context: &str, error: &impl std::fmt::Display) {
    clear_list(list);
    let label = gtk4::Label::new(Some(&listing_failure_text(context, error)));
    label.set_wrap(true);
    label.set_xalign(0.0);
    list.append(&label);
}

/// One service listing behind one list widget: ideas, goals, and any
/// future read-only list. The fetcher runs on a worker; the painter
/// runs on the main thread and only applies through the shared page
/// slot, so a late answer from a left page owns nothing.
/// One row of a listing: the hero picture when the service gave one
/// (fetched and cached off-thread), always beside the text card.
/// Pictures never block or fail the row: no bytes, text-only.
/// A live widget frame leads whenever the service sent markup -- that
/// is the Mac's own order: frame first, hero and text as fallback.
pub fn listing_row(
    item: &muse_account::ListingItem,
    hero: Option<&std::path::Path>,
) -> gtk4::Widget {
    if let Some(html) = item.widget_html.as_deref()
        && !html.is_empty()
    {
        return super::widget::widget_frame(html, item.widget_text.as_deref());
    }
    let label = gtk4::Label::new(Some(&feed_item_label(item)));
    label.set_wrap(true);
    label.set_xalign(0.0);
    label.set_hexpand(true);
    let Some(hero) = hero else {
        return label.upcast();
    };
    let picture = gtk4::Picture::for_filename(hero);
    picture.set_can_shrink(true);
    picture.set_size_request(240, -1);
    let row = gtk4::Box::new(gtk4::Orientation::Horizontal, 8);
    row.append(&picture);
    row.append(&label);
    row.upcast()
}

/// The category filters a goals fill offers: the distinct non-empty
/// categories in visit order. Buttons exist only for data in hand,
/// never for imagined kinds.
pub fn goal_categories(items: &[ListingItem]) -> Vec<String> {
    let mut kinds = Vec::new();
    for item in items {
        if let Some(category) = item.category.as_deref().filter(|text| !text.is_empty())
            && !kinds.contains(&category.to_owned())
        {
            kinds.push(category.to_owned());
        }
    }
    kinds
}

/// Whether a roster row survives the active filter. Only goals filter,
/// and only by category; everything else always reads.
pub fn roster_visible(item: &ListingItem, page: &str, filter: Option<&str>) -> bool {
    match (page, filter) {
        ("goals", Some(name)) => item.category.as_deref() == Some(name),
        _ => true,
    }
}

/// Open the goal creation dialog: title, summary, description and
/// emoji, under the row's goal for a subgoal or top-level for
/// None. One confirmed press is one goal; the re-read listing
/// proves it exists.
fn open_goal_create_dialog(ctx: &Ctx, anchor: &gtk4::Box, parent: Option<(String, String)>) {
    let Some(chat) = ctx.chat.upgrade() else {
        return;
    };
    let Some(client) = chat.client_handle() else {
        anchor.append(&card_note("Link your account first."));
        return;
    };
    let window = gtk4::Window::new();
    window.set_modal(true);
    window.set_default_size(480, -1);
    window.set_title(Some(&match &parent {
        Some((_, title)) => format!("Subgoal of “{title}”"),
        None => "Create a goal".to_owned(),
    }));
    if let Some(root) = anchor
        .root()
        .and_then(|root| root.downcast::<gtk4::Window>().ok())
    {
        window.set_transient_for(Some(&root));
    }
    let body = gtk4::Box::new(gtk4::Orientation::Vertical, 8);
    body.set_margin_start(24);
    body.set_margin_end(24);
    body.set_margin_top(20);
    body.set_margin_bottom(20);
    let name = gtk4::Entry::new();
    name.set_placeholder_text(Some("Goal title"));
    name.set_hexpand(true);
    crate::widget::describe(&name, "Goal title");
    body.append(&name);
    let summary = gtk4::Entry::new();
    summary.set_placeholder_text(Some("One-line summary"));
    summary.set_hexpand(true);
    crate::widget::describe(&summary, "One-line summary");
    body.append(&summary);
    let description = gtk4::Entry::new();
    description.set_placeholder_text(Some("What done looks like"));
    description.set_hexpand(true);
    crate::widget::describe(&description, "What done looks like");
    body.append(&description);
    let emoji = gtk4::Entry::new();
    emoji.set_text("🎯");
    emoji.set_hexpand(true);
    crate::widget::describe(&emoji, "Emoji");
    body.append(&emoji);
    let buttons = gtk4::Box::new(gtk4::Orientation::Horizontal, 8);
    let cancel = gtk4::Button::with_label("Cancel");
    cancel.add_css_class("flat");
    buttons.append(&cancel);
    let save = gtk4::Button::with_label(if parent.is_some() {
        "Add subgoal"
    } else {
        "Create goal"
    });
    save.add_css_class("muse-cta");
    buttons.append(&save);
    body.append(&buttons);
    window.set_child(Some(&body));
    {
        let window = window.clone();
        cancel.connect_clicked(move |_| {
            window.close();
        });
    }
    {
        let window = window.clone();
        let anchor_for_done = anchor.clone();
        let ctx_for_done = ctx.clone();
        save.connect_clicked(move |_| {
            let title = name.text().to_string();
            let summary = summary.text().to_string();
            let description = description.text().to_string();
            let emoji = emoji.text().to_string();
            if title.trim().is_empty()
                || summary.trim().is_empty()
                || description.trim().is_empty()
                || emoji.trim().is_empty()
            {
                anchor_for_done.append(&card_note(
                    "Every field needs words before there is anything to add.",
                ));
                return;
            }
            window.close();
            let anchor_for_done = anchor_for_done.clone();
            let ctx_for_done = ctx_for_done.clone();
            super::app::dispatch(
                &chat,
                {
                    let client = client.clone();
                    let parent = parent.clone();
                    move || match &parent {
                        Some((parent_goal_id, _)) => client
                            .goal_add_subgoal(
                                parent_goal_id,
                                &title,
                                &summary,
                                &description,
                                &emoji,
                            )
                            .map(|answer| answer.accepted),
                        None => client
                            .goal_create(&title, &summary, &description, &emoji)
                            .map(|answer| answer.accepted),
                    }
                },
                move |chat, answer| {
                    let accepted = answer.as_ref().map(|ok| *ok).unwrap_or(false);
                    if accepted {
                        show(&ctx_for_done, "goals");
                    } else {
                        anchor_for_done
                            .append(&card_note("The service did not add it. Nothing changed."));
                    }
                    let _ = chat;
                },
            );
        });
    }
    window.present();
}

/// One goal row: a completion checkbox reflecting the service's own
/// status, title plus clamped description, and the ⋯ menu. A row
/// press opens the detail dialog; the id travels from the listing,
/// so a press with nothing to read never dispatches.
fn goal_row(ctx: &Ctx, item: &ListingItem, index: usize) -> gtk4::ListBoxRow {
    let row = gtk4::ListBoxRow::new();
    row.set_widget_name(&format!("goal:{index}"));
    let line = gtk4::Box::new(gtk4::Orientation::Horizontal, 10);
    let done = gtk4::CheckButton::new();
    done.set_sensitive(false);
    done.set_valign(gtk4::Align::Start);
    done.set_tooltip_text(Some(&format!("Mark {} complete", item.title)));
    line.append(&done);
    let words = gtk4::Box::new(gtk4::Orientation::Vertical, 2);
    let title = gtk4::Label::new(None);
    title.set_markup(&format!(
        "<b>{}</b>",
        super::chat::render_markup(&item.title)
            .replace("<br/>", " ")
            .replace("<br>", " ")
    ));
    title.set_wrap(true);
    title.set_xalign(0.0);
    title.set_hexpand(true);
    words.append(&title);
    let snippet = idea_snippet(item.body.as_deref());
    if !snippet.is_empty() {
        let sub = gtk4::Label::new(Some(&snippet));
        sub.set_wrap(true);
        sub.set_xalign(0.0);
        sub.set_lines(3);
        sub.set_ellipsize(gtk4::pango::EllipsizeMode::End);
        sub.add_css_class("dim-label");
        words.append(&sub);
    }
    line.append(&words);
    let more = gtk4::Button::with_label("⋯");
    more.add_css_class("flat");
    more.add_css_class("circular");
    more.set_valign(gtk4::Align::Start);
    describe(&more, "Goal options");
    line.append(&more);
    row.set_child(Some(&line));
    // The web's five verbs: discuss proposes a draft, rename and
    // complete/reopen dispatch, delete dispatches, and adding a
    // subgoal creates a child through the live-probed route.
    let popover = gtk4::Popover::new();
    popover.set_parent(&more);
    let menu = gtk4::Box::new(gtk4::Orientation::Vertical, 4);
    menu.set_margin_start(8);
    menu.set_margin_end(8);
    menu.set_margin_top(8);
    menu.set_margin_bottom(8);
    let discuss = gtk4::Button::with_label("Discuss");
    discuss.add_css_class("flat");
    menu.append(&discuss);
    let rename = gtk4::Button::with_label("Rename");
    rename.add_css_class("flat");
    menu.append(&rename);
    let subgoal = gtk4::Button::with_label("Add subgoal");
    subgoal.add_css_class("flat");
    menu.append(&subgoal);
    let complete = gtk4::Button::with_label("Complete");
    complete.add_css_class("flat");
    menu.append(&complete);
    let delete = gtk4::Button::with_label("Delete");
    delete.add_css_class("flat");
    delete.add_css_class("muse-danger");
    menu.append(&delete);
    popover.set_child(Some(&menu));
    {
        let ctx = ctx.clone();
        let title = item.title.clone();
        let popover_held = popover.clone();
        discuss.connect_clicked(move |_| {
            popover_held.popdown();
            let Some(chat) = ctx.chat.upgrade() else {
                return;
            };
            show(&ctx, "chat");
            chat.propose_draft(&title);
        });
    }
    // The web's five verbs. Discuss proposes a draft; rename and
    // complete/reopen dispatch the live-probed PATCHes and re-read;
    // only "Add subgoal" has no backend, so only it reads plainly.
    let completed = item.kind.as_deref() == Some("completed");
    done.set_active(completed);
    done.set_tooltip_text(Some(if completed {
        "Completed — reopen it from the options."
    } else {
        "Not completed."
    }));
    complete.set_label(if completed { "Reopen" } else { "Complete" });
    {
        let ctx = ctx.clone();
        let line_inner = line.clone();
        let popover_held = popover.clone();
        let goal_id = item.id.clone();
        let title = item.title.clone();
        rename.connect_clicked(move |_| {
            popover_held.popdown();
            let Some(goal_id) = goal_id.clone() else {
                line_inner.append(&card_note("This row carries no service id."));
                return;
            };
            let Some(chat) = ctx.chat.upgrade() else {
                return;
            };
            let Some(client) = chat.client_handle() else {
                line_inner.append(&card_note("Link your account first."));
                return;
            };
            let window = gtk4::Window::new();
            window.set_modal(true);
            window.set_default_size(420, -1);
            window.set_title(Some("Rename goal"));
            if let Some(root) = line_inner
                .root()
                .and_then(|root| root.downcast::<gtk4::Window>().ok())
            {
                window.set_transient_for(Some(&root));
            }
            let body = gtk4::Box::new(gtk4::Orientation::Vertical, 12);
            body.set_margin_start(24);
            body.set_margin_end(24);
            body.set_margin_top(20);
            body.set_margin_bottom(20);
            let entry = gtk4::Entry::new();
            entry.set_text(&title);
            entry.set_hexpand(true);
            crate::widget::describe(&entry, "Goal title");
            body.append(&entry);
            let buttons = gtk4::Box::new(gtk4::Orientation::Horizontal, 8);
            let cancel = gtk4::Button::with_label("Cancel");
            cancel.add_css_class("flat");
            buttons.append(&cancel);
            let save = gtk4::Button::with_label("Save");
            save.add_css_class("muse-cta");
            buttons.append(&save);
            body.append(&buttons);
            window.set_child(Some(&body));
            {
                let window = window.clone();
                cancel.connect_clicked(move |_| {
                    window.close();
                });
            }
            {
                let window = window.clone();
                let line_for_done = line_inner.clone();
                let ctx_for_done = ctx.clone();
                save.connect_clicked(move |_| {
                    let title = entry.text().to_string();
                    if title.trim().is_empty() {
                        line_for_done.append(&card_note("A goal needs a non-blank title."));
                        return;
                    }
                    window.close();
                    let line_for_done = line_for_done.clone();
                    let ctx_for_done = ctx_for_done.clone();
                    super::app::dispatch(
                        &chat,
                        {
                            let client = client.clone();
                            let goal_id = goal_id.clone();
                            move || client.goal_rename(&goal_id, &title)
                        },
                        move |chat, answer| {
                            let accepted = answer.as_ref().map(|ok| ok.accepted).unwrap_or(false);
                            if accepted {
                                show(&ctx_for_done, "goals");
                            } else {
                                line_for_done.append(&card_note(
                                    "The service did not rename it. Nothing changed.",
                                ));
                            }
                            let _ = chat;
                        },
                    );
                });
            }
            window.present();
        });
    }
    {
        let ctx = ctx.clone();
        let line_inner = line.clone();
        let popover_held = popover.clone();
        let goal_id = item.id.clone();
        complete.connect_clicked(move |_| {
            popover_held.popdown();
            let Some(goal_id) = goal_id.clone() else {
                line_inner.append(&card_note("This row carries no service id."));
                return;
            };
            let Some(chat) = ctx.chat.upgrade() else {
                return;
            };
            let Some(client) = chat.client_handle() else {
                line_inner.append(&card_note("Link your account first."));
                return;
            };
            let line_for_done = line_inner.clone();
            let ctx_for_done = ctx.clone();
            super::app::dispatch(
                &chat,
                {
                    let client = client.clone();
                    let goal_id = goal_id.clone();
                    move || client.goal_set_complete(&goal_id, !completed)
                },
                move |chat, answer| {
                    let accepted = answer.as_ref().map(|ok| ok.accepted).unwrap_or(false);
                    if accepted {
                        show(&ctx_for_done, "goals");
                    } else {
                        line_for_done.append(&card_note(
                            "The service did not change it. Nothing changed.",
                        ));
                    }
                    let _ = chat;
                },
            );
        });
    }
    // "Add subgoal" opens the web's own creation: title, summary,
    // description and emoji under the row's goal. One confirmed
    // press is one child goal; the re-read listing proves it.
    {
        let ctx = ctx.clone();
        let line_inner = line.clone();
        let popover_held = popover.clone();
        let goal_id = item.id.clone();
        let title = item.title.clone();
        subgoal.connect_clicked(move |_| {
            popover_held.popdown();
            let Some(parent_goal_id) = goal_id.clone() else {
                line_inner.append(&card_note("This row carries no service id."));
                return;
            };
            let Some(chat) = ctx.chat.upgrade() else {
                return;
            };
            let Some(client) = chat.client_handle() else {
                line_inner.append(&card_note("Link your account first."));
                return;
            };
            let window = gtk4::Window::new();
            window.set_modal(true);
            window.set_default_size(480, -1);
            window.set_title(Some(&format!("Subgoal of “{title}”")));
            if let Some(root) = line_inner
                .root()
                .and_then(|root| root.downcast::<gtk4::Window>().ok())
            {
                window.set_transient_for(Some(&root));
            }
            let body = gtk4::Box::new(gtk4::Orientation::Vertical, 8);
            body.set_margin_start(24);
            body.set_margin_end(24);
            body.set_margin_top(20);
            body.set_margin_bottom(20);
            let name = gtk4::Entry::new();
            name.set_placeholder_text(Some("Subgoal title"));
            name.set_hexpand(true);
            crate::widget::describe(&name, "Subgoal title");
            body.append(&name);
            let summary = gtk4::Entry::new();
            summary.set_placeholder_text(Some("One-line summary"));
            summary.set_hexpand(true);
            crate::widget::describe(&summary, "One-line summary");
            body.append(&summary);
            let description = gtk4::Entry::new();
            description.set_placeholder_text(Some("What done looks like"));
            description.set_hexpand(true);
            crate::widget::describe(&description, "What done looks like");
            body.append(&description);
            let emoji = gtk4::Entry::new();
            emoji.set_text("🎯");
            emoji.set_hexpand(true);
            crate::widget::describe(&emoji, "Emoji");
            body.append(&emoji);
            let buttons = gtk4::Box::new(gtk4::Orientation::Horizontal, 8);
            let cancel = gtk4::Button::with_label("Cancel");
            cancel.add_css_class("flat");
            buttons.append(&cancel);
            let save = gtk4::Button::with_label("Add subgoal");
            save.add_css_class("muse-cta");
            buttons.append(&save);
            body.append(&buttons);
            window.set_child(Some(&body));
            {
                let window = window.clone();
                cancel.connect_clicked(move |_| {
                    window.close();
                });
            }
            {
                let window = window.clone();
                let line_for_done = line_inner.clone();
                let ctx_for_done = ctx.clone();
                save.connect_clicked(move |_| {
                    let title = name.text().to_string();
                    let summary = summary.text().to_string();
                    let description = description.text().to_string();
                    let emoji = emoji.text().to_string();
                    if title.trim().is_empty()
                        || summary.trim().is_empty()
                        || description.trim().is_empty()
                        || emoji.trim().is_empty()
                    {
                        line_for_done.append(&card_note(
                            "Every field needs words before there is anything to add.",
                        ));
                        return;
                    }
                    window.close();
                    let line_for_done = line_for_done.clone();
                    let ctx_for_done = ctx_for_done.clone();
                    super::app::dispatch(
                        &chat,
                        {
                            let client = client.clone();
                            let parent_goal_id = parent_goal_id.clone();
                            move || {
                                client.goal_add_subgoal(
                                    &parent_goal_id,
                                    &title,
                                    &summary,
                                    &description,
                                    &emoji,
                                )
                            }
                        },
                        move |chat, answer| {
                            let accepted = answer.as_ref().map(|ok| ok.accepted).unwrap_or(false);
                            if accepted {
                                show(&ctx_for_done, "goals");
                            } else {
                                line_for_done.append(&card_note(
                                    "The service did not add it. Nothing changed.",
                                ));
                            }
                            let _ = chat;
                        },
                    );
                });
            }
            window.present();
        });
    }
    {
        let ctx = ctx.clone();
        let unit_id = item.id.clone();
        let popover_held = popover.clone();
        let line_inner = line.clone();
        delete.connect_clicked(move |_| {
            popover_held.popdown();
            let Some(id) = unit_id.clone() else {
                line_inner.append(&card_note("This unit carries no service id."));
                return;
            };
            let Some(chat) = ctx.chat.upgrade() else {
                return;
            };
            let Some(client) = chat.client_handle() else {
                line_inner.append(&card_note("Link your account first."));
                return;
            };
            let line_for_done = line_inner.clone();
            let ctx_inner = ctx.clone();
            super::app::dispatch(
                &chat,
                move || client.goal_delete(&id),
                move |chat, answer| {
                    let accepted = answer.as_ref().map(|ok| ok.accepted).unwrap_or(false);
                    if accepted {
                        show(&ctx_inner, "goals");
                    } else {
                        line_for_done.append(&card_note(
                            "The service did not delete it. Nothing changed.",
                        ));
                    }
                    let _ = chat;
                },
            );
        });
    }
    more.connect_clicked(move |_| {
        popover.popup();
    });
    row
}

/// Paint one roster fill: the goals filter bar (only for the categories
/// in hand), group headers, and rows. Goal rows carry the web's ⋯ menu.
/// The filter is re-entrant: pressing one repaints from the same slices.
fn paint_roster(
    ctx: &Ctx,
    list: &gtk4::ListBox,
    page: &str,
    items: &[ListingItem],
    heroes: &[Option<std::path::PathBuf>],
    filter: Option<&str>,
) {
    clear_list(list);
    if page == "goals" {
        let mut kinds = vec!["All".to_owned()];
        kinds.extend(goal_categories(items));
        if kinds.len() > 2 {
            let bar = gtk4::Box::new(gtk4::Orientation::Horizontal, 8);
            let row = gtk4::ListBoxRow::new();
            row.set_selectable(false);
            for name in kinds {
                let button = gtk4::Button::with_label(&name);
                button.add_css_class("flat");
                if filter.unwrap_or("All") == name {
                    button.add_css_class("muse-filter-active");
                }
                let ctx = ctx.clone();
                let list = list.clone();
                let items = items.to_vec();
                let heroes = heroes.to_vec();
                let page = page.to_owned();
                let choice = name.clone();
                button.connect_clicked(move |_| {
                    let pick = if choice == "All" {
                        None
                    } else {
                        Some(choice.as_str())
                    };
                    paint_roster(&ctx, &list, &page, &items, &heroes, pick);
                });
                bar.append(&button);
            }
            row.set_child(Some(&bar));
            list.append(&row);
        }
    }
    let mut section: Option<&str> = None;
    for (index, item) in items.iter().enumerate() {
        if !roster_visible(item, page, filter) {
            continue;
        }
        let group = idea_group(item);
        if group != section {
            section = group;
            if let Some(name) = group {
                let head = gtk4::Label::new(Some(name));
                head.set_halign(gtk4::Align::Start);
                head.add_css_class("muse-section");
                list.append(&head);
            }
        }
        if page == "goals" {
            list.append(&goal_row(ctx, item, index));
        } else {
            list.append(&idea_row(item, index));
        }
    }
    if items.iter().all(|item| !roster_visible(item, page, filter)) {
        empty_note(list, "Nothing here yet.");
    } else if let Some(row) = list.row_at_index(0) {
        list.select_row(Some(&row));
    }
}

/// App-side page-fill diagnostics, beside the bridge's own
/// op-timing.log in the account dir: one line per visit, skip,
/// paint and failure, so a blank page is explainable after the
/// fact without guessing. Counts, latencies and error codes only —
/// titles, bodies, queries and URLs never land here. Best-effort:
/// logging must never fail a fill.
fn fill_log(page: &str, event: &str, detail: &str) {
    let Some(dir) = super::session::account_dir() else {
        return;
    };
    fill_log_to(&dir, page, event, detail);
}

/// The log writer with an explicit directory, so tests never touch
/// the process environment.
fn fill_log_to(dir: &std::path::Path, page: &str, event: &str, detail: &str) {
    use std::io::Write;
    const PATH: &str = "page-fill.log";
    const CAP_BYTES: u64 = 200 * 1024;
    const KEEP_LINES: usize = 400;
    let path = dir.join(PATH);
    if std::fs::metadata(&path).map(|meta| meta.len()).unwrap_or(0) > CAP_BYTES
        && let Ok(text) = std::fs::read_to_string(&path)
    {
        let lines: Vec<&str> = text.lines().collect();
        if lines.len() > KEEP_LINES {
            let kept = lines[lines.len() - KEEP_LINES..].join("\n") + "\n";
            let _ = std::fs::write(&path, kept);
        }
    }
    let epoch_ms = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|span| span.as_millis())
        .unwrap_or(0);
    if let Ok(mut file) = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(&path)
    {
        let pid = std::process::id();
        let _ = writeln!(
            file,
            "{epoch_ms} pid={pid} page={page} event={event} {detail}"
        );
    }
}

/// The cached file for the first screenful of roster heroes: disk
/// only, never the network. The paint below reads this, so rows
/// appear the moment the listing lands; missing heroes warm up
/// behind the paint instead of holding it.
fn roster_cached_heroes(items: &[ListingItem]) -> Vec<Option<std::path::PathBuf>> {
    items
        .iter()
        .enumerate()
        .map(|(index, item)| {
            if index < super::images::HERO_LANES {
                item.image_url
                    .as_deref()
                    .and_then(super::images::fetch_hero_cached)
            } else {
                None
            }
        })
        .collect()
}

/// Warm a painted roster's dialog store behind the paint: parallel
/// downloads, no page ticket held, so pressing elsewhere still
/// fills at once. The store update lands the artwork for dialogs
/// opened after it; the rows themselves never wait.
fn warm_dialog_heroes(
    chat: &Rc<Chat>,
    store_page: &str,
    items: &[ListingItem],
    heroes: &[Option<std::path::PathBuf>],
) {
    let missing: Vec<(usize, String)> = items
        .iter()
        .enumerate()
        .filter(|(index, _)| *index < super::images::HERO_LANES && heroes[*index].is_none())
        .filter_map(|(index, item)| item.image_url.clone().map(|url| (index, url)))
        .collect();
    if missing.is_empty() {
        return;
    }
    let store_page = store_page.to_owned();
    let log_page = store_page.clone();
    let expect = missing.len();
    super::app::dispatch(
        chat,
        move || {
            let start = Instant::now();
            let landed = super::images::fetch_heroes(missing);
            let warm_ms = start.elapsed().as_millis() as u64;
            (landed, warm_ms)
        },
        move |_chat, (landed, warm_ms)| {
            let warmed = landed.iter().filter(|(_, path)| path.is_some()).count();
            fill_log(
                &log_page,
                "heroes-warmed",
                &format!("expect={expect} warmed={warmed} warm_ms={warm_ms}"),
            );
            IDEA_STORE.with(|store| {
                if let Some(held) = store.borrow_mut().get_mut(&store_page) {
                    for (index, path) in landed {
                        if let Some(slot) = held.heroes.get_mut(index) {
                            *slot = path;
                        }
                    }
                }
            });
        },
    );
}

fn fill_service_listing<F>(
    ctx: &Ctx,
    page: &gtk4::Box,
    list: &gtk4::ListBox,
    op: Op,
    fetch: F,
) -> bool
where
    F: FnOnce(
            &muse_account::AccountClient,
        ) -> Result<muse_account::ServiceListing, muse_account::AccountError>
        + Send
        + 'static,
{
    let Some(chat) = ctx.chat.upgrade() else {
        return true;
    };
    let ctx_owned = ctx.clone();
    // Held by value for the answer closure: the web view's entry point waits
    // on a read, so the page has to outlive the dispatch.
    let page_owned = page.clone();
    let page_name = list.widget_name().to_string();
    let page_name = page_name
        .strip_suffix("-list")
        .unwrap_or(&page_name)
        .to_owned();
    fill_log(&page_name, "visit", "");
    let ticket = match chat.page_begin(op) {
        Some(ticket) => ticket,
        None => {
            fill_log(&page_name, "skip-no-ticket", "");
            return false;
        }
    };
    let Some(client) = chat.client_handle() else {
        chat.page_accept(&ticket);
        fill_log(&page_name, "no-client", "");
        return false;
    };
    let list = list.clone();
    dispatch(
        &chat,
        move || {
            let start = Instant::now();
            let listing = fetch(&client)?;
            // The paint reads cache only: rows appear the moment the
            // listing lands, and the network never holds them.
            let heroes = roster_cached_heroes(&listing.items);
            let request_ms = start.elapsed().as_millis() as u64;
            Ok::<_, muse_account::AccountError>((listing, heroes, request_ms))
        },
        move |chat, answer| {
            if !chat.page_accept(&ticket) {
                fill_log(&page_name, "stale-answer-dropped", "");
                return;
            }
            // A failed listing read says so on the page: a blank list
            // with no sentence is indistinguishable from an empty one.
            let (listing, heroes, request_ms) = match answer {
                Ok(tuple) => tuple,
                Err(error) => {
                    fill_log(&page_name, "failed", &format!("error=\"{error}\""));
                    listing_failure(&list, title(&page_name), &error);
                    // The web view reports the same failure beside the rows
                    // it holds, never as an empty page.
                    if page_name == "ideas" {
                        IDEAS_STORE.with(|store| {
                            store.borrow_mut().error = Some(error.to_string());
                        });
                    }
                    return;
                }
            };
            // The dialog reads its unit from here: hold the listing
            // and heroes beside the rows on every fill.
            IDEA_STORE.with(|store| {
                store.borrow_mut().insert(
                    page_name.clone(),
                    IdeaStore {
                        items: listing.items.clone(),
                        heroes: heroes.clone(),
                    },
                );
            });
            paint_roster(&ctx_owned, &list, &page_name, &listing.items, &heroes, None);
            // Ideas keeps the roster the web view opens on, with `loaded`
            // beside it: an account with no ideas is a real answer that an
            // empty list alone cannot give.
            if page_name == "ideas" {
                IDEAS_STORE.with(|store| {
                    let mut held = store.borrow_mut();
                    held.ideas = listing.items.clone();
                    held.total = listing.total;
                    held.loaded = true;
                    held.error = None;
                });
            }
            // The web view's entry point stays off until a listing exists.
            if let Some(button) = find_widget(page_owned.upcast_ref(), &format!("{page_name}-web"))
                .and_then(|widget| widget.downcast::<gtk4::Button>().ok())
            {
                button.set_sensitive(!listing.items.is_empty() && crate::webui::available());
            }
            let cached = heroes.iter().filter(|hero| hero.is_some()).count();
            fill_log(
                &page_name,
                "painted",
                &format!(
                    "rows={} request_ms={request_ms} heroes_cached={cached}",
                    listing.items.len(),
                ),
            );
            warm_dialog_heroes(chat, &page_name, &listing.items, &heroes);
        },
    );
    true
}

fn fill_ideas(ctx: &Ctx, page: &gtk4::Box) -> bool {
    let Some(list) = named_list(page, "ideas-list") else {
        return true;
    };
    fill_service_listing(ctx, page, &list, Op::Ideas, |client| client.ideas())
}

/// Fill the Goals page: the roster plus the Tracking section under
/// one page ticket. Two separate fills would race the single-flight
/// slot — the second begin lands while the first read is still in
/// flight, so its section never dispatches — so one worker reads
/// both and each section paints (or reports) on its own.
fn fill_goals(ctx: &Ctx, page: &gtk4::Box) -> bool {
    let Some(list) = named_list(page, "goals-list") else {
        return true;
    };
    let Some(tracking) = named_list(page, "goals-tracking-list") else {
        return fill_service_listing(ctx, page, &list, Op::Goals, |client| client.goals());
    };
    clear_list(&tracking);
    if let Some(old) = find_widget(page.upcast_ref(), "goals-tracking-more") {
        page.remove(&old);
    }
    let Some(chat) = ctx.chat.upgrade() else {
        return true;
    };
    let ctx_owned = ctx.clone();
    fill_log("goals", "visit", "sections=roster+tracking");
    let ticket = match chat.page_begin(Op::Goals) {
        Some(ticket) => ticket,
        None => {
            fill_log("goals", "skip-no-ticket", "sections=roster+tracking");
            return false;
        }
    };
    let Some(client) = chat.client_handle() else {
        chat.page_accept(&ticket);
        fill_log("goals", "no-client", "");
        return false;
    };
    let page_owned = page.clone();
    dispatch(
        &chat,
        move || {
            let goals_start = Instant::now();
            let goals = client.goals();
            // The roster paint reads cache only: rows appear the
            // moment the listing lands, and the network never holds
            // them.
            let heroes = goals
                .as_ref()
                .ok()
                .map(|listing| roster_cached_heroes(&listing.items))
                .unwrap_or_default();
            let goals_ms = goals_start.elapsed().as_millis() as u64;
            let tracked_start = Instant::now();
            let tracked = client.goals_tracking();
            let tracked_ms = tracked_start.elapsed().as_millis() as u64;
            (goals, tracked, heroes, goals_ms, tracked_ms)
        },
        move |chat, (goals, tracked, heroes, goals_ms, tracked_ms)| {
            if !chat.page_accept(&ticket) {
                fill_log("goals", "stale-answer-dropped", "sections=roster+tracking");
                return;
            }
            match goals {
                Err(error) => {
                    fill_log(
                        "goals",
                        "failed",
                        &format!("section=roster error=\"{error}\""),
                    );
                    listing_failure(&list, "Goals", &error);
                }
                Ok(listing) => {
                    // The dialog reads its goal from here: hold the
                    // listing and heroes beside the rows on every fill.
                    IDEA_STORE.with(|store| {
                        store.borrow_mut().insert(
                            "goals".to_owned(),
                            IdeaStore {
                                items: listing.items.clone(),
                                heroes: heroes.clone(),
                            },
                        );
                    });
                    paint_roster(&ctx_owned, &list, "goals", &listing.items, &heroes, None);
                    // The web view opens on exactly these rows, and its
                    // entry point stays off until some exist. A failed
                    // roster is not cached: the page keeps what it has.
                    GOAL_STORE.with(|store| {
                        let mut held = store.borrow_mut();
                        held.goals = listing.items.clone();
                        held.goals_total = listing.total;
                    });
                    if let Some(button) = find_widget(page_owned.upcast_ref(), "goals-web")
                        .and_then(|widget| widget.downcast::<gtk4::Button>().ok())
                    {
                        button
                            .set_sensitive(!listing.items.is_empty() && crate::webui::available());
                    }
                    let cached = heroes.iter().filter(|hero| hero.is_some()).count();
                    fill_log(
                        "goals",
                        "painted",
                        &format!(
                            "section=roster rows={} request_ms={goals_ms} heroes_cached={cached}",
                            listing.items.len(),
                        ),
                    );
                    warm_dialog_heroes(chat, "goals", &listing.items, &heroes);
                }
            }
            match tracked {
                Err(error) => {
                    fill_log(
                        "goals",
                        "failed",
                        &format!("section=tracking error=\"{error}\""),
                    );
                    listing_failure(&tracking, "Goals tracking", &error);
                    // The web view reports the same failure and keeps the
                    // Tracking rows the native page still shows: one failed
                    // read must not empty a section that is merely stale.
                    GOAL_STORE.with(|store| {
                        store.borrow_mut().tracking_error = Some(error.to_string());
                    });
                }
                Ok(listing) => {
                    IDEA_STORE.with(|store| {
                        store.borrow_mut().insert(
                            "goals-tracking".to_owned(),
                            IdeaStore {
                                items: listing.items.clone(),
                                heroes: vec![None; listing.items.len()],
                            },
                        );
                    });
                    paint_tracking(&ctx_owned, &tracking, &page_owned, &listing.items, 10);
                    GOAL_STORE.with(|store| {
                        let mut held = store.borrow_mut();
                        held.tracking = listing.items.clone();
                        held.tracking_total = listing.total;
                        held.tracking_error = None;
                    });
                    fill_log(
                        "goals",
                        "painted",
                        &format!(
                            "section=tracking rows={} request_ms={tracked_ms}",
                            listing.items.len(),
                        ),
                    );
                }
            }
        },
    );
    true
}

/// Paint the Tracking section's first `shown` rows plus the "Show
/// more" expander while rows remain. Row taps resolve through the
/// tracking store, so indices stay global across expansions.
fn paint_tracking(
    ctx: &Ctx,
    list: &gtk4::ListBox,
    page: &gtk4::Box,
    items: &[ListingItem],
    shown: usize,
) {
    clear_list(list);
    if let Some(old) = find_widget(page.upcast_ref(), "goals-tracking-more") {
        page.remove(&old);
    }
    for (index, item) in items.iter().enumerate().take(shown) {
        list.append(&goal_row(ctx, item, index));
    }
    if items.len() > shown {
        let more = gtk4::Button::with_label(&format!("Show {} more", items.len() - shown));
        more.set_widget_name("goals-tracking-more");
        more.add_css_class("flat");
        more.set_halign(gtk4::Align::Start);
        page.append(&more);
        let ctx_owned = ctx.clone();
        let list_owned = list.clone();
        let page_owned = page.clone();
        let items = items.to_vec();
        more.connect_clicked(move |_| {
            paint_tracking(&ctx_owned, &list_owned, &page_owned, &items, shown + 10);
        });
    }
}

/// A search visit invites a query; nothing dispatches until Search.
fn fill_search_hint(page: &gtk4::Box) -> bool {
    let Some(list) = named_list(page, "search-list") else {
        return true;
    };
    clear_list(&list);
    empty_note(
        &list,
        "Search every conversation in the account. A result opens its conversation in Chat.",
    );
    true
}

/// Run one account-wide conversation search. A result button opens
/// its conversation: the id becomes the chat's thread scope, and the
/// reader lands in Chat.
fn do_search(ctx: &Ctx, chat: &Rc<Chat>, page: &gtk4::Box) -> bool {
    let Some(list) = named_list(page, "search-list") else {
        return true;
    };
    let query = {
        find_widget(page.upcast_ref(), "search-query")
            .and_then(|widget| widget.downcast::<gtk4::Entry>().ok())
            .map(|entry| entry.text().to_string())
            .unwrap_or_default()
    };
    if query.trim().is_empty() {
        clear_list(&list);
        empty_note(&list, "Type words to search for first.");
        return true;
    }
    fill_log("search", "visit", "");
    let ticket = match chat.page_begin(Op::Search) {
        Some(ticket) => ticket,
        None => {
            fill_log("search", "skip-no-ticket", "");
            return false;
        }
    };
    let Some(client) = chat.client_handle() else {
        chat.page_accept(&ticket);
        fill_log("search", "no-client", "");
        return false;
    };
    let ctx = ctx.clone();
    let page_weak = page.downgrade();
    // The fetch closure takes the query; the paint reports it back, so the
    // web cache names the words that produced these rows.
    let query_for_paint = query.clone();
    dispatch(
        chat,
        move || {
            let start = Instant::now();
            let found = client.search(&query)?;
            // The paint reads cache only: rows appear the moment the
            // results land, and the network never holds them.
            let heroes = roster_cached_heroes(&found.items);
            let request_ms = start.elapsed().as_millis() as u64;
            Ok::<_, muse_account::AccountError>((found, heroes, request_ms))
        },
        move |chat, answer| {
            if !chat.page_accept(&ticket) {
                fill_log("search", "stale-answer-dropped", "");
                return;
            }
            let (found, heroes, request_ms) = match answer {
                Ok(tuple) => tuple,
                Err(error) => {
                    fill_log("search", "failed", &format!("error=\"{error}\""));
                    // The failure travels with the query: the web page shows
                    // the words that failed beside the reason.
                    search_cache(HeldSearch {
                        query: query_for_paint,
                        loaded: true,
                        error: Some(error.to_string()),
                        ..HeldSearch::default()
                    });
                    if let Some(page) = page_weak.upgrade()
                        && let Some(button) = named_button(&page, "search-web")
                    {
                        button.set_sensitive(crate::webui::available());
                    }
                    listing_failure(&list, "Search", &error);
                    return;
                }
            };
            // The web cache is filled from the same listing the list
            // paints, so the two cannot word a row differently.
            search_cache(held_search_from(&query_for_paint, &found));
            if let Some(page) = page_weak.upgrade()
                && let Some(button) = named_button(&page, "search-web")
            {
                button.set_sensitive(crate::webui::available());
            }
            clear_list(&list);
            if found.items.is_empty() {
                empty_note(&list, "No matches.");
                fill_log("search", "painted", "rows=0");
                return;
            }
            // Each visit takes a generation so the download pass below
            // touches only its own rows.
            let generation = SEARCH_GEN.with(|slot| {
                let next = slot.get().wrapping_add(1);
                slot.set(next);
                next
            });
            for (index, (item, hero)) in found.items.iter().zip(heroes.iter()).enumerate() {
                let id = item.id.clone().unwrap_or_default();
                if id.is_empty() {
                    continue;
                }
                let open = gtk4::Button::new();
                open.set_widget_name(&format!("search-row:{generation}:{index}"));
                open.set_child(Some(&listing_row(item, hero.as_deref())));
                open.set_has_frame(false);
                let ctx = ctx.clone();
                open.connect_clicked(move |_| {
                    if let Some(chat) = ctx.chat.upgrade() {
                        chat.switch_thread(Some(id.clone()));
                    }
                    go_chat(&ctx);
                });
                list.append(&open);
            }
            // The network fills the first screenful behind the paint:
            // no page ticket is held while downloads run, so pressing
            // elsewhere still fills at once.
            let missing: Vec<(usize, String)> = found
                .items
                .iter()
                .enumerate()
                .filter(|(index, _)| *index < super::images::HERO_LANES && heroes[*index].is_none())
                .filter_map(|(index, item)| item.image_url.clone().map(|url| (index, url)))
                .collect();
            fill_log(
                "search",
                "painted",
                &format!(
                    "rows={} request_ms={request_ms} heroes_missing={}",
                    found.items.len(),
                    missing.len(),
                ),
            );
            if !missing.is_empty() {
                let items = found.items.clone();
                let list_weak = list.downgrade();
                let expect = missing.len();
                super::app::dispatch(
                    chat,
                    move || {
                        let start = Instant::now();
                        let landed = super::images::fetch_heroes(missing);
                        let warm_ms = start.elapsed().as_millis() as u64;
                        (landed, warm_ms)
                    },
                    move |_chat, (landed, warm_ms)| {
                        let warmed = landed.iter().filter(|(_, path)| path.is_some()).count();
                        fill_log(
                            "search",
                            "heroes-landed",
                            &format!("expect={expect} warmed={warmed} warm_ms={warm_ms}"),
                        );
                        let Some(list) = list_weak.upgrade() else {
                            return;
                        };
                        for (index, path) in landed {
                            let Some(path) = path else { continue };
                            let Some(item) = items.get(index) else {
                                continue;
                            };
                            // Framed rows render live markup, never a
                            // hero picture: leave their frame alone.
                            if item
                                .widget_html
                                .as_deref()
                                .is_some_and(|html| !html.is_empty())
                            {
                                continue;
                            }
                            let name = format!("search-row:{generation}:{index}");
                            if let Some(row) = find_widget(list.upcast_ref(), &name)
                                .and_then(|widget| widget.downcast::<gtk4::Button>().ok())
                            {
                                row.set_child(Some(&listing_row(item, Some(&path))));
                            }
                        }
                    },
                );
            }
        },
    );
    true
}

/// Land in Chat: show the page, select it in the sidebar.
fn go_chat(ctx: &Ctx) {
    ctx.stack.set_visible_child_name("chat");
    if let Some(first) = ctx.sidebar.row_at_index(0) {
        ctx.sidebar.select_row(Some(&first));
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    /// The Feed page's unit-detail path, driven through the real widget tree:
    /// the heading and label stay hidden until a unit is read, a held card's
    /// "Read this unit" button and a search-result row both start that read,
    /// a refusal shows both, and a card with no unit id gets no button.
    ///
    /// GTK needs a display, and it initializes only once per process,
    /// from a single thread, so this check never initializes it here: it
    /// re-runs itself in a child process -- with this shell's own display
    /// variables when it has them, else with DISPLAY pointed at the first
    /// X (or Wayland) socket this machine owns -- and the child runs the
    /// assertions. If no display can be brought up the check fails with
    /// every attempt named.
    /// Ignored in the plain suite, which has no display: CI runs it in
    /// the workflow's `xvfb-run` ignored-tests step.
    #[test]
    #[ignore]
    fn native_feed_unit_detail_is_hidden_until_a_read_and_reachable_from_cards() {
        const CHILD: &str = "MUSE_FEED_DETAIL_CHECK_CHILD";
        if std::env::var_os(CHILD).is_some() {
            gtk4::init().expect("the child was given a display");
            feed_unit_detail_widget_assertions();
            return;
        }
        // Never initialize GTK in this process: gtk4 initializes only
        // once per process, from a single thread, and another check may
        // own that thread. Every attempt here is a fresh child process.
        let mut tried: Vec<String> = Vec::new();
        let mut opened = false;
        if std::env::var_os("DISPLAY").is_some() || std::env::var_os("WAYLAND_DISPLAY").is_some() {
            match feed_unit_check_child(|command| command) {
                Ok(true) => opened = true,
                Ok(false) => {
                    tried.push("the ambient environment (the child check failed)".to_owned())
                }
                Err(error) => tried.push(format!("the ambient environment ({error})")),
            }
        }
        for display in 0..10 {
            if opened {
                break;
            }
            if !std::path::Path::new(&format!("/tmp/.X11-unix/X{display}")).exists() {
                continue;
            }
            match feed_unit_check_child(|command| {
                command
                    .env("DISPLAY", format!(":{display}"))
                    .env("GDK_BACKEND", "x11")
            }) {
                Ok(true) => {
                    opened = true;
                    break;
                }
                Ok(false) => tried.push(format!("X display :{display} (the child check failed)")),
                Err(error) => tried.push(format!("X display :{display} ({error})")),
            }
        }
        if !opened && let Some(runtime) = std::env::var_os("XDG_RUNTIME_DIR") {
            for display in 0..4 {
                let name = format!("wayland-{display}");
                if !std::path::Path::new(&runtime).join(&name).exists() {
                    continue;
                }
                match feed_unit_check_child(|command| {
                    command
                        .env("WAYLAND_DISPLAY", &name)
                        .env("GDK_BACKEND", "wayland")
                }) {
                    Ok(true) => {
                        opened = true;
                        break;
                    }
                    Ok(false) => {
                        tried.push(format!("Wayland socket {name} (the child check failed)"))
                    }
                    Err(error) => tried.push(format!("Wayland socket {name} ({error})")),
                }
            }
        }
        assert!(
            opened,
            "GTK could not be brought up for the Feed page check; tried: {}. \
             No usable X or Wayland display was reachable from this shell and \
             the child runs failed. CI supplies one with `xvfb-run`, which \
             exports DISPLAY before `cargo test`.",
            tried.join(", ")
        );
    }

    /// Run this test again as a child with the display variables `set` gives
    /// it, so the parent's environment is never mutated. `Ok(true)` means the
    /// child ran the widget assertions and passed.
    fn feed_unit_check_child(
        set: impl FnOnce(&mut std::process::Command) -> &mut std::process::Command,
    ) -> std::io::Result<bool> {
        const CHILD: &str = "MUSE_FEED_DETAIL_CHECK_CHILD";
        const NAME: &str =
            "pages::tests::native_feed_unit_detail_is_hidden_until_a_read_and_reachable_from_cards";
        let mut command =
            std::process::Command::new(std::env::current_exe().map_err(std::io::Error::other)?);
        command
            .args([NAME, "--exact", "--nocapture", "--include-ignored"])
            .env(CHILD, "1");
        set(&mut command);
        Ok(command.status()?.success())
    }

    /// The assertions themselves, in whichever process owns a GTK display.
    fn feed_unit_detail_widget_assertions() {
        eprintln!("muse: feed detail check: driving the real Feed page");
        feed_unit_cache(HeldFeedUnitDetail::default());
        feed_search_cache(HeldFeedSearch::default());
        let chat =
            crate::app::Chat::build(gtk4::ListBox::new(), crate::composer::ComposerRow::build());
        let ctx = Ctx {
            chat: std::rc::Rc::downgrade(&chat),
            stack: gtk4::Stack::new(),
            sidebar: gtk4::ListBox::new(),
            history: gtk4::ListBox::new(),
            profile_name: gtk4::Label::new(None),
            rail: Vec::new(),
            show_signin: std::rc::Rc::new(|| {}) as std::rc::Rc<dyn Fn()>,
            updates: std::rc::Rc::new(std::cell::RefCell::new(
                crate::update::UpdateCheck::default(),
            )),
        };
        show(&ctx, "feed");
        let page = ctx
            .stack
            .child_by_name("feed")
            .expect("the feed page builds")
            .downcast::<gtk4::Box>()
            .expect("the feed page is a box");
        let heading = find_widget(page.upcast_ref(), "feed-unit-heading").expect("heading exists");
        let detail = find_widget(page.upcast_ref(), "feed-unit-detail").expect("detail exists");
        assert!(!heading.is_visible(), "no heading before a read");
        assert!(!detail.is_visible(), "no detail before a read");

        // Two held cards: one with a unit id, one without. Only the first may
        // gain a read press.
        let listing = ServiceListing {
            total: 2,
            recognized: 2,
            skipped: 0,
            items: vec![
                ListingItem {
                    id: Some("d232bf3f-82aa-40e1-92d5-541005e75e56".into()),
                    title: "A held unit".into(),
                    body: Some("Plain body".into()),
                    category: Some("Cybersecurity".into()),
                    ..Default::default()
                },
                ListingItem {
                    id: None,
                    title: "A row with no id".into(),
                    ..Default::default()
                },
            ],
            ..Default::default()
        };
        let list = named_list(&page, "feed-list").expect("feed list exists");
        paint_feed_now(&ctx, &list, None, None, &listing);
        let reads: Vec<gtk4::Button> = feed_buttons(page.upcast_ref())
            .into_iter()
            .filter(|button| button.label().as_deref() == Some("Read this unit"))
            .collect();
        assert_eq!(reads.len(), 1, "only the card with a unit id gains a press");

        // Pressing it starts the read; with no account link the answer is a
        // refusal, and a refusal is a real answer that shows both.
        reads[0].emit_clicked();
        assert!(
            heading.is_visible(),
            "a refusal is an answer: heading shows"
        );
        assert!(detail.is_visible(), "a refusal is an answer: label shows");
        let refused = detail
            .clone()
            .downcast::<gtk4::Label>()
            .expect("detail is a label");
        assert!(
            refused.text().contains("Link your account first"),
            "the refusal's own words: {}",
            refused.text()
        );

        // A read landing paints the projected detail, never markup.
        let answer = muse_account::FeedUnitAnswer {
            unit: muse_account::FeedUnitDetail {
                unit_id: "d232bf3f-82aa-40e1-92d5-541005e75e56".into(),
                title: "A read unit".into(),
                kicker: "Keys baked in".into(),
                body_md: "Plain body".into(),
                category: "Cybersecurity".into(),
                edition_local_date: "2026-12-02".into(),
                why: "you follow Linux".into(),
                attachment_kind: "hero_image".into(),
                image_url: "https://example.com/hero.jpg".into(),
                social_source_name: "Threads".into(),
                social_source_icon_url: "https://example.com/threads.png".into(),
                ..Default::default()
            },
        };
        feed_unit_cache(held_feed_unit_from(&answer));
        repaint_feed_unit();
        let painted = detail.downcast::<gtk4::Label>().expect("detail is a label");
        assert!(heading.is_visible());
        assert!(painted.is_visible());
        assert!(painted.text().contains("A read unit"), "{}", painted.text());
        assert!(
            painted.text().contains("Graphic: hero_image"),
            "{}",
            painted.text()
        );
        assert!(
            painted
                .text()
                .contains("Image: https://example.com/hero.jpg")
                && painted.text().contains("Source: Threads"),
            "the payload's own picture and source reach the page: {}",
            painted.text()
        );
        assert!(
            !painted.text().contains("<div"),
            "markup never reaches the page"
        );

        // The write controls, on the page the app actually opens: each
        // press emits exactly the request its bridge op takes, and the
        // two-press controls send once per pair.
        assert_eq!(
            take_feed_writes(),
            vec![FeedWrite::Seen {
                unit_id: "d232bf3f-82aa-40e1-92d5-541005e75e56".into()
            }],
            "opening a unit sends its seen marker once"
        );

        // A hero unit's picture is a tap target: one press, one tap_image.
        let image = find_widget(page.upcast_ref(), "feed-unit-image")
            .and_then(|widget| widget.downcast::<gtk4::Button>().ok())
            .expect("the detail offers its image");
        assert!(image.is_visible(), "a hero unit shows the image press");
        image.emit_clicked();
        assert_eq!(
            take_feed_writes(),
            vec![FeedWrite::Tap {
                unit_id: "d232bf3f-82aa-40e1-92d5-541005e75e56".into(),
                kind: "tap_image".into()
            }],
            "the image press sends tap_image for the unit being read"
        );

        // Regenerate: the first press only arms, the second sends once.
        let regenerate = find_widget(page.upcast_ref(), "feed-regenerate")
            .and_then(|widget| widget.downcast::<gtk4::Button>().ok())
            .expect("the head row offers Regenerate");
        regenerate.emit_clicked();
        assert!(
            take_feed_writes().is_empty(),
            "the first Regenerate press only arms"
        );
        regenerate.emit_clicked();
        assert_eq!(
            take_feed_writes(),
            vec![FeedWrite::Regenerate],
            "one regenerate per two presses"
        );
        regenerate.emit_clicked();
        assert!(
            take_feed_writes().is_empty(),
            "the next press arms again instead of sending"
        );

        // Delete prompt: same arm, and it names the prompt read's own id.
        feed_cache(HeldFeed {
            prompt_id: "prompt-1".into(),
            ..Default::default()
        });
        let delete = find_widget(page.upcast_ref(), "feed-prompt-delete")
            .and_then(|widget| widget.downcast::<gtk4::Button>().ok())
            .expect("the prompt card offers Delete prompt");
        delete.emit_clicked();
        assert!(
            take_feed_writes().is_empty(),
            "the first delete press only arms"
        );
        delete.emit_clicked();
        assert_eq!(
            take_feed_writes(),
            vec![FeedWrite::DeletePrompt {
                prompt_id: "prompt-1".into()
            }],
            "one prompt delete per two presses, naming the held id"
        );

        // Reorder: only cards after the first move up, one request each.
        let pair = ServiceListing {
            total: 2,
            items: vec![
                ListingItem {
                    id: Some("u-1".into()),
                    title: "First".into(),
                    ..Default::default()
                },
                ListingItem {
                    id: Some("u-2".into()),
                    title: "Second".into(),
                    ..Default::default()
                },
            ],
            ..Default::default()
        };
        paint_feed_now(&ctx, &list, None, None, &pair);
        let ups: Vec<gtk4::Button> = feed_buttons(page.upcast_ref())
            .into_iter()
            .filter(|button| button.label().as_deref() == Some("Move up"))
            .collect();
        assert_eq!(ups.len(), 1, "only the second card can move up");
        ups[0].emit_clicked();
        assert_eq!(
            take_feed_writes(),
            vec![FeedWrite::Reorder {
                unit_id: "u-2".into(),
                position: 0
            }],
            "Move up sends the service's unit_id and the place it moves to"
        );

        // A search-result row is the other way in: one press starts the read.
        feed_unit_cache(HeldFeedUnitDetail::default());
        repaint_feed_unit();
        assert!(
            !heading.is_visible() && !painted.is_visible(),
            "a cleared detail hides both"
        );
        feed_search_cache(HeldFeedSearch {
            query: "unit".into(),
            units: vec![FeedSearchUnitView {
                unit_id: "d232bf3f-82aa-40e1-92d5-541005e75e56".into(),
                title: "A searched unit".into(),
                ..Default::default()
            }],
            requested: true,
            ..Default::default()
        });
        repaint_feed_search();
        let results = named_list(&page, "feed-search-results").expect("results exist");
        let row_press: Vec<gtk4::Button> = feed_buttons(results.upcast_ref())
            .into_iter()
            .filter(|button| {
                button
                    .label()
                    .is_some_and(|label| label.contains("A searched unit"))
            })
            .collect();
        assert_eq!(row_press.len(), 1, "one press per search row");
        row_press[0].emit_clicked();
        assert!(
            heading.is_visible(),
            "the row press starts a read (refusal here)"
        );
        assert!(painted.is_visible());

        // Leave the shared stores as a fresh process would find them.
        feed_unit_cache(HeldFeedUnitDetail::default());
        feed_search_cache(HeldFeedSearch::default());
    }

    /// Every button under `root`, in tree order.
    fn feed_buttons(root: &gtk4::Widget) -> Vec<gtk4::Button> {
        let mut found = Vec::new();
        if let Some(button) = root.downcast_ref::<gtk4::Button>() {
            found.push(button.clone());
        }
        let mut child = root.first_child();
        while let Some(current) = child {
            found.extend(feed_buttons(&current));
            child = current.next_sibling();
        }
        found
    }

    /// The Library page's space writes, driven the way the app drives them:
    /// the real page paints two space rows (one owned, one saved) and each
    /// press emits exactly the request its bridge op takes -- one per press
    /// for Save, one per armed pair for Remove saved, and neither write's
    /// arm is spent by the other.
    ///
    /// Ignored in the plain suite, which has no display: CI runs it in
    /// the workflow's `xvfb-run` ignored-tests step.
    #[test]
    #[ignore]
    fn native_library_space_writes_are_single_shot_and_armed() {
        const CHILD: &str = "MUSE_LIBRARY_WRITE_CHECK_CHILD";
        if std::env::var_os(CHILD).is_some() {
            gtk4::init().expect("the child was given a display");
            library_space_write_widget_assertions();
            return;
        }
        // Never initialize GTK in this process: gtk4 initializes only
        // once per process, from a single thread, and another check may
        // own that thread.
        // Every attempt here is a fresh child process.
        let mut tried: Vec<String> = Vec::new();
        let mut opened = false;
        if std::env::var_os("DISPLAY").is_some() || std::env::var_os("WAYLAND_DISPLAY").is_some() {
            match library_write_check_child(|command| command) {
                Ok(true) => opened = true,
                Ok(false) => {
                    tried.push("the ambient environment (the child check failed)".to_owned())
                }
                Err(error) => tried.push(format!("the ambient environment ({error})")),
            }
        }
        for display in 0..10 {
            if opened {
                break;
            }
            if !std::path::Path::new(&format!("/tmp/.X11-unix/X{display}")).exists() {
                continue;
            }
            match library_write_check_child(|command| {
                command
                    .env("DISPLAY", format!(":{display}"))
                    .env("GDK_BACKEND", "x11")
            }) {
                Ok(true) => {
                    opened = true;
                    break;
                }
                Ok(false) => tried.push(format!("X display :{display} (the child check failed)")),
                Err(error) => tried.push(format!("X display :{display} ({error})")),
            }
        }
        if !opened && let Some(runtime) = std::env::var_os("XDG_RUNTIME_DIR") {
            for display in 0..4 {
                let name = format!("wayland-{display}");
                if !std::path::Path::new(&runtime).join(&name).exists() {
                    continue;
                }
                match library_write_check_child(|command| {
                    command
                        .env("WAYLAND_DISPLAY", &name)
                        .env("GDK_BACKEND", "wayland")
                }) {
                    Ok(true) => {
                        opened = true;
                        break;
                    }
                    Ok(false) => {
                        tried.push(format!("Wayland socket {name} (the child check failed)"))
                    }
                    Err(error) => tried.push(format!("Wayland socket {name} ({error})")),
                }
            }
        }
        assert!(
            opened,
            "GTK could not be brought up for the Library page check; tried: {}. \
             No usable X or Wayland display was reachable from this shell and \
             the child runs failed. CI supplies one with `xvfb-run`, which \
             exports DISPLAY before `cargo test`.",
            tried.join(", ")
        );
    }

    fn library_write_check_child(
        set: impl FnOnce(&mut std::process::Command) -> &mut std::process::Command,
    ) -> std::io::Result<bool> {
        const CHILD: &str = "MUSE_LIBRARY_WRITE_CHECK_CHILD";
        const NAME: &str = "pages::tests::native_library_space_writes_are_single_shot_and_armed";
        let mut command =
            std::process::Command::new(std::env::current_exe().map_err(std::io::Error::other)?);
        command
            .args([NAME, "--exact", "--nocapture", "--include-ignored"])
            .env(CHILD, "1")
            // A display this process may not use must not print a failed
            // result into the parent's log: the parent is the check, and
            // its `tried` list already says which display refused.
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null());
        set(&mut command);
        Ok(command.status()?.success())
    }

    fn library_space_write_widget_assertions() {
        eprintln!("muse: library space write check: driving the real Library page");
        // A fresh process's stores, so a prior check cannot colour this one.
        let _ = take_space_writes();
        let _ = take_space_reads();
        let chat =
            crate::app::Chat::build(gtk4::ListBox::new(), crate::composer::ComposerRow::build());
        let ctx = Ctx {
            chat: std::rc::Rc::downgrade(&chat),
            stack: gtk4::Stack::new(),
            sidebar: gtk4::ListBox::new(),
            history: gtk4::ListBox::new(),
            profile_name: gtk4::Label::new(None),
            rail: Vec::new(),
            show_signin: std::rc::Rc::new(|| {}) as std::rc::Rc<dyn Fn()>,
            updates: std::rc::Rc::new(std::cell::RefCell::new(
                crate::update::UpdateCheck::default(),
            )),
        };
        show(&ctx, "library");
        let page = ctx
            .stack
            .child_by_name("library")
            .expect("the library page builds")
            .downcast::<gtk4::Box>()
            .expect("the library page is a box");
        let list = named_list(&page, "library-list").expect("library list exists");
        let tabs = find_widget(page.upcast_ref(), "library-tabs")
            .and_then(|widget| widget.downcast::<gtk4::Box>().ok())
            .expect("library tabs exist");
        let entry = find_widget(page.upcast_ref(), "library-search")
            .and_then(|widget| widget.downcast::<gtk4::Entry>().ok())
            .expect("library search exists");
        let artifacts = vec![
            ArtifactSummary {
                artifact_ref: "space:owned-space".into(),
                title: "An owned space".into(),
                target_kind: Some("space".into()),
                slug: Some("owned-space".into()),
                can_share: true,
                ..Default::default()
            },
            ArtifactSummary {
                artifact_ref: "space:saved-space".into(),
                title: "A saved space".into(),
                target_kind: Some("space".into()),
                slug: Some("saved-space".into()),
                saved_space: true,
                ..Default::default()
            },
        ];
        paint_library(&ctx, &list, &tabs, &entry, &artifacts, "All", "");

        let save_owned = find_widget(page.upcast_ref(), "save:owned-space")
            .and_then(|widget| widget.downcast::<gtk4::Button>().ok())
            .expect("the owned space offers Save");
        let save_saved = find_widget(page.upcast_ref(), "save:saved-space")
            .and_then(|widget| widget.downcast::<gtk4::Button>().ok())
            .expect("the saved space also offers Save");
        assert!(
            find_widget(page.upcast_ref(), "saved-delete:owned-space").is_none(),
            "an owned row never wears the saved-space delete"
        );
        let remove = find_widget(page.upcast_ref(), "saved-delete:saved-space")
            .and_then(|widget| widget.downcast::<gtk4::Button>().ok())
            .expect("the saved row offers Remove saved");
        assert_eq!(remove.label().as_deref(), Some("Remove saved"));

        // Save: one press, one request -- never two, and the same press
        // repeated sends again rather than arming anything.
        save_owned.emit_clicked();
        assert_eq!(
            take_space_writes(),
            vec![SpaceWrite::Save {
                slug: "owned-space".into()
            }],
            "one Save press sends one space_save"
        );
        assert!(
            take_space_writes().is_empty(),
            "the recorded request is not replayed"
        );
        save_saved.emit_clicked();
        assert_eq!(
            take_space_writes(),
            vec![SpaceWrite::Save {
                slug: "saved-space".into()
            }],
            "Save names the row's own slug"
        );

        // Share status: a read, one request per press, never an arm and
        // never a write.
        let status = find_widget(page.upcast_ref(), "share-status:owned-space")
            .and_then(|widget| widget.downcast::<gtk4::Button>().ok())
            .expect("the owned space offers Share status");
        status.emit_clicked();
        assert_eq!(
            take_space_reads(),
            vec![SpaceRead::ShareStatus {
                slug: "owned-space".into()
            }],
            "one Share status press reads that space once"
        );
        assert!(
            take_space_reads().is_empty(),
            "the recorded read is not replayed"
        );
        assert!(
            take_space_writes().is_empty(),
            "Share status is a read and sends no write"
        );
        status.emit_clicked();
        assert_eq!(
            take_space_reads(),
            vec![SpaceRead::ShareStatus {
                slug: "owned-space".into()
            }],
            "every press is its own read, with no arm in between"
        );

        // Share review: the other read, one request per press.
        let review = find_widget(page.upcast_ref(), "share-review:owned-space")
            .and_then(|widget| widget.downcast::<gtk4::Button>().ok())
            .expect("the owned space offers Share review");
        review.emit_clicked();
        assert_eq!(
            take_space_reads(),
            vec![SpaceRead::ShareReview {
                slug: "owned-space".into()
            }],
            "one Share review press reads that space once"
        );
        assert!(
            take_space_reads().is_empty(),
            "the recorded review is not replayed"
        );
        assert!(
            take_space_writes().is_empty(),
            "Share review is a read and sends no write"
        );

        // Runtime render: a read of the space's own page, once per press.
        let render = find_widget(page.upcast_ref(), "cvm-render:owned-space")
            .and_then(|widget| widget.downcast::<gtk4::Button>().ok())
            .expect("the owned space offers Preview runtime");
        render.emit_clicked();
        assert_eq!(
            take_space_reads(),
            vec![SpaceRead::CvmRender {
                slug: "owned-space".into()
            }],
            "one Preview runtime press renders that space once"
        );
        assert!(
            take_space_reads().is_empty(),
            "the recorded render is not replayed"
        );
        assert!(
            take_space_writes().is_empty(),
            "Preview runtime is a read and sends no write"
        );

        // Fix share: a write, one request per press, never replayed.
        let fix = find_widget(page.upcast_ref(), "fix-share:owned-space")
            .and_then(|widget| widget.downcast::<gtk4::Button>().ok())
            .expect("the owned space offers Fix share");
        fix.emit_clicked();
        assert_eq!(
            take_space_writes(),
            vec![SpaceWrite::FixShare {
                slug: "owned-space".into()
            }],
            "one Fix share press sends one space_share_fix"
        );
        assert!(
            take_space_writes().is_empty(),
            "the recorded repair is not replayed"
        );
        assert!(
            take_space_reads().is_empty(),
            "Fix share is a write and sends no read"
        );

        // Remove saved: the first press only arms, the second sends once.
        remove.emit_clicked();
        assert!(
            take_space_writes().is_empty(),
            "the first Remove saved press only arms"
        );
        assert_eq!(
            remove.label().as_deref(),
            Some("Confirm remove"),
            "the armed row says so"
        );
        // A Save press in between must not spend the armed delete.
        save_owned.emit_clicked();
        assert_eq!(
            take_space_writes(),
            vec![SpaceWrite::Save {
                slug: "owned-space".into()
            }],
            "Save neither confirms nor cancels the armed saved delete"
        );
        remove.emit_clicked();
        assert_eq!(
            take_space_writes(),
            vec![SpaceWrite::SavedDelete {
                slug: "saved-space".into()
            }],
            "one Remove saved per two presses, naming the saved row"
        );
        assert_eq!(remove.label().as_deref(), Some("Remove saved"));
        remove.emit_clicked();
        assert!(
            take_space_writes().is_empty(),
            "the next press arms again instead of sending"
        );

        // Leave the shared arm and list as a fresh process would find them.
        saved_delete_forget();
        clear_list(&list);

        // The account signals: one press, one read each, no write.
        let _ = take_signal_reads();
        show(&ctx, "connectors");
        let connectors_page = ctx
            .stack
            .child_by_name("connectors")
            .expect("the connectors page builds")
            .downcast::<gtk4::Box>()
            .expect("the connectors page is a box");
        let channels_read = find_widget(connectors_page.upcast_ref(), "connectors-channels-read")
            .and_then(|widget| widget.downcast::<gtk4::Button>().ok())
            .expect("the connectors page offers Channel status");
        channels_read.emit_clicked();
        assert_eq!(
            take_signal_reads(),
            vec![SignalRead::Channels],
            "one Channel status press sends one channels_status read"
        );
        assert!(
            take_signal_reads().is_empty(),
            "the recorded channel read is not replayed"
        );
        assert!(
            take_space_writes().is_empty(),
            "Channel status is a read and sends no write"
        );

        show(&ctx, "settings");
        let settings_page = ctx
            .stack
            .child_by_name("settings")
            .expect("the settings page builds")
            .downcast::<gtk4::Box>()
            .expect("the settings page is a box");
        let invite_read = find_widget(settings_page.upcast_ref(), "settings-invite-read")
            .and_then(|widget| widget.downcast::<gtk4::Button>().ok())
            .expect("settings offers Invite badge");
        let training_read = find_widget(settings_page.upcast_ref(), "settings-training-read")
            .and_then(|widget| widget.downcast::<gtk4::Button>().ok())
            .expect("settings offers Training preference");
        invite_read.emit_clicked();
        assert_eq!(
            take_signal_reads(),
            vec![SignalRead::InviteBadge],
            "one Invite badge press sends one invite_badge read"
        );
        training_read.emit_clicked();
        assert_eq!(
            take_signal_reads(),
            vec![SignalRead::Training],
            "one Training preference press sends one product_improvements read"
        );
        assert!(
            take_signal_reads().is_empty(),
            "neither recorded settings read is replayed"
        );
        assert!(
            take_space_writes().is_empty(),
            "both settings signals are reads and send no write"
        );

        // The onboarding and chat-state reads: one press, one read each.
        let onboarding_reads = [
            (
                "settings-onboarding-state-read",
                SignalRead::OnboardingState,
            ),
            (
                "settings-onboarding-identity-read",
                SignalRead::OnboardingIdentity,
            ),
            (
                "settings-onboarding-questions-read",
                SignalRead::OnboardingQuestions,
            ),
            (
                "settings-onboarding-tasks-read",
                SignalRead::OnboardingTasks,
            ),
            (
                "settings-onboarding-variants-read",
                SignalRead::OnboardingVariants,
            ),
            ("settings-chat-themes-read", SignalRead::ChatThemes),
            ("settings-chat-unread-read", SignalRead::ChatUnread),
        ];
        for (name, expected) in onboarding_reads {
            let button = find_widget(settings_page.upcast_ref(), name)
                .and_then(|widget| widget.downcast::<gtk4::Button>().ok())
                .unwrap_or_else(|| panic!("settings offers {name}"));
            button.emit_clicked();
            assert_eq!(
                take_signal_reads(),
                vec![expected],
                "one press of {name} sends exactly one {expected:?} read"
            );
            assert!(
                take_signal_reads().is_empty(),
                "the {expected:?} read is not replayed"
            );
        }
        // Muse 14.1's ten panes: pressing one shows its body, and a pane with
        // a route behind it asks that route once -- no preload, no replay.
        let pane_stack = find_widget(settings_page.upcast_ref(), "settings-pane-stack")
            .and_then(|widget| widget.downcast::<gtk4::Stack>().ok())
            .expect("settings holds its pane stack");
        let pane_reads = [
            ("account", Some(SignalRead::AccountIdentity)),
            ("activity", Some(SignalRead::ActivityLog)),
            ("general", None),
            ("identity", Some(SignalRead::OnboardingIdentity)),
            ("media", None),
            ("models", Some(SignalRead::Models)),
            ("notifications", None),
            ("privacy", None),
            ("spaces", Some(SignalRead::Spaces)),
            ("voice", Some(SignalRead::Voices)),
        ];
        // The pressed pane's tab carries `current` -- the class the shell's
        // page puts on its own pill -- and the other nine drop it, so one tab,
        // not ten, says which pane is on screen.
        let pane_button = |slug: &str| {
            find_widget(settings_page.upcast_ref(), &format!("settings-pane-{slug}"))
                .and_then(|widget| widget.downcast::<gtk4::Button>().ok())
                .unwrap_or_else(|| panic!("settings offers the {slug} pane"))
        };
        let pane_slugs: Vec<&str> = pane_reads.iter().map(|(slug, _)| *slug).collect();
        // The panes whose read paints one line of its own; Identity's read
        // lands on the onboarding labels the page already carried.
        let pane_lines = ["account", "activity", "models", "spaces", "voice"];
        for (slug, read) in pane_reads {
            if pane_lines.contains(&slug) {
                // A pane that has a route says so before its press answers:
                // the line is "Not read yet.", never a made-up list.
                let line = find_widget(
                    settings_page.upcast_ref(),
                    &format!("settings-pane-{slug}-label"),
                )
                .and_then(|widget| widget.downcast::<gtk4::Label>().ok())
                .unwrap_or_else(|| panic!("the {slug} pane has a line label"));
                assert_eq!(
                    line.text().as_str(),
                    "Not read yet.",
                    "the {slug} pane says it has not read its route yet"
                );
            }
            let button = pane_button(slug);
            button.emit_clicked();
            for other in &pane_slugs {
                assert_eq!(
                    pane_button(other).has_css_class("current"),
                    *other == slug,
                    "the {slug} press marks {other}'s tab only when it is the pane shown"
                );
            }
            assert_eq!(
                pane_stack.visible_child_name().map(|name| name.to_string()),
                Some(format!("pane-{slug}")),
                "pressing {slug} shows its body"
            );
            let recorded = take_signal_reads();
            match read {
                Some(expected) => assert_eq!(
                    recorded,
                    vec![expected],
                    "one {slug} press sends exactly one {expected:?} read"
                ),
                None => assert!(
                    recorded.is_empty(),
                    "the route-less {slug} pane asks nothing"
                ),
            }
            assert!(
                take_signal_reads().is_empty(),
                "the {slug} pane's read is not replayed"
            );
            if read.is_none() {
                let note = find_widget(
                    settings_page.upcast_ref(),
                    &format!("settings-pane-{slug}-note"),
                )
                .and_then(|widget| widget.downcast::<gtk4::Label>().ok())
                .unwrap_or_else(|| panic!("the {slug} pane states its reason"));
                assert_eq!(
                    note.text().as_str(),
                    SETTINGS_PANE_NO_ROUTE,
                    "the {slug} pane prints the table's own reason"
                );
            }
        }

        // The Freebuff card lives in the Models pane and is a handoff, not a
        // model row: one press answers with the app's own sentence, and under
        // the test build it records the choice instead of launching anything.
        let freebuff_title = find_widget(settings_page.upcast_ref(), "settings-freebuff-title")
            .and_then(|widget| widget.downcast::<gtk4::Label>().ok())
            .expect("the Models pane carries the Freebuff card");
        assert_eq!(freebuff_title.text().as_str(), crate::freebuff::CARD_TITLE);
        let freebuff_note = find_widget(settings_page.upcast_ref(), "settings-freebuff-note")
            .and_then(|widget| widget.downcast::<gtk4::Label>().ok())
            .expect("the Freebuff card explains itself");
        assert_eq!(freebuff_note.text().as_str(), crate::freebuff::CARD_NOTE);
        let freebuff_open = find_widget(settings_page.upcast_ref(), "settings-freebuff-open")
            .and_then(|widget| widget.downcast::<gtk4::Button>().ok())
            .expect("the Freebuff card offers its one press");
        assert_eq!(
            freebuff_open.label().as_deref(),
            Some(crate::freebuff::BUTTON_LABEL)
        );
        freebuff_open.emit_clicked();
        let freebuff_status = find_widget(settings_page.upcast_ref(), "settings-freebuff-status")
            .and_then(|widget| widget.downcast::<gtk4::Label>().ok())
            .expect("the Freebuff card says what it opened");
        assert!(
            !freebuff_status.text().is_empty(),
            "the Freebuff press paints the app's own sentence"
        );

        // The row wraps rather than clipping: at a narrow width the ten tabs
        // need more rows, and at a wide one they still fit on one.
        let panes = find_widget(settings_page.upcast_ref(), "settings-panes")
            .and_then(|widget| widget.downcast::<gtk4::FlowBox>().ok())
            .expect("settings holds its pane row");
        let (_, wide, ..) = panes.measure(gtk4::Orientation::Vertical, 4000);
        let (_, narrow, ..) = panes.measure(gtk4::Orientation::Vertical, 240);
        assert!(
            narrow > wide,
            "the pane row takes more height at 240 px ({narrow} px) than at \
             4000 px ({wide} px), so it wraps instead of clipping"
        );

        let billing_read = find_widget(settings_page.upcast_ref(), "settings-billing-read")
            .and_then(|widget| widget.downcast::<gtk4::Button>().ok())
            .expect("settings offers Plan and billing");
        billing_read.emit_clicked();
        assert_eq!(
            take_signal_reads(),
            vec![SignalRead::Billing],
            "one Plan and billing press sends one billing read"
        );
        assert!(
            take_signal_reads().is_empty(),
            "the billing read is not replayed"
        );
        assert!(
            take_space_writes().is_empty(),
            "every onboarding and chat-state read leaves the write log empty"
        );

        // The three authorized Settings writes: one press, one write each.
        let _ = take_settings_writes();
        let theme_set = find_widget(settings_page.upcast_ref(), "settings-theme-set")
            .and_then(|widget| widget.downcast::<gtk4::Button>().ok())
            .expect("settings offers Set theme");
        theme_set.emit_clicked();
        assert_eq!(
            take_settings_writes(),
            vec![SettingsWrite::Theme {
                theme_id: "default".into()
            }],
            "one Set theme press sends one chat_theme_set with the typed id"
        );
        assert!(
            take_settings_writes().is_empty(),
            "the theme write is not replayed"
        );
        let badge_seen = find_widget(settings_page.upcast_ref(), "settings-badge-seen")
            .and_then(|widget| widget.downcast::<gtk4::Button>().ok())
            .expect("settings offers Mark badge seen");
        badge_seen.emit_clicked();
        assert_eq!(
            take_settings_writes(),
            vec![SettingsWrite::BadgeSeen { badge_version: 0 }],
            "one Mark badge seen press sends one invite_badge_seen with the typed version"
        );
        let training_save = find_widget(settings_page.upcast_ref(), "settings-training-save")
            .and_then(|widget| widget.downcast::<gtk4::Button>().ok())
            .expect("settings offers Save training");
        training_save.emit_clicked();
        assert_eq!(
            take_settings_writes(),
            vec![SettingsWrite::Training {
                training_enabled: false
            }],
            "one Save training press sends one product_training_set with the switch state"
        );
        assert!(
            take_settings_writes().is_empty(),
            "neither badge nor training write is replayed"
        );
        let system_read = find_widget(settings_page.upcast_ref(), "settings-system-read")
            .and_then(|widget| widget.downcast::<gtk4::Button>().ok())
            .expect("settings offers Read selected route");
        system_read.emit_clicked();
        assert_eq!(
            take_signal_reads(),
            vec![SignalRead::System("chat.history")],
            "one system read press sends exactly one whitelisted route"
        );
        assert!(
            take_signal_reads().is_empty(),
            "the system read is not replayed"
        );
        // The controls are grouped: reads, maintenance, destructive.
        let section = |name: &str| {
            find_widget(settings_page.upcast_ref(), name)
                .and_then(|widget| widget.downcast::<gtk4::Box>().ok())
                .unwrap_or_else(|| panic!("settings has a {name} section"))
        };
        let reads_section = section("settings-reads");
        let maintenance_section = section("settings-maintenance");
        let destructive_section = section("settings-destructive");
        // The onboarding and chat-state reads sit on the Identity pane, which
        // is where 14.1 shows them; the rest stay on the Account pane.
        let identity_pane = section("settings-pane-identity-body");
        let inside = |control: &gtk4::Widget, section: &gtk4::Box| {
            let mut cursor = control.parent();
            while let Some(node) = cursor {
                if node == *section.upcast_ref::<gtk4::Widget>() {
                    return true;
                }
                cursor = node.parent();
            }
            false
        };
        for (name, expected) in [
            ("settings-onboarding-state-read", &identity_pane),
            ("settings-system-read", &reads_section),
            ("settings-theme-set", &maintenance_section),
            ("settings-memory-consolidate", &maintenance_section),
            ("settings-ideas-reset", &destructive_section),
            ("settings-onboarding-reset", &destructive_section),
        ] {
            let control = find_widget(settings_page.upcast_ref(), name)
                .unwrap_or_else(|| panic!("settings offers {name}"));
            assert!(
                inside(&control, expected),
                "{name} sits in its group's section"
            );
        }

        // Two armed destructive controls: first press arms, second sends.
        let ideas_reset = find_widget(settings_page.upcast_ref(), "settings-ideas-reset")
            .and_then(|widget| widget.downcast::<gtk4::Button>().ok())
            .expect("settings offers Reset ideas");
        ideas_reset.emit_clicked();
        assert!(
            take_settings_writes().is_empty(),
            "the first Reset ideas press only arms"
        );
        ideas_reset.emit_clicked();
        assert_eq!(
            take_settings_writes(),
            vec![SettingsWrite::IdeasReset],
            "the second Reset ideas press sends exactly one ideas_reset"
        );
        assert!(
            take_settings_writes().is_empty(),
            "the ideas reset is not replayed"
        );
        let onboarding_reset = find_widget(settings_page.upcast_ref(), "settings-onboarding-reset")
            .and_then(|widget| widget.downcast::<gtk4::Button>().ok())
            .expect("settings offers Restart onboarding");
        onboarding_reset.emit_clicked();
        assert!(
            take_settings_writes().is_empty(),
            "the first Restart onboarding press only arms"
        );
        onboarding_reset.emit_clicked();
        assert_eq!(
            take_settings_writes(),
            vec![SettingsWrite::OnboardingReset],
            "the second Restart onboarding press sends exactly one onboarding_reset"
        );
        let onboarding_complete =
            find_widget(settings_page.upcast_ref(), "settings-onboarding-complete")
                .and_then(|widget| widget.downcast::<gtk4::Button>().ok())
                .expect("settings offers Finish onboarding");
        onboarding_complete.emit_clicked();
        assert_eq!(
            take_settings_writes(),
            vec![SettingsWrite::OnboardingComplete],
            "one Finish onboarding press sends exactly one onboarding_complete"
        );
        let memory_consolidate =
            find_widget(settings_page.upcast_ref(), "settings-memory-consolidate")
                .and_then(|widget| widget.downcast::<gtk4::Button>().ok())
                .expect("settings offers Consolidate memory");
        memory_consolidate.emit_clicked();
        assert_eq!(
            take_settings_writes(),
            vec![SettingsWrite::MemoryConsolidate],
            "one Consolidate memory press sends exactly one memory_consolidate"
        );
        let memory_reindex = find_widget(settings_page.upcast_ref(), "settings-memory-reindex")
            .and_then(|widget| widget.downcast::<gtk4::Button>().ok())
            .expect("settings offers Reindex memory");
        memory_reindex.emit_clicked();
        assert_eq!(
            take_settings_writes(),
            vec![SettingsWrite::MemoryReindex],
            "one Reindex memory press sends exactly one memory_reindex"
        );
        assert!(
            take_settings_writes().is_empty(),
            "neither memory request is replayed"
        );
        assert!(
            take_space_writes().is_empty(),
            "the Settings writes stay Settings writes"
        );
    }

    /// The Connectors page's disconnect, driven the way the app drives it:
    /// the real page paints two connector rows and the Disconnect press only
    /// sends on the second press of the same row, never twice, and arming one
    /// row moves the arm rather than confirming another.
    ///
    /// Ignored in the plain suite, which has no display: CI runs it in
    /// the workflow's `xvfb-run` ignored-tests step.
    #[test]
    #[ignore]
    fn native_connectors_disconnect_is_armed_and_single_shot() {
        const CHILD: &str = "MUSE_CONNECTOR_WRITE_CHECK_CHILD";
        if std::env::var_os(CHILD).is_some() {
            gtk4::init().expect("the child was given a display");
            connector_disconnect_widget_assertions();
            return;
        }
        // Never initialize GTK in this process: gtk4 initializes only
        // once per process, from a single thread, and another check may
        // own that thread.
        let mut tried: Vec<String> = Vec::new();
        let mut opened = false;
        if std::env::var_os("DISPLAY").is_some() || std::env::var_os("WAYLAND_DISPLAY").is_some() {
            match connector_write_check_child(|command| command) {
                Ok(true) => opened = true,
                Ok(false) => {
                    tried.push("the ambient environment (the child check failed)".to_owned())
                }
                Err(error) => tried.push(format!("the ambient environment ({error})")),
            }
        }
        for display in 0..10 {
            if opened {
                break;
            }
            if !std::path::Path::new(&format!("/tmp/.X11-unix/X{display}")).exists() {
                continue;
            }
            match connector_write_check_child(|command| {
                command
                    .env("DISPLAY", format!(":{display}"))
                    .env("GDK_BACKEND", "x11")
            }) {
                Ok(true) => opened = true,
                Ok(false) => tried.push(format!("X display :{display} (the child check failed)")),
                Err(error) => tried.push(format!("X display :{display} ({error})")),
            }
        }
        if !opened && let Some(runtime) = std::env::var_os("XDG_RUNTIME_DIR") {
            for display in 0..4 {
                let name = format!("wayland-{display}");
                if !std::path::Path::new(&runtime).join(&name).exists() {
                    continue;
                }
                match connector_write_check_child(|command| {
                    command
                        .env("WAYLAND_DISPLAY", &name)
                        .env("GDK_BACKEND", "wayland")
                }) {
                    Ok(true) => opened = true,
                    Ok(false) => {
                        tried.push(format!("Wayland socket {name} (the child check failed)"))
                    }
                    Err(error) => tried.push(format!("Wayland socket {name} ({error})")),
                }
            }
        }
        assert!(
            opened,
            "GTK could not be brought up for the Connectors page check; tried: {}. \
             No usable X or Wayland display was reachable from this shell and \
             the child runs failed. CI supplies one with `xvfb-run`, which \
             exports DISPLAY before `cargo test`.",
            tried.join(", ")
        );
    }

    fn connector_write_check_child(
        set: impl FnOnce(&mut std::process::Command) -> &mut std::process::Command,
    ) -> std::io::Result<bool> {
        const CHILD: &str = "MUSE_CONNECTOR_WRITE_CHECK_CHILD";
        const NAME: &str = "pages::tests::native_connectors_disconnect_is_armed_and_single_shot";
        let mut command =
            std::process::Command::new(std::env::current_exe().map_err(std::io::Error::other)?);
        command
            .args([NAME, "--exact", "--nocapture", "--include-ignored"])
            .env(CHILD, "1")
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null());
        set(&mut command);
        Ok(command.status()?.success())
    }

    fn connector_disconnect_widget_assertions() {
        eprintln!("muse: connector write check: driving the real Connectors page");
        let _ = take_connector_writes();
        connectors_cache(HeldConnectors {
            loaded: true,
            connectors: vec![
                ConnectorRowView {
                    id: "connector-a".into(),
                    name: "Alpha".into(),
                    state: "connected".into(),
                    ..Default::default()
                },
                ConnectorRowView {
                    id: "connector-b".into(),
                    name: "Beta".into(),
                    state: "connected".into(),
                    ..Default::default()
                },
            ],
            custom: vec![CustomConnectorView {
                name: "custom.acme".into(),
                hosts: vec!["api.acme.test".into()],
                schema: "mcp".into(),
                mode: "stdio".into(),
                connected: false,
                disabled: false,
            }],
            ..Default::default()
        });
        let chat =
            crate::app::Chat::build(gtk4::ListBox::new(), crate::composer::ComposerRow::build());
        let ctx = Ctx {
            chat: std::rc::Rc::downgrade(&chat),
            stack: gtk4::Stack::new(),
            sidebar: gtk4::ListBox::new(),
            history: gtk4::ListBox::new(),
            profile_name: gtk4::Label::new(None),
            rail: Vec::new(),
            show_signin: std::rc::Rc::new(|| {}) as std::rc::Rc<dyn Fn()>,
            updates: std::rc::Rc::new(std::cell::RefCell::new(
                crate::update::UpdateCheck::default(),
            )),
        };
        show(&ctx, "connectors");
        let page = ctx
            .stack
            .child_by_name("connectors")
            .expect("the connectors page builds")
            .downcast::<gtk4::Box>()
            .expect("the connectors page is a box");
        let disconnect_a = find_widget(page.upcast_ref(), "disconnect:connector-a")
            .and_then(|widget| widget.downcast::<gtk4::Button>().ok())
            .expect("the Alpha row offers Disconnect");
        let disconnect_b = find_widget(page.upcast_ref(), "disconnect:connector-b")
            .and_then(|widget| widget.downcast::<gtk4::Button>().ok())
            .expect("the Beta row offers Disconnect");
        assert_eq!(disconnect_a.label().as_deref(), Some("Disconnect"));

        // First press arms only; arming the other row moves the arm there.
        disconnect_a.emit_clicked();
        assert!(
            take_connector_writes().is_empty(),
            "the first Disconnect press only arms"
        );
        assert_eq!(disconnect_a.label().as_deref(), Some("Confirm disconnect"));
        disconnect_b.emit_clicked();
        assert!(
            take_connector_writes().is_empty(),
            "arming another row sends nothing"
        );
        assert_eq!(
            disconnect_a.label().as_deref(),
            Some("Disconnect"),
            "only the armed row wears the confirmation"
        );
        assert_eq!(disconnect_b.label().as_deref(), Some("Confirm disconnect"));

        // The second press on the same row sends once, naming its own id.
        disconnect_b.emit_clicked();
        assert_eq!(
            take_connector_writes(),
            vec![ConnectorWrite::Disconnect {
                connector_id: "connector-b".into()
            }],
            "one connector_disconnect per two presses, naming that connector"
        );
        assert!(
            take_connector_writes().is_empty(),
            "the recorded request is not replayed"
        );
        assert_eq!(disconnect_b.label().as_deref(), Some("Disconnect"));
        disconnect_b.emit_clicked();
        assert!(
            take_connector_writes().is_empty(),
            "the next press arms again instead of sending"
        );

        // The custom row's Delete is its own arm: the connector disconnect
        // arm (currently on Beta) neither confirms nor cancels it.
        let delete_custom = find_widget(page.upcast_ref(), "delete-custom:custom.acme")
            .and_then(|widget| widget.downcast::<gtk4::Button>().ok())
            .expect("the custom row offers Delete custom");
        assert_eq!(delete_custom.label().as_deref(), Some("Delete custom"));
        delete_custom.emit_clicked();
        assert!(
            take_connector_writes().is_empty(),
            "the first custom Delete press only arms"
        );
        assert_eq!(delete_custom.label().as_deref(), Some("Confirm delete"));
        disconnect_a.emit_clicked();
        assert!(
            take_connector_writes().is_empty(),
            "arming a connector row sends nothing here either"
        );
        assert_eq!(
            delete_custom.label().as_deref(),
            Some("Confirm delete"),
            "the connector arm does not spend the custom row's arm"
        );
        delete_custom.emit_clicked();
        assert_eq!(
            take_connector_writes(),
            vec![ConnectorWrite::DeleteCustom {
                name: "custom.acme".into()
            }],
            "one custom_connector_delete per two presses, naming that custom connector"
        );
        assert!(
            take_connector_writes().is_empty(),
            "the recorded custom delete is not replayed"
        );
        assert_eq!(delete_custom.label().as_deref(), Some("Delete custom"));
        delete_custom.emit_clicked();
        assert!(
            take_connector_writes().is_empty(),
            "the next custom press arms again instead of sending"
        );

        connector_disconnect_forget();
        custom_delete_forget();
        connectors_cache(HeldConnectors::default());
    }

    /// Quick Chat's surface, driven the way a reader drives it: a blank press
    /// hands nothing to the send path, a press with words sends exactly once
    /// through the chat panel's own path, a refusal is visible beside the entry
    /// and leaves the reader's composer draft untouched, the reply line follows
    /// the transcript as a streamed reply grows, and Close only hides the
    /// window.
    ///
    /// Needs a display, and always runs in a child process: GTK may be
    /// initialized only once per process, from one thread -- a second
    /// `gtk4::init` on another test thread aborts. The child also keeps
    /// this process's environment untouched, as the workspace's
    /// `env_guard` requires.
    ///
    /// Ignored in the plain suite, which has no display: CI runs it in
    /// the workflow's `xvfb-run` ignored-tests step.
    #[test]
    #[ignore]
    fn native_quick_chat_sends_once_and_follows_the_stream() {
        const CHILD: &str = "MUSE_QUICK_CHAT_CHECK_CHILD";
        if std::env::var_os(CHILD).is_some() {
            // A display this process cannot open is not a failure of the
            // surface: say so with the parent's "try the next one" code.
            if gtk4::init().is_err() {
                std::process::exit(77);
            }
            quick_chat_widget_assertions();
            return;
        }
        let mut tried: Vec<String> = Vec::new();
        let mut opened = false;
        // The display this shell already has, if any: CI's `xvfb-run` exports
        // it, and a desktop session's own display is passed through as it is.
        if std::env::var_os("DISPLAY").is_some() || std::env::var_os("WAYLAND_DISPLAY").is_some() {
            match quick_chat_check_child(|command| command) {
                Ok(true) => opened = true,
                Ok(false) => tried.push("the ambient display (the child check failed)".to_owned()),
                Err(error) => tried.push(format!("the ambient display ({error})")),
            }
        }
        for display in 0..10 {
            if !std::path::Path::new(&format!("/tmp/.X11-unix/X{display}")).exists() {
                continue;
            }
            match quick_chat_check_child(|command| {
                command
                    .env("DISPLAY", format!(":{display}"))
                    .env("GDK_BACKEND", "x11")
            }) {
                Ok(true) => {
                    opened = true;
                    break;
                }
                Ok(false) => tried.push(format!("X display :{display} (the child check failed)")),
                Err(error) => tried.push(format!("X display :{display} ({error})")),
            }
        }
        if !opened && let Some(runtime) = std::env::var_os("XDG_RUNTIME_DIR") {
            for display in 0..4 {
                let name = format!("wayland-{display}");
                if !std::path::Path::new(&runtime).join(&name).exists() {
                    continue;
                }
                match quick_chat_check_child(|command| {
                    command
                        .env("WAYLAND_DISPLAY", &name)
                        .env("GDK_BACKEND", "wayland")
                }) {
                    Ok(true) => {
                        opened = true;
                        break;
                    }
                    Ok(false) => {
                        tried.push(format!("Wayland socket {name} (the child check failed)"))
                    }
                    Err(error) => tried.push(format!("Wayland socket {name} ({error})")),
                }
            }
        }
        assert!(
            opened,
            "GTK could not be brought up for the Quick Chat check; tried: {}.",
            tried.join(", ")
        );
    }

    /// Run this test again as a child with the display variables `set` gives
    /// it, so the parent's environment is never mutated.
    fn quick_chat_check_child(
        set: impl FnOnce(&mut std::process::Command) -> &mut std::process::Command,
    ) -> std::io::Result<bool> {
        const CHILD: &str = "MUSE_QUICK_CHAT_CHECK_CHILD";
        const NAME: &str = "pages::tests::native_quick_chat_sends_once_and_follows_the_stream";
        let mut command =
            std::process::Command::new(std::env::current_exe().map_err(std::io::Error::other)?);
        command
            .args([NAME, "--exact", "--nocapture", "--include-ignored"])
            .env(CHILD, "1");
        set(&mut command);
        let status = command.status()?;
        // The child's "this display cannot carry GTK" code: try the next one.
        if status.code() == Some(77) {
            return Ok(false);
        }
        Ok(status.success())
    }

    /// The assertions themselves, in whichever process owns a GTK display.
    fn quick_chat_widget_assertions() {
        eprintln!("muse: quick chat check: driving the real surface");
        let _ = take_quick_sends();
        chat_cache(HeldChat::default());
        // A panel with no client: nothing this check presses can reach the
        // wire, so a send here is the refusal path and nothing else.
        let chat =
            crate::app::Chat::build(gtk4::ListBox::new(), crate::composer::ComposerRow::build());
        let ctx = Ctx {
            chat: std::rc::Rc::downgrade(&chat),
            stack: gtk4::Stack::new(),
            sidebar: gtk4::ListBox::new(),
            history: gtk4::ListBox::new(),
            profile_name: gtk4::Label::new(None),
            rail: Vec::new(),
            show_signin: std::rc::Rc::new(|| {}) as std::rc::Rc<dyn Fn()>,
            updates: std::rc::Rc::new(std::cell::RefCell::new(
                crate::update::UpdateCheck::default(),
            )),
        };
        show_quick_chat(&ctx);
        let window = QUICK_WINDOW
            .with(|slot| slot.borrow().clone())
            .expect("Quick Chat opens a window");
        assert!(window.is_visible(), "the surface is presented");
        let entry = find_widget(window.upcast_ref(), "quick-chat-input")
            .and_then(|widget| widget.downcast::<gtk4::Entry>().ok())
            .expect("the surface has an entry");
        let send = find_widget(window.upcast_ref(), "quick-chat-send")
            .and_then(|widget| widget.downcast::<gtk4::Button>().ok())
            .expect("the surface has a Send press");
        let close = find_widget(window.upcast_ref(), "quick-chat-close")
            .and_then(|widget| widget.downcast::<gtk4::Button>().ok())
            .expect("the surface has a Close press");
        let reply = find_widget(window.upcast_ref(), "quick-chat-reply")
            .and_then(|widget| widget.downcast::<gtk4::Label>().ok())
            .expect("the surface has a reply line");
        let note = find_widget(window.upcast_ref(), "quick-chat-note")
            .and_then(|widget| widget.downcast::<gtk4::Label>().ok())
            .expect("the surface has a note line");

        // A blank press is answered in place and hands nothing to the app.
        send.emit_clicked();
        assert!(take_quick_sends().is_empty(), "a blank press sends nothing");
        assert_eq!(note.text().as_str(), "Type a message first.");

        // One press with words goes through the chat panel's own send path
        // once. No account is linked here, so the answer is the visible
        // refusal -- and the words stay in the entry.
        entry.set_text("Ship it?");
        send.emit_clicked();
        assert_eq!(
            take_quick_sends(),
            vec!["Ship it?".to_owned()],
            "one press hands over one message"
        );
        assert!(take_quick_sends().is_empty(), "the press is not replayed");
        assert_eq!(note.text().as_str(), "Sign in before sending.");
        assert_eq!(entry.text().as_str(), "Ship it?");
        // The chat panel's draft is the reader's own: Quick Chat never wrote
        // another surface's words into it.
        assert_eq!(chat.draft_text(), "");
        // The same surface and display drive the running-status row: a send in
        // flight, two renders, and one spinner that keeps its identity.
        crate::app::replying_row_identity_assertions(&chat);

        // The reply line follows the transcript the app streams: the same
        // held rows the chat page reads, growing delta by delta.
        chat_cache(HeldChat {
            sending: true,
            ..HeldChat::default()
        });
        repaint_quick_chat();
        assert_eq!(reply.text().as_str(), "Muse is replying…");
        let reply_row = |text: &str| HeldChat {
            loaded: true,
            rows: vec![ChatRow {
                kind: "message",
                role: "assistant".to_owned(),
                text: text.to_owned(),
                ..ChatRow::default()
            }],
            ..HeldChat::default()
        };
        chat_cache(reply_row("It ships tomorrow."));
        repaint_quick_chat();
        assert_eq!(reply.text().as_str(), "It ships tomorrow.");
        chat_cache(reply_row("It ships tomorrow afternoon."));
        repaint_quick_chat();
        assert_eq!(
            reply.text().as_str(),
            "It ships tomorrow afternoon.",
            "a growing reply repaints in place"
        );

        // Close hides the surface and writes nothing.
        close.emit_clicked();
        assert!(!window.is_visible(), "Close dismisses the surface");
        assert!(
            take_space_writes().is_empty(),
            "Quick Chat writes no page state"
        );
        window.destroy();
        QUICK_WINDOW.with(|slot| *slot.borrow_mut() = None);
    }

    /// The Settings page's voice section, driven the way the app drives it: a
    /// first visit that has not read the inventory, then the read's answer
    /// cached and the held section repainted in place -- no page rebuild.
    ///
    /// Needs a display and the real account; run it alone:
    ///
    /// ```sh
    /// . "$HOME/.local/share/muse-toolbox/env.sh"
    /// TMPDIR="$HOME/.cache/muse-tmp" cargo test -p muse \
    ///   native_settings_voice_section_smoke --locked -- --ignored \
    ///   --test-threads=1 --nocapture
    /// ```
    ///
    /// The assertions run in a child process, like the other native
    /// checks: GTK initializes only once per process, from one thread.
    #[test]
    #[ignore]
    fn native_settings_voice_section_smoke() {
        const CHILD: &str = "MUSE_SETTINGS_VOICE_CHECK_CHILD";
        if std::env::var_os(CHILD).is_some() {
            settings_voice_section_smoke_assertions();
            return;
        }
        // Never initialize GTK in this process: gtk4 initializes only
        // once per process, from a single thread, and another check may
        // own that thread. Every attempt here is a fresh child process.
        let mut tried: Vec<String> = Vec::new();
        let mut opened = false;
        if std::env::var_os("DISPLAY").is_some() || std::env::var_os("WAYLAND_DISPLAY").is_some() {
            match settings_voice_check_child(|command| command) {
                Ok(true) => opened = true,
                Ok(false) => {
                    tried.push("the ambient environment (the child check failed)".to_owned())
                }
                Err(error) => tried.push(format!("the ambient environment ({error})")),
            }
        }
        for display in 0..10 {
            if opened {
                break;
            }
            if !std::path::Path::new(&format!("/tmp/.X11-unix/X{display}")).exists() {
                continue;
            }
            match settings_voice_check_child(|command| {
                command
                    .env("DISPLAY", format!(":{display}"))
                    .env("GDK_BACKEND", "x11")
            }) {
                Ok(true) => {
                    opened = true;
                    break;
                }
                Ok(false) => tried.push(format!("X display :{display} (the child check failed)")),
                Err(error) => tried.push(format!("X display :{display} ({error})")),
            }
        }
        if !opened && let Some(runtime) = std::env::var_os("XDG_RUNTIME_DIR") {
            for display in 0..4 {
                let name = format!("wayland-{display}");
                if !std::path::Path::new(&runtime).join(&name).exists() {
                    continue;
                }
                match settings_voice_check_child(|command| {
                    command
                        .env("WAYLAND_DISPLAY", &name)
                        .env("GDK_BACKEND", "wayland")
                }) {
                    Ok(true) => {
                        opened = true;
                        break;
                    }
                    Ok(false) => {
                        tried.push(format!("Wayland socket {name} (the child check failed)"))
                    }
                    Err(error) => tried.push(format!("Wayland socket {name} ({error})")),
                }
            }
        }
        assert!(
            opened,
            "GTK could not be brought up for the Settings voice check; tried: {}. \
             No usable X or Wayland display was reachable from this shell and \
             the child runs failed. CI supplies one with `xvfb-run`, which \
             exports DISPLAY before `cargo test`.",
            tried.join(", ")
        );
    }

    /// Run this test again as a child with the display variables `set` gives
    /// it, so the parent's environment is never mutated. `Ok(true)` means the
    /// child ran the smoke assertions and passed.
    fn settings_voice_check_child(
        set: impl FnOnce(&mut std::process::Command) -> &mut std::process::Command,
    ) -> std::io::Result<bool> {
        const CHILD: &str = "MUSE_SETTINGS_VOICE_CHECK_CHILD";
        const NAME: &str = "pages::tests::native_settings_voice_section_smoke";
        let mut command =
            std::process::Command::new(std::env::current_exe().map_err(std::io::Error::other)?);
        command
            .args([NAME, "--exact", "--nocapture", "--include-ignored"])
            .env(CHILD, "1");
        set(&mut command);
        Ok(command.status()?.success())
    }

    /// The assertions themselves, in whichever process owns a GTK display.
    fn settings_voice_section_smoke_assertions() {
        let _ = gtk4::init();
        voices_cache(HeldVoices::default());
        let ctx = Ctx {
            chat: std::rc::Weak::new(),
            stack: gtk4::Stack::new(),
            sidebar: gtk4::ListBox::new(),
            history: gtk4::ListBox::new(),
            profile_name: gtk4::Label::new(None),
            rail: Vec::new(),
            show_signin: std::rc::Rc::new(|| {}) as std::rc::Rc<dyn Fn()>,
            updates: std::rc::Rc::new(std::cell::RefCell::new(
                crate::update::UpdateCheck::default(),
            )),
        };
        show(&ctx, "settings");
        let page = ctx
            .stack
            .child_by_name("settings")
            .expect("the settings page builds")
            .downcast::<gtk4::Box>()
            .expect("the settings page is a box");
        let status = find_widget(page.upcast_ref(), "settings-voices-status")
            .and_then(|widget| widget.downcast::<gtk4::Label>().ok())
            .expect("the voice status label exists");
        let rows = find_widget(page.upcast_ref(), "settings-voices-rows")
            .and_then(|widget| widget.downcast::<gtk4::Label>().ok())
            .expect("the voice rows label exists");
        assert!(
            status
                .text()
                .contains("has not read the voice inventory yet"),
            "a first visit is unread: {}",
            status.text()
        );
        assert!(rows.text().is_empty(), "unread, no invented rows");

        // The background read lands: exactly the cache-plus-repaint the app's
        // refresh_voices applies when the worker answers.
        let (snapshot, live) = match live_voice_snapshot() {
            Some(snapshot) => (snapshot, true),
            None => (recorded_voice_fixture(), false),
        };
        voices_cache(held_voices_from(&snapshot));
        repaint_settings_voices();

        let current = snapshot
            .current
            .as_ref()
            .expect("the service names an active voice");
        let status_text = status.text().to_string();
        let rows_text = rows.text().to_string();
        let suggested: Vec<&str> = rows_text
            .lines()
            .filter(|line| line.starts_with("Suggested: "))
            .collect();
        eprintln!(
            "muse: voice smoke live={live} voices={} current={} source={} suggested={}",
            snapshot.voices.len(),
            current.voice_name,
            current.source,
            suggested.len()
        );
        assert!(
            status_text.contains(&current.voice_name),
            "the active voice is named: {status_text}"
        );
        assert!(
            status_text.contains(&current.source),
            "the active voice's source is named: {status_text}"
        );
        assert!(
            status_text.contains(&format!("{} voice(s) available.", snapshot.voices.len())),
            "the count is the read's: {status_text}"
        );
        assert_eq!(
            snapshot.suggested.len(),
            5,
            "the service suggests five voices"
        );
        assert_eq!(suggested.len(), 5, "five suggested rows: {rows_text}");
        assert!(
            rows_text.contains(&current.sample_line),
            "the current voice's sample line: {rows_text}"
        );
        for voice in &snapshot.suggested {
            assert!(
                suggested
                    .iter()
                    .any(|line| line.contains(&voice.name) && line.contains(&voice.id)),
                "suggested row for {} ({}): {rows_text}",
                voice.name,
                voice.id
            );
        }
        voices_cache(HeldVoices::default());
    }

    /// The app's own client, reading the saved account: the same two GETs the
    /// Settings page asks for.
    fn live_voice_snapshot() -> Option<muse_account::VoicesSnapshot> {
        let script = crate::session::bridge_script("muse_account_bridge.py");
        let (python, config_dir) = match crate::session::load_saved_link() {
            Some(saved) => (saved.python, saved.config_dir),
            None => {
                let home = std::path::PathBuf::from(std::env::var_os("HOME")?);
                let python = home
                    .join(".local/share/unofficial-muse-for-linux/account-bridge/.venv/bin/python");
                let config_dir = home.join(".config/unofficial-muse-for-linux/account");
                if !python.exists() || !config_dir.exists() {
                    return None;
                }
                (python, config_dir)
            }
        };
        let client = muse_account::AccountClient::new(muse_account::BridgeConfig {
            python,
            script,
            config_dir,
        });
        match client.voices() {
            Ok(snapshot) => Some(snapshot),
            Err(error) => {
                eprintln!("muse: live voice read failed, using the recorded fixture: {error}");
                None
            }
        }
    }

    /// The recorded answer (Dec 2, 2026): 952 voices, the five suggested, and
    /// the account's stored active voice. Only for a run without a service.
    fn recorded_voice_fixture() -> muse_account::VoicesSnapshot {
        let row = |id: &str, name: &str| muse_account::VoiceEntry {
            id: id.to_owned(),
            name: name.to_owned(),
            ..muse_account::VoiceEntry::default()
        };
        let suggested = [
            (
                "avocado_v2:vd2_r82_rep5k_2571_v068_28k_g5k",
                "Gentle Snowdrift",
            ),
            ("avocado_v2:vdc_2561", "Tender Cushion"),
            ("avocado_v2:vdc_11426", "Playful Whistle"),
            ("avocado_v2:qvd_00571", "Jaunty Moat"),
            ("avocado_v2:qvd_04911", "Jocular Tuba"),
        ];
        let mut voices = vec![row(
            "avocado_v2:vd2_r82_rep5k_2571_v068_28k_g5k",
            "Gentle Snowdrift",
        )];
        voices.extend(suggested.iter().map(|(id, name)| row(id, name)));
        muse_account::VoicesSnapshot {
            voices,
            suggested: suggested
                .iter()
                .map(|(id, name)| muse_account::SuggestedVoice {
                    id: (*id).to_owned(),
                    name: (*name).to_owned(),
                })
                .collect(),
            current: Some(muse_account::ActiveVoice {
                voice_id: "avocado_v2:vd2_r82_rep5k_2571_v068_28k_g5k".to_owned(),
                voice_name: "Gentle Snowdrift".to_owned(),
                sample_line: "Hi, I'm Lotus. This is a quick preview of how I sound.".to_owned(),
                source: "stored".to_owned(),
            }),
        }
    }

    /// A copy that updates through its own channel refuses both presses -- the
    /// check and the action -- wherever the press comes from, in the words its
    /// card already shows. It is one predicate, so the two entries cannot drift.
    #[test]
    fn a_copy_that_updates_elsewhere_refuses_its_presses() {
        assert_eq!(
            super::updates_here(false),
            Err(UPDATE_NOT_APPIMAGE.to_owned())
        );
        assert_eq!(super::updates_here(true), Ok(()));
    }

    /// Sign-out is the app's own clear: the saved link is gone, and a second
    /// press finds the state sign-out wanted rather than a failure.
    #[test]
    fn signing_out_clears_the_saved_link_and_forgives_a_second_press() {
        let root = std::env::temp_dir().join(format!("muse-sign-out-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(&root).unwrap();
        let link = root.join("account-connection.json");
        std::fs::write(&link, "{}").unwrap();

        super::sign_out_in(&root).expect("the saved link clears");
        assert!(!link.exists(), "the link is gone from the account folder");

        super::sign_out_in(&root).expect("a clear link is the state sign-out wants");
        std::fs::remove_dir_all(&root).ok();
    }

    /// The action's label is one rule for both cards: the panel's button and the
    /// page's card cannot offer different presses for the same state, because
    /// the page's view takes its label from the button's own rule.
    #[test]
    fn the_action_label_is_one_rule_for_both_cards() {
        let mut state = super::super::update::UpdateCheck::default();
        assert_eq!(updates_action_label(&state), None);
        assert_eq!(updates_view_from(&state, true).action_label, None);

        state.info = Some(super::super::update::ReleaseInfo {
            sha: "abc1234".to_owned(),
            asset_url: "https://example.invalid/muse.AppImage".to_owned(),
            asset_size: 1024,
            asset_digest: None,
            build_epoch: None,
        });
        assert_eq!(
            updates_action_label(&state).as_deref(),
            Some(UPDATE_DOWNLOAD_LABEL)
        );
        assert_eq!(
            updates_view_from(&state, true).action_label.as_deref(),
            Some(UPDATE_DOWNLOAD_LABEL)
        );

        state.staged = Some(std::path::PathBuf::from("/tmp/muse.AppImage"));
        assert_eq!(
            updates_action_label(&state).as_deref(),
            Some(UPDATE_RESTART_LABEL)
        );
        assert_eq!(
            updates_view_from(&state, true).action_label.as_deref(),
            Some(UPDATE_RESTART_LABEL)
        );
    }

    /// A paint only nags an open page when the updater's answer moved: the
    /// same status, busy flag and stage repainted by a visit to Settings is
    /// held again quietly, and the three states the card draws are each a
    /// change.
    #[test]
    fn a_repaint_of_the_same_update_answer_does_not_nudge_the_page() {
        let mut state = super::super::update::UpdateCheck {
            status: "This build is up to date.".to_owned(),
            ..Default::default()
        };
        let settled = updates_view_from(&state, true);
        settings_updates_cache(settled.clone());
        assert!(
            !settings_updates_cache(settled),
            "a repeated paint is quiet"
        );

        state.busy = true;
        state.status = "Checking for updates…".to_owned();
        assert!(
            settings_updates_cache(updates_view_from(&state, true)),
            "busy and its status are a change"
        );

        state.busy = false;
        assert!(
            settings_updates_cache(updates_view_from(&state, true)),
            "a superseded status is a change"
        );

        state.staged = Some(std::path::PathBuf::from("/tmp/muse.AppImage"));
        assert!(
            settings_updates_cache(updates_view_from(&state, true)),
            "a staged download is a change"
        );
        assert!(!settings_updates_cache(updates_view_from(&state, true)));
    }

    fn schedule(title: &str, enabled: bool) -> Schedule {
        Schedule {
            id: "job-1".to_owned(),
            title: title.to_owned(),
            enabled,
            timezone: None,
            next_run_at_utc: None,
        }
    }

    #[test]
    fn sidebar_selects_only_on_change() {
        assert!(needs_select(None, 2));
        assert!(needs_select(Some(1), 2));
        assert!(!needs_select(Some(2), 2));
    }

    #[test]
    fn rail_closes_only_the_open_page() {
        assert!(rail_closes(Some("feed"), "feed", true));
        assert!(!rail_closes(None, "feed", true));
        assert!(!rail_closes(Some("goals"), "feed", true));
        assert!(!rail_closes(Some("feed"), "feed", false));
    }

    /// The repaint every press runs: it walks the listing and re-words each
    /// named button from the one arm, so the row that lost the arm cannot keep
    /// saying "Confirm unshare".
    ///
    /// Not its own `#[test]`: GTK may be initialized from one thread
    /// only, libtest gives every test its own thread, and a second
    /// initializing test panics before it asserts anything. It runs
    /// from the suite's one GTK test, beside the other widget checks.
    pub(crate) fn a_press_rewords_every_row_from_the_one_arm() {
        let list = gtk4::ListBox::new();
        let row = |slug: &str| {
            let row = gtk4::ListBoxRow::new();
            let line = gtk4::Box::new(gtk4::Orientation::Horizontal, 0);
            let button = gtk4::Button::with_label("Unshare");
            button.set_widget_name(&format!("unshare:{slug}"));
            line.append(&button);
            row.set_child(Some(&line));
            row
        };
        list.append(&row("a"));
        list.append(&row("b"));
        unshare_forget();
        assert!(!unshare_press("b"), "the press arms b");

        sync_space_arms(&list);

        let mut labels = Vec::new();
        let mut row_widget = list.first_child();
        while let Some(entry) = row_widget {
            row_widget = entry.next_sibling();
            let Some(line) = entry.first_child() else {
                continue;
            };
            let mut widget = line.first_child();
            while let Some(child) = widget {
                widget = child.next_sibling();
                if let Ok(button) = child.downcast::<gtk4::Button>() {
                    labels.push(button.label().unwrap_or_default().to_string());
                }
            }
        }
        assert_eq!(labels, vec!["Unshare", "Confirm unshare"]);
        unshare_forget();
    }

    /// Two rows can never both wear the confirmation: the word is a function
    /// of the app's one arm and the row's own handle, so a press that arms a
    /// new row takes it off the old one.
    #[test]
    fn only_the_armed_space_wears_the_confirmation() {
        assert_eq!(unshare_words(None, "a"), ("Unshare", None));
        assert_eq!(
            unshare_words(Some("a"), "a"),
            ("Confirm unshare", Some("Press again to unshare"))
        );
        assert_eq!(unshare_words(Some("a"), "b"), ("Unshare", None));
    }

    /// "Nothing has been read" is not "the account is empty": the Library's
    /// own flag, which the shell's pages ask before deciding to read.
    #[test]
    fn the_library_says_when_no_listing_was_read() {
        assert!(!library_loaded(), "a fresh process holds no listing");
        library_cache(vec![], 0);
        assert!(library_loaded(), "a listing, even an empty one, is a read");
    }

    /// The delete label: the armed row's word, never its neighbour's.
    #[test]
    fn the_delete_word_belongs_to_the_armed_row_only() {
        assert_eq!(delete_words(None, "a"), ("Delete space", None));
        assert_eq!(
            delete_words(Some("a"), "a"),
            ("Confirm delete", Some("Press again to delete this space"))
        );
        assert_eq!(delete_words(Some("a"), "b"), ("Delete space", None));
    }

    /// The delete gate is its own arm on the same rule, so arming a delete
    /// can never stand in for an armed unshare.
    #[test]
    fn delete_takes_one_armed_press_and_keeps_its_own_arm() {
        unshare_forget();
        space_delete_forget();
        assert!(
            !space_delete_press("calm-space"),
            "the first press only arms"
        );
        assert_eq!(space_delete_armed().as_deref(), Some("calm-space"));
        assert_eq!(unshare_armed(), None, "a delete press arms no unshare");
        assert!(
            !space_delete_press("other-space"),
            "another row re-arms rather than confirms"
        );
        assert!(
            space_delete_press("other-space"),
            "the second press on the armed row confirms"
        );
        assert_eq!(space_delete_armed(), None);
        assert!(!space_delete_press("calm-space"));
        space_delete_forget();
        assert_eq!(space_delete_armed(), None);
    }

    /// The unshare gate: one armed press, the second on the same row confirms,
    /// and another row's press only re-arms -- the rule the chat's delete turn
    /// follows. A repaint forgets the arm entirely.
    #[test]
    fn unshare_takes_one_armed_press_per_row() {
        unshare_forget();
        assert!(!unshare_press("calm-space"), "the first press only arms");
        assert_eq!(unshare_armed().as_deref(), Some("calm-space"));
        assert!(
            !unshare_press("other-space"),
            "another row re-arms rather than confirms"
        );
        assert_eq!(unshare_armed().as_deref(), Some("other-space"));
        assert!(
            unshare_press("other-space"),
            "the second press on the armed row confirms"
        );
        assert_eq!(unshare_armed(), None);
        assert!(!unshare_press("calm-space"));
        unshare_forget();
        assert_eq!(unshare_armed(), None);
    }

    /// Upcoming names the run the account has next, in the panel's own words:
    /// enabled and timed schedules only, the earliest ahead first, and a
    /// schedule whose time has gone by still reads "due now" rather than
    /// dropping off the page.
    #[test]
    fn upcoming_names_the_next_run_ahead() {
        let timed = |title: &str, at: Option<i64>, enabled: bool| Schedule {
            id: format!("job-{title}"),
            title: title.to_owned(),
            enabled,
            timezone: None,
            next_run_at_utc: at,
        };
        let schedules = vec![
            timed("later", Some(40_000), true),
            timed("sooner", Some(7_200), true),
            timed("off", Some(3_600), false),
            timed("untimed", None, true),
        ];
        let next = next_scheduled(&schedules, 0).expect("a run is ahead");
        assert_eq!(next.title, "sooner");
        assert_eq!(next.when, "in 2h");

        let past = vec![timed("past", Some(-3_600), true)];
        let due = next_scheduled(&past, 0).expect("the run is still owed");
        assert_eq!(due.title, "past");
        assert_eq!(due.when, "due now");

        assert!(next_scheduled(&[timed("off", Some(3_600), false)], 0).is_none());
        assert!(next_scheduled(&[timed("untimed", None, true)], 0).is_none());
    }

    #[test]
    fn cut_pages_stay_cut() {
        // Policy has no web counterpart, so it is not a page, and re-adding it
        // must be a decision rather than an accident. Memory left this list by
        // that decision: the Mac app's memory search is reachable here now, so
        // the page stands where the service's own `memory.search` and
        // `memory.get` routes are -- and nowhere else, since no memory edit or
        // delete route exists.
        assert!(PAGES.contains(&"memory"));
        assert!(!PAGES.contains(&"policy"));
    }

    /// The table the panel and the Settings page both read: only the pairs the
    /// service accepts have a flip, and each flip becomes exactly one update
    /// argument -- a default's own word, or a protocol's bare key.
    /// The native row and the shell's row read one wording: the untitled
    /// placeholder, the pin mark, then the unread count.
    #[test]
    fn a_history_row_says_what_the_native_sidebar_says() {
        let thread = |title: &str, pinned: bool, unread: u64| muse_account::Thread {
            session_id: "s-1".into(),
            title: title.into(),
            archived: false,
            pinned,
            is_thread: true,
            unread_count: unread,
            snippet: None,
            is_primary: true,
            updated_at: None,
        };
        assert_eq!(
            history_text(&thread("A calmer inbox", false, 0)),
            "A calmer inbox"
        );
        assert_eq!(history_text(&thread("", false, 0)), "(untitled)");
        assert_eq!(
            history_text(&thread("A calmer inbox", true, 2)),
            "📌 A calmer inbox (2 unread)"
        );
    }

    #[test]
    fn every_policy_flip_carries_the_update_it_becomes() {
        assert_eq!(
            policy_next("connector_default", "auto_allow"),
            Some("always_ask")
        );
        assert_eq!(
            policy_next("connector_default", "always_ask"),
            Some("auto_allow")
        );
        assert_eq!(
            policy_next("network_default", "auto_allow"),
            Some("always_ask")
        );
        assert_eq!(policy_next("protocol.files", "ask"), Some("deny"));
        assert_eq!(policy_next("protocol.files", "deny"), Some("ask"));
        assert_eq!(policy_next("protocol.files", "auto_allow"), None);
        assert_eq!(policy_next("note", "ask"), None);
        assert_eq!(policy_next("connector_default", ""), None);

        let (connector, network, protocols) = policy_update_args("connector_default", "always_ask");
        assert_eq!(connector.as_deref(), Some("always_ask"));
        assert!(network.is_none() && protocols.is_empty());

        let (connector, network, protocols) = policy_update_args("network_default", "auto_allow");
        assert_eq!(network.as_deref(), Some("auto_allow"));
        assert!(connector.is_none() && protocols.is_empty());

        // The row is labelled "protocol.<key>"; the update takes the key.
        let (_, _, protocols) = policy_update_args("protocol.files", "deny");
        assert_eq!(protocols, vec![("files".to_owned(), "deny".to_owned())]);
    }

    #[test]
    fn the_policy_cache_reports_only_changes() {
        // A repaint that paints the same policy again must not nudge a page.
        let loaded = PolicyView {
            loaded: true,
            rows: vec![PolicyRowView {
                label: "connector_default".to_owned(),
                value: "always_ask".to_owned(),
                flip: None,
            }],
            connectors: Vec::new(),
            withheld: 0,
            note: None,
        };
        assert!(settings_policy_cache(loaded.clone()));
        assert!(!settings_policy_cache(loaded.clone()));
        assert!(settings_policy_cache(PolicyView {
            withheld: 2,
            ..loaded
        }));
    }

    /// The search's own sentence: what was searched, how much was walked, a
    /// bound that was hit, and every folder that could not be read. Both
    /// windows print this one line.
    #[test]
    fn the_search_summary_says_what_was_searched_and_what_was_refused() {
        let search = super::super::local_host::FileSearch {
            query: "report".to_owned(),
            hits: vec![
                super::super::local_host::FileHit {
                    folder: "Scratch".to_owned(),
                    path: "alpha-report.md".to_owned(),
                },
                super::super::local_host::FileHit {
                    folder: "Scratch".to_owned(),
                    path: "sub/beta-report.md".to_owned(),
                },
            ],
            refused: vec![super::super::local_host::FileRefusal {
                folder: "Notes".to_owned(),
                code: "io_denied".to_owned(),
            }],
            scanned: 1204,
            truncated: true,
        };
        let summary = search_summary(&Some(search), false);
        assert!(
            summary.contains("2 match(es) for \u{201c}report\u{201d}"),
            "{summary}"
        );
        assert!(summary.contains("1204 name(s) scanned"), "{summary}");
        assert!(summary.contains("stopped at its own bound"), "{summary}");
        assert!(
            summary.contains("Not searched: Notes (io_denied)."),
            "{summary}"
        );
        // A walk in flight says so, and one that never ran says where names are
        // matched at all -- it never claims an empty result.
        assert_eq!(search_summary(&None, true), "Searching your folders…");
        assert!(search_summary(&None, false).contains("No search yet"));
    }

    /// The content search's sentence: the query, the matching lines, the scan,
    /// a bound that was reached, and every folder the broker refused.
    #[test]
    fn the_content_summary_names_the_lines_the_scan_and_a_refusal() {
        use super::super::local_host::{ContentHit, ContentSearch, FileRefusal};
        let search = ContentSearch {
            query: "revenue".to_owned(),
            hits: vec![
                ContentHit {
                    folder: "Scratch".to_owned(),
                    path: "alpha-report.md".to_owned(),
                    line: 2,
                    text: "revenue up".to_owned(),
                },
                ContentHit {
                    folder: "Scratch".to_owned(),
                    path: "sub/beta-report.md".to_owned(),
                    line: 2,
                    text: "second revenue line".to_owned(),
                },
            ],
            refused: vec![FileRefusal {
                folder: "Notes".to_owned(),
                code: "invalid_utf8".to_owned(),
            }],
            scanned: 88,
            truncated: true,
        };
        let summary = content_summary(&Some(search), false);
        assert!(
            summary.contains("2 matching line(s) for \u{201c}revenue\u{201d}"),
            "{summary}"
        );
        assert!(summary.contains("88 name(s) scanned"), "{summary}");
        assert!(summary.contains("stopped at its own bound"), "{summary}");
        assert!(
            summary.contains("Not searched: Notes (invalid_utf8)."),
            "{summary}"
        );
        assert_eq!(content_summary(&None, true), "Searching inside your files…");
        assert!(content_summary(&None, false).contains("No content search yet"));
    }

    #[test]
    fn the_localhost_projection_keeps_the_native_wording() {
        // The page must not invent a second description of a grant, a card or
        // the countdown: it borrows the helpers the native rows use, so a
        // change to either list's wording lands in both.
        let root = std::path::PathBuf::from("/var/home/phendrick/Scratch");
        let held = held_localhost_from(&super::super::local_host::HostSnapshot {
            content: None,
            searching_content: false,
            search: Some(super::super::local_host::FileSearch {
                query: "notes".to_owned(),
                hits: vec![super::super::local_host::FileHit {
                    folder: "Scratch".to_owned(),
                    path: "notes.txt".to_owned(),
                }],
                refused: Vec::new(),
                scanned: 12,
                truncated: false,
            }),
            searching: false,
            phase: super::super::local_host::Phase::Registered,
            notice: "Listening for the account's own node commands.".to_owned(),
            grants: vec![super::super::local_host::GrantedFolder {
                label: "Scratch".to_owned(),
                root: root.clone(),
                writable: true,
            }],
            cards: vec![super::super::local_host::Card {
                request: muse_local_tools::ApprovalRequest {
                    approval_id: "approval-1".to_owned(),
                    invocation_id: "invocation-1".to_owned(),
                    operation: "create_text".to_owned(),
                    title: "Write a file".to_owned(),
                    path: "Scratch/notes.txt".to_owned(),
                    target_path: None,
                    content: "hello from the agent".to_owned(),
                    expires_in_seconds: 90,
                },
                deadline: std::time::Instant::now() + std::time::Duration::from_secs(42),
                deciding: false,
            }],
            log: vec![
                "node registered".to_owned(),
                "files.read_text → allowed".to_owned(),
            ],
            policies: vec![root.clone()],
            node_id: Some("linux-0123456789abcdef".to_owned()),
        });

        assert_eq!(held.phase, "registered");
        // The page carries the app's own content-search sentence, worded here
        // rather than by the page.
        assert_eq!(held.content_head, HOST_CONTENT_HEAD);
        assert!(held.content_summary.contains("No content search yet"));
        // The page carries the app's own search answer and its one sentence.
        assert_eq!(
            held.search.as_ref().map(|search| search.hits.len()),
            Some(1)
        );
        assert!(
            held.search_summary.contains("1 match(es)"),
            "{}",
            held.search_summary
        );
        assert_eq!(held.device.as_deref(), Some("linux-0123456789abcdef"));
        assert_eq!(
            held.grants[0].text,
            "Scratch · /var/home/phendrick/Scratch · read-write · writes without a card"
        );
        assert!(held.grants[0].policy);
        assert_eq!(held.pending[0].operation, "create_text");
        assert_eq!(held.pending[0].path, "Scratch/notes.txt");
        assert_eq!(
            held.pending[0].preview.as_deref(),
            Some("hello from the agent")
        );
        assert!(held.pending[0].countdown.starts_with("Expires in "));
        // Newest first, so the page reads like the native log.
        assert_eq!(held.log[0], "files.read_text → allowed");
    }

    #[test]
    fn roster_hero_resolution_never_blocks_the_paint() {
        // A black hole: accepts connections, never answers. An
        // uncached hero URL pointing here pays the full download
        // timeout -- and the roster paint below must not wait for it.
        let hole = std::net::TcpListener::bind("127.0.0.1:0").expect("hole");
        let port = hole.local_addr().expect("port").port();
        std::thread::spawn(move || {
            for _ in hole.incoming().flatten() {
                std::thread::sleep(std::time::Duration::from_secs(30));
            }
        });
        let item = |n: u8| ListingItem {
            title: "t".to_owned(),
            image_url: Some(format!("http://127.0.0.1:{port}/{n}.jpg")),
            ..Default::default()
        };
        let items = [item(1), item(2)];
        let start = std::time::Instant::now();
        let heroes = roster_cached_heroes(&items);
        let elapsed = start.elapsed();
        assert!(heroes.iter().all(|hero| hero.is_none()));
        assert!(
            elapsed < std::time::Duration::from_secs(8),
            "roster paint waited {elapsed:?} on hero downloads",
        );
    }

    #[test]
    fn fill_log_writes_one_greppable_line() {
        let dir = std::env::temp_dir().join(format!("muse-fill-log-line-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).expect("tmp");
        fill_log_to(
            &dir,
            "goals",
            "painted",
            "section=roster rows=3 request_ms=42",
        );
        let text = std::fs::read_to_string(dir.join("page-fill.log")).expect("log");
        let mut parts = text.lines().next().expect("one line").splitn(5, ' ');
        let epoch: u128 = parts.next().expect("epoch").parse().expect("digits");
        assert!(epoch > 0);
        let pid: u32 = parts
            .next()
            .expect("pid")
            .strip_prefix("pid=")
            .expect("pid=")
            .parse()
            .expect("digits");
        assert!(pid > 0);
        assert_eq!(parts.next(), Some("page=goals"));
        assert_eq!(parts.next(), Some("event=painted"));
        assert_eq!(parts.next(), Some("section=roster rows=3 request_ms=42"));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn fill_log_rotates_instead_of_growing() {
        let dir = std::env::temp_dir().join(format!("muse-fill-log-rotate-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).expect("tmp");
        let seed: String = (0..600)
            .map(|n| format!("{n} page=goals event=painted pad={}\n", "x".repeat(400)))
            .collect();
        assert!(seed.len() as u64 > 200 * 1024);
        let first = seed.lines().next().expect("seed").to_owned();
        std::fs::write(dir.join("page-fill.log"), &seed).expect("seed");
        fill_log_to(&dir, "goals", "visit", "");
        let text = std::fs::read_to_string(dir.join("page-fill.log")).expect("log");
        assert!(text.lines().count() <= 401);
        assert!(text.lines().last().expect("last").contains("event=visit"));
        assert_ne!(text.lines().next(), Some(first.as_str()));
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// An archived session files under its own header, marked archived: that
    /// row is the only place the menu's Unarchive can be pressed, because the
    /// service stops listing it once it is archived.
    #[test]
    fn an_archived_row_files_under_its_own_header() {
        let thread = |id: &str, archived: bool| muse_account::Thread {
            session_id: id.to_owned(),
            title: format!("{id} title"),
            archived,
            pinned: false,
            is_thread: true,
            unread_count: 0,
            snippet: None,
            is_primary: true,
            updated_at: Some("2026-11-20T09:14:00Z".to_owned()),
        };
        let rows = held_threads_from(&[thread("s-1", false), thread("s-9", true)], "2026-11-20");
        assert_eq!(rows.threads.len(), 2);
        let last = rows.threads.last().unwrap();
        assert_eq!(last.id, "s-9", "an archived row sorts after the rest");
        assert!(last.archived);
        assert_eq!(last.group, "Archived");
        assert_eq!(rows.threads[0].group, "Today");
        assert!(!rows.threads[0].archived);
    }

    /// A memory search projects the crate's own hits, and the sentence says
    /// what happened: hits, nothing, no search yet, or a read that did not
    /// answer. No sentence claims a memory the read did not return.
    #[test]
    fn memory_hits_and_their_sentence_are_worded_from_the_read() {
        let found = muse_account::MemorySearch {
            recognized: 1,
            skipped: 0,
            hits: vec![muse_account::MemoryHit {
                memory_uri: "memory://notes/parking".to_owned(),
                text: "Parking is behind the gate.".to_owned(),
                path: Some("/notes/car.md".to_owned()),
                line_start: Some(4),
                line_end: Some(6),
                source_kind: Some("note".to_owned()),
                status: None,
            }],
        };
        let rows = memory_rows_from(&found);
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].memory_uri, "memory://notes/parking");
        assert_eq!(rows[0].source, "/notes/car.md:4-6 \u{00b7} note");
        let held = HeldMemory {
            query: "parking".to_owned(),
            rows,
            recognized: 1,
            skipped: 0,
            loaded: true,
            searching: false,
            error: None,
            entry: None,
        };
        assert_eq!(
            memory_sentence(&held),
            "1 hit(s) for \u{201c}parking\u{201d}."
        );

        let empty = HeldMemory {
            query: "zebra".to_owned(),
            loaded: true,
            ..HeldMemory::default()
        };
        assert_eq!(
            memory_sentence(&empty),
            "No memories matched \u{201c}zebra\u{201d}."
        );
        let unread = HeldMemory::default();
        assert!(
            memory_sentence(&unread).starts_with("No memory search yet."),
            "an unread page says so instead of claiming an empty account"
        );
        let failed = HeldMemory {
            loaded: true,
            error: Some("timeout".to_owned()),
            ..HeldMemory::default()
        };
        assert_eq!(
            memory_sentence(&failed),
            "The memory search did not finish: timeout"
        );
        let skipped = HeldMemory {
            query: "zebra".to_owned(),
            loaded: true,
            skipped: 2,
            ..HeldMemory::default()
        };
        assert!(
            memory_sentence(&skipped).contains("2 returned row(s) could not be read"),
            "unread rows are counted, not silently dropped"
        );
    }

    /// An entry the service no longer holds prints the service's own reason,
    /// and a resolved one prints its body and its source line.
    #[test]
    fn an_absent_memory_entry_prints_the_services_reason() {
        let gone = muse_account::MemoryEntry {
            found: false,
            memory_uri: Some("memory://notes/gone".to_owned()),
            path: None,
            line_start: None,
            line_end: None,
            text: None,
            reason: Some("not found".to_owned()),
        };
        let view = memory_entry_view(&gone);
        assert!(!view.found);
        assert_eq!(
            memory_entry_text(&view),
            "The service no longer holds that memory: not found"
        );
        let present = muse_account::MemoryEntry {
            found: true,
            memory_uri: Some("memory://notes/parking".to_owned()),
            path: Some("/notes/car.md".to_owned()),
            line_start: Some(4),
            line_end: Some(4),
            text: Some("Parking is behind the gate.".to_owned()),
            reason: None,
        };
        let view = memory_entry_view(&present);
        assert_eq!(memory_entry_text(&view), "Parking is behind the gate.");
        assert_eq!(view.source, "/notes/car.md:4");
    }

    #[test]
    fn side_chats_are_the_non_primary_threads_in_order() {
        let thread = |id: &str, primary: bool| muse_account::Thread {
            session_id: id.to_owned(),
            title: id.to_owned(),
            archived: false,
            pinned: false,
            is_thread: true,
            unread_count: 0,
            snippet: None,
            is_primary: primary,
            updated_at: None,
        };
        let (side, main) = split_side_chats(vec![
            thread("a", true),
            thread("b", false),
            thread("c", true),
        ]);
        assert_eq!(
            main.iter()
                .map(|row| row.session_id.as_str())
                .collect::<Vec<_>>(),
            ["a", "c"]
        );
        assert_eq!(
            side.iter()
                .map(|row| row.session_id.as_str())
                .collect::<Vec<_>>(),
            ["b"]
        );
    }

    #[test]
    fn thread_rows_group_by_day_with_times() {
        let today = "2026-11-19";
        assert_eq!(
            thread_day(Some("2026-11-19T12:00:00Z")),
            Some("2026-11-19".to_owned())
        );
        assert_eq!(
            thread_day(Some("2026-11-18T23:59:59Z")),
            Some("2026-11-18".to_owned())
        );
        assert_eq!(thread_day(None), None);
        assert_eq!(thread_day(Some("not a stamp")), None);
        assert_eq!(thread_day(Some("2026-1-1")), None);
        assert_eq!(
            thread_group_label(Some("2026-11-19T12:00:00Z"), today),
            "Today"
        );
        assert_eq!(
            thread_group_label(Some("2026-11-18T23:59:59Z"), today),
            "Yesterday"
        );
        assert_eq!(
            thread_group_label(Some("2026-11-10T08:00:00Z"), today),
            "2026-11-10"
        );
        assert_eq!(
            thread_group_label(Some("2026-11-20T08:00:00Z"), today),
            "Today"
        );
        assert_eq!(thread_group_label(None, today), "Earlier");
        assert_eq!(thread_group_label(Some("garbage"), today), "Earlier");
        assert_eq!(
            thread_time(Some("2026-11-19T12:34:56Z")),
            Some("12:34".to_owned())
        );
        assert_eq!(thread_time(Some("2026-11-19")), None);
        assert_eq!(thread_time(None), None);
        assert_eq!(
            thread_meta(Some("hello"), Some("2026-11-19T12:34:56Z")),
            "hello · 12:34"
        );
        assert_eq!(thread_meta(Some("  hi  "), None), "hi");
        assert_eq!(thread_meta(None, Some("2026-11-19T12:34:56Z")), "12:34");
        assert_eq!(thread_meta(None, None), "");
    }

    #[test]
    fn next_runs_read_in_plain_words() {
        let now = 1_800_000_000;
        assert_eq!(next_run_label(None, now), "no run scheduled");
        assert_eq!(next_run_label(Some(now - 10), now), "due now");
        assert_eq!(next_run_label(Some(now + 5 * 3600), now), "in 5h");
        assert_eq!(next_run_label(Some(now + 30 * 3600), now), "tomorrow");
        assert_eq!(next_run_label(Some(now + 3 * 86400), now), "in 3d");
        assert_eq!(next_run_label(Some(now + 14 * 86400), now), "in 2w");
    }

    #[test]
    fn local_reminder_rows_name_title_due_and_state() {
        let task = |due: u64, status: muse_tasks::TaskStatus, notified: bool| muse_tasks::Task {
            id: 7,
            title: "Water plants".to_owned(),
            body: String::new(),
            due_unix_secs: due,
            status,
            created_unix_secs: 1_000,
            notified,
        };
        let now = 2_000_000_000u64;
        assert_eq!(
            reminder_row_text(
                &task(now + 3600, muse_tasks::TaskStatus::Pending, false),
                now
            ),
            "Water plants · in 1h · pending"
        );
        assert_eq!(
            reminder_row_text(&task(now - 10, muse_tasks::TaskStatus::Pending, true), now),
            "Water plants · due now · pending · notified"
        );
        assert_eq!(
            reminder_row_text(
                &task(now + 7200, muse_tasks::TaskStatus::Paused, false),
                now
            ),
            "Water plants · in 2h · paused"
        );
    }

    #[test]
    fn localhost_phases_compare_by_variant() {
        assert_ne!(
            crate::local_host::Phase::Disconnected,
            crate::local_host::Phase::Registered
        );
    }

    #[test]
    fn localhost_page_names_itself_and_stays_in_the_sidebar() {
        assert_eq!(title("localhost"), "Local host");
        assert!(PAGES.contains(&"localhost"));
        assert_eq!(rail_glyph("localhost"), None);
    }

    #[test]
    fn localhost_grant_rows_name_label_path_and_promise() {
        let root = std::path::Path::new("/home/u/work");
        assert_eq!(
            grant_row_text("Folder 1", root, true, false),
            "Folder 1 · /home/u/work · read-write"
        );
        assert_eq!(
            grant_row_text("Folder 1", root, false, false),
            "Folder 1 · /home/u/work · read-only"
        );
        assert_eq!(
            grant_row_text("Folder 1", root, true, true),
            "Folder 1 · /home/u/work · read-write · writes without a card"
        );
    }

    #[test]
    fn localhost_countdowns_name_a_live_deadline_never_a_stale_one() {
        let soon = Instant::now() + Duration::from_secs(45);
        assert!(approval_countdown(soon).starts_with("Expires in 4"));
        let later = Instant::now() + Duration::from_secs(200);
        assert_eq!(approval_countdown(later), "Expires in 3m");
        let past = Instant::now() - Duration::from_secs(1);
        assert_eq!(approval_countdown(past), "Expired");
    }

    #[test]
    fn localhost_content_previews_cap_but_say_so() {
        assert_eq!(preview_content("abc"), "abc");
        let big = "x".repeat(2500);
        let shown = preview_content(&big);
        assert!(shown.starts_with(&"x".repeat(2000)));
        assert!(shown.contains("2000 characters"));
        assert!(!shown.contains(&"x".repeat(2001)));
    }

    #[test]
    fn rail_glyphs_name_bundled_svgs() {
        assert_eq!(rail_glyph("chat"), Some("chat"));
        assert_eq!(rail_glyph("search"), Some("search"));
        assert_eq!(rail_glyph("feed"), Some("library"));
        assert_eq!(rail_glyph("ideas"), Some("ideas"));
        assert_eq!(rail_glyph("goals"), Some("tasks"));
        assert_eq!(rail_glyph("library"), Some("shapes"));
        assert_eq!(rail_glyph("tasks"), None);
        assert_eq!(rail_glyph("settings"), None);
    }

    #[test]
    fn page_labels_name_state_never_raw_ids() {
        assert_eq!(schedule_label(&schedule("Nightly", true)), "Nightly (on)");
        assert_eq!(schedule_label(&schedule("Nightly", false)), "Nightly (off)");
    }

    /// The page's cards are the panel's cards: the native headline, the
    /// service's detail rows verbatim, and the same five outcome words with
    /// the same labels. A sixth outcome, or a reworded one, cannot reach it.
    #[test]
    fn approval_cards_keep_the_native_headline_and_the_five_words() {
        let list = muse_account::PendingApprovals {
            pending: vec![muse_account::Approval {
                approval_id: "a-1".to_owned(),
                kind: Some("network".to_owned()),
                decision: Some("ask".to_owned()),
                always_scope: Some("destination_domain".to_owned()),
                attention_mode: None,
                title: "Reach example.com".to_owned(),
                summary: "The agent wants to fetch a page.".to_owned(),
                details: vec![muse_account::ApprovalDetail {
                    label: "Host".to_owned(),
                    value: "example.com".to_owned(),
                }],
            }],
        };
        let cards = held_approvals_from(&list);
        assert_eq!(cards.len(), 1);
        let card = &cards[0];
        assert_eq!(card.id, "a-1");
        assert_eq!(
            card.headline,
            crate::app::approval_headline(&list.pending[0])
        );
        assert!(card.headline.contains("Reach example.com"));
        assert_eq!(card.summary, "The agent wants to fetch a page.");
        assert_eq!(card.details, vec!["Host: example.com".to_owned()]);
        assert_eq!(
            card.choices
                .iter()
                .map(|choice| choice.word.as_str())
                .collect::<Vec<_>>(),
            [
                "allow_once",
                "allow_task",
                "allow_site",
                "allow_always",
                "deny"
            ]
        );
        assert_eq!(card.choices[0].label, "Allow once");
        assert_eq!(card.choices[4].label, "Deny");
    }

    /// The snapshot the page polls carries the approvals the panel painted,
    /// merged from their own store: a render never has to know about them, and
    /// a page reading the transcript still gets the pending list beside it.
    #[test]
    fn the_chat_snapshot_carries_the_approvals_the_panel_painted() {
        chat_cache(HeldChat::default());
        approvals_cache(ApprovalsView {
            cards: vec![ApprovalCard {
                id: "a-7".to_owned(),
                ..ApprovalCard::default()
            }],
            loaded: true,
            note: None,
        });
        let held = chat_snapshot();
        assert_eq!(held.approvals.cards.len(), 1);
        assert_eq!(held.approvals.cards[0].id, "a-7");
        assert!(held.approvals.loaded);
        assert!(held.approvals.note.is_none());
        approvals_cache(ApprovalsView::default());
    }

    #[test]
    fn run_labels_prefer_the_human_summary() {
        let plain = TaskRun {
            run_id: "r".to_owned(),
            job_id: "j".to_owned(),
            status: "done".to_owned(),
            result_summary: None,
            error_text: None,
            scheduled_for_utc: None,
        };
        assert_eq!(run_label(&plain), "done");
        let summarized = TaskRun {
            result_summary: Some("3 files".to_owned()),
            ..plain
        };
        assert_eq!(run_label(&summarized), "done: 3 files");
    }

    #[test]
    fn feed_cards_frame_the_title_with_service_meta() {
        let bare = ListingItem {
            title: "Morning".to_owned(),
            ..Default::default()
        };
        assert_eq!(feed_item_label(&bare), "Morning");
        let framed = ListingItem {
            title: "Morning".to_owned(),
            kicker: Some("Digest".to_owned()),
            kind: Some("edition".to_owned()),
            ..Default::default()
        };
        assert_eq!(feed_item_label(&framed), "Morning\nDigest \u{00b7} edition");
        let iconed = ListingItem {
            title: "Morning".to_owned(),
            icon: Some("📰".to_owned()),
            ..Default::default()
        };
        assert_eq!(feed_item_label(&iconed), "📰 Morning");
    }

    #[test]
    fn feed_times_read_minutes_hours_days() {
        // 2026-11-17T13:54:08Z is a Monday; the web would call it
        // "22m ago" at 14:16, "2h ago" at 16:00, Yesterday on the
        // 18th, and "Nov 17" past that.
        let noonish = |hour: u32, min: u32| {
            super::super::app::days_from_civil(2026, 11, 17) as i64 * 86_400
                + hour as i64 * 3600
                + min as i64 * 60
        };
        let stamp = Some("2026-11-17T13:54:08.702000+00:00");
        assert_eq!(relative_time(stamp, noonish(14, 16)), "22m ago");
        assert_eq!(relative_time(stamp, noonish(16, 0)), "2h ago");
        assert_eq!(relative_time(stamp, noonish(23, 59)), "10h ago");
        assert_eq!(
            relative_time(
                stamp,
                super::super::app::days_from_civil(2026, 11, 19) as i64 * 86_400
            ),
            "Yesterday"
        );
        assert_eq!(
            relative_time(
                stamp,
                super::super::app::days_from_civil(2026, 11, 20) as i64 * 86_400
            ),
            "Nov 17"
        );
        assert_eq!(relative_time(None, noonish(14, 16)), "");
        assert_eq!(relative_time(Some("garbage"), noonish(14, 16)), "");
    }

    #[test]
    fn feed_bodies_escape_linkify_and_bold() {
        let markup = feed_body_markup("See https://example.com/a. **Bold** <tag>");
        assert!(markup.contains("<a href=\"https://example.com/a\">https://example.com/a</a>"));
        assert!(markup.contains("<b>Bold</b>"));
        assert!(markup.contains("&lt;tag&gt;"));
        // Trailing punctuation stays outside the link.
        let dotted = feed_body_markup("Go https://example.com/a, now.");
        assert!(dotted.ends_with("</a>, now."));
        // Markdown links beat raw text: the label reads, the address hides.
        let linked = feed_body_markup(
            "An unauthenticated attacker can [bypass PowerStudio SCADA authentication](https://radar.offseq.com/threat-1) today.",
        );
        assert!(linked.contains("<a href=\"https://radar.offseq.com/threat-1\">bypass PowerStudio SCADA authentication</a>"));
        assert!(!linked.contains("[bypass"));
        // An image marker keeps its literal label; the address inside
        // still links like any bare URL.
        let image = feed_body_markup("See ![alt](https://example.com/a.png) here.");
        assert!(!image.contains(">alt</a>"));
        assert!(image.contains("https://example.com/a.png"));
    }

    #[test]
    fn feed_body_links_cannot_break_out_of_the_href() {
        // A quote inside a markdown link's address: escaped, so the
        // address stays inside the attribute and the handler-shaped
        // tail never becomes an attribute of its own. (The address
        // scan stops at the first `)`, which is what leaves the
        // handler text inside the URL in the first place.)
        let markup = feed_body_markup("[x](https://a.example/\"onmouseover=\"alert(1))");
        assert!(markup.contains("&quot;"), "{markup}");
        assert!(!markup.contains("\"onmouseover"), "{markup}");
        assert!(
            markup.contains("href=\"https://a.example/&quot;onmouseover=&quot;alert(1\""),
            "{markup}"
        );
        // A bare address with an interior quote gets the same
        // treatment: leading/trailing quotes are trimmed as
        // punctuation, an interior one is escaped into the href.
        let bare = feed_body_markup("See https://a.example/a\"b now.");
        assert!(
            bare.contains("href=\"https://a.example/a&quot;b\""),
            "{bare}"
        );
    }

    #[test]
    fn idea_rows_group_by_collection_first() {
        let bare = ListingItem {
            title: "X".to_owned(),
            ..Default::default()
        };
        assert_eq!(idea_group(&bare), None);
        let categorized = ListingItem {
            category: Some("Productivity".to_owned()),
            kind: Some("Kind".to_owned()),
            kicker: Some("Kicker".to_owned()),
            ..Default::default()
        };
        assert_eq!(idea_group(&categorized), Some("Productivity"));
        let fallback = ListingItem {
            kicker: Some("Your UFP onboarding".to_owned()),
            ..Default::default()
        };
        assert_eq!(idea_group(&fallback), Some("Your UFP onboarding"));
    }

    #[test]
    fn feed_cache_round_trips_a_listing() {
        let listing = ServiceListing {
            items: vec![ListingItem {
                title: "Morning".to_owned(),
                ..Default::default()
            }],
            ..Default::default()
        };
        let bytes = serde_json::to_vec(&FeedCache { listing }).expect("cache serializes");
        let back: FeedCache = serde_json::from_slice(&bytes).expect("cache parses");
        assert_eq!(back.listing.items.len(), 1);
        assert_eq!(back.listing.items[0].title, "Morning");
    }

    #[test]
    fn feed_header_states_read_plainly() {
        assert_eq!(
            feed_meta_line(&ListingItem {
                kicker: Some("Exploited in the wild".to_owned()),
                category: Some("Development".to_owned()),
                ..Default::default()
            }),
            Some("Exploited in the wild · Development".to_owned())
        );
        assert_eq!(
            feed_meta_line(&ListingItem {
                kicker: Some("Solo".to_owned()),
                ..Default::default()
            }),
            Some("Solo".to_owned())
        );
        assert_eq!(feed_meta_line(&ListingItem::default()), None);
        assert_eq!(
            feed_status_line(Some(&muse_account::FeedStatus {
                refresh_in_progress: true,
                ..Default::default()
            })),
            Some("Generating a fresh edition…".to_owned())
        );
        assert_eq!(
            feed_status_line(Some(&muse_account::FeedStatus::default())),
            None
        );
        assert_eq!(feed_status_line(None), None);
    }

    #[test]
    fn library_tabs_and_filters_come_only_from_data_in_hand() {
        let space = ArtifactSummary {
            title: "UFP Onboarding".to_owned(),
            target_kind: Some("space".to_owned()),
            ..Default::default()
        };
        let doc = ArtifactSummary {
            title: "Notes".to_owned(),
            kind: Some("Documents".to_owned()),
            ..Default::default()
        };
        let items = vec![space, doc];
        assert_eq!(
            library_tabs(&items),
            vec![
                "All".to_owned(),
                "Spaces".to_owned(),
                "Documents".to_owned()
            ]
        );
        assert!(library_visible(&items[0], "Spaces", ""));
        assert!(!library_visible(&items[1], "Spaces", ""));
        assert!(library_visible(&items[1], "Documents", "notes"));
        assert!(!library_visible(&items[1], "Documents", "zzz"));
        assert!(library_visible(&items[0], "All", ""));
        let bare: Vec<ArtifactSummary> = vec![ArtifactSummary::default()];
        assert_eq!(library_tabs(&bare), vec!["All".to_owned()]);
    }

    #[test]
    fn artifact_meta_and_ms_times_read_plainly() {
        let now = 1_000_000_000i64;
        assert_eq!(relative_time_ms(Some(999_999_000_000), now), "16m ago");
        assert_eq!(relative_time_ms(None, now), "");
        let dated = ArtifactSummary {
            kind: Some("HTML".to_owned()),
            updated_at_ms: Some(999_913_600_000),
            ..Default::default()
        };
        assert_eq!(artifact_meta(&dated, now), "HTML · Yesterday");
        let bare = ArtifactSummary::default();
        assert_eq!(artifact_meta(&bare, now), "");
    }

    #[test]
    fn goal_filters_come_only_from_data_in_hand() {
        let items = vec![
            ListingItem {
                category: Some("Health".to_owned()),
                ..Default::default()
            },
            ListingItem {
                category: Some("Finance".to_owned()),
                ..Default::default()
            },
            ListingItem {
                category: Some("Health".to_owned()),
                ..Default::default()
            },
            ListingItem::default(),
        ];
        assert_eq!(
            goal_categories(&items),
            vec!["Health".to_owned(), "Finance".to_owned()]
        );
        assert!(roster_visible(&items[0], "goals", Some("Health")));
        assert!(!roster_visible(&items[1], "goals", Some("Health")));
        assert!(roster_visible(&items[1], "goals", None));
        assert!(roster_visible(&items[0], "ideas", Some("Health")));
    }

    #[test]
    fn feed_rows_carry_the_service_action_or_discuss() {
        let actionable = ListingItem {
            action_label: Some("Let's do it".to_owned()),
            ..Default::default()
        };
        assert_eq!(feed_row_cta(&actionable), Some("Let's do it".to_owned()));
        let plain = ListingItem::default();
        assert_eq!(feed_row_cta(&plain), None);
        let blank = ListingItem {
            action_label: Some(String::new()),
            ..Default::default()
        };
        assert_eq!(feed_row_cta(&blank), None);
    }

    #[test]
    fn failed_listings_name_the_failure() {
        assert_eq!(
            listing_failure_text("Feed", &"the bridge went away"),
            "Feed didn't load: the bridge went away"
        );
    }

    #[test]
    fn idea_writes_report_acceptance_plainly() {
        assert_eq!(execute_notice(true), "Started — find it under Tasks.");
        assert_eq!(
            execute_notice(false),
            "The service did not start it. Nothing changed."
        );
        assert_eq!(react_notice("👍", true), "Noted — more like this.");
        assert_eq!(
            react_notice("👎", true),
            "Noted — you will not see this again."
        );
        assert_eq!(
            react_notice("👍", false),
            "The service did not record it. Nothing changed."
        );
    }

    #[test]
    fn the_transcript_memo_keeps_loaded_threads_and_drops_the_oldest() {
        let mut memo = TranscriptMemo::default();
        let held = |id: &str, loaded: bool| HeldChat {
            thread: Some(id.to_owned()),
            title: id.to_owned(),
            loaded,
            ..HeldChat::default()
        };

        memo.remember("a", held("a", true));
        memo.remember("b", held("b", true));
        assert!(memo.recall("b").is_some());
        // The most recent stays on top; a recall does not un-warm it.
        assert!(memo.recall("a").is_some());

        // A write with no read behind it is not a story worth keeping.
        memo.remember("b", held("b", false));
        let recalled = memo.recall("b").expect("the loaded entry survives");
        assert!(recalled.loaded);
        assert_eq!(recalled.title, "b");

        // The cap is a few recent threads, oldest first out.
        for id in ["c", "d", "e", "f", "g", "h"] {
            memo.remember(id, held(id, true));
        }
        assert!(memo.recall("a").is_none(), "the oldest left the memo");
        assert!(memo.recall("h").is_some());
        assert_eq!(memo.entries.len(), TranscriptMemo::CAP);
    }

    #[test]
    fn idea_rows_show_a_clamped_glance() {
        assert_eq!(idea_snippet(None), "");
        assert_eq!(idea_snippet(Some("")), "");
        assert_eq!(
            idea_snippet(Some("Pitch a film podcast.\nSecond line.")),
            "Pitch a film podcast. Second line."
        );
        let long = format!("{}\nSecond line.", "x".repeat(300));
        let snippet = idea_snippet(Some(&long));
        assert!(snippet.ends_with("…"));
        assert!(snippet.chars().count() <= 241);
    }

    #[test]
    fn held_policy_names_the_panels_own_flips_and_nothing_else() {
        let policy = muse_account::PolicySettings {
            entries: vec![
                muse_account::PolicyEntry {
                    label: "connector_default".into(),
                    value: "always_ask".into(),
                },
                muse_account::PolicyEntry {
                    label: "unflippable".into(),
                    value: "fixed".into(),
                },
            ],
            connectors: vec!["calendar".into()],
            withheld: 3,
        };
        let view = held_policy_from(&policy, |label, value| {
            (label == "connector_default" && value == "always_ask").then(|| "auto_allow".to_owned())
        });
        assert!(view.loaded, "a read that answered is a read that carries");
        assert_eq!(view.rows.len(), 2);
        assert_eq!(view.rows[0].flip.as_deref(), Some("auto_allow"));
        assert_eq!(view.rows[1].flip, None, "no flip the panel would not offer");
        assert_eq!(view.connectors, vec!["calendar".to_owned()]);
        assert_eq!(view.withheld, 3);
    }
}

/// One voice row on the Settings page: the service's own fields, so the picker
/// cannot describe a voice the service did not name.
#[derive(Clone, Debug, Default, PartialEq, Eq, serde::Serialize)]
pub(crate) struct VoiceRow {
    pub id: String,
    pub name: String,
    pub description: String,
    pub gender: String,
    pub accent: String,
    pub tone: String,
}

/// The active voice as the Settings page shows it.
#[derive(Clone, Debug, Default, PartialEq, Eq, serde::Serialize)]
pub(crate) struct VoiceCurrentView {
    pub voice_id: String,
    pub voice_name: String,
    pub sample_line: String,
    pub source: String,
}

/// The voice picker as the web view opens it. `loaded` is the difference
/// between an account that offers no voices and a page that has not read the
/// inventory yet, which empty rows alone cannot make.
#[derive(Clone, Debug, Default, serde::Serialize)]
pub(crate) struct HeldVoices {
    pub loaded: bool,
    pub voices: Vec<VoiceRow>,
    pub suggested: Vec<VoiceRow>,
    pub current: Option<VoiceCurrentView>,
    /// The last read's failure, kept beside whatever rows are held.
    pub note: Option<String>,
    /// Whether a visit already asked for the read, so a page that reopens
    /// before it lands does not ask twice.
    #[serde(skip)]
    pub requested: bool,
}

thread_local! {
    static VOICE_STORE: std::cell::RefCell<HeldVoices> =
        std::cell::RefCell::new(HeldVoices::default());
}

/// The held voice inventory. Empty rows and `loaded: false` mean the page has
/// not read the service yet, never that the account offers no voices.
pub(crate) fn voices_snapshot() -> HeldVoices {
    VOICE_STORE.with(|store| store.borrow().clone())
}

/// Replace the held inventory with one read, keeping the current voice when the
/// answer did not carry one: the picker would otherwise say the account has no
/// active voice after a read that simply did not name it.
pub(crate) fn voices_cache(held: HeldVoices) {
    VOICE_STORE.with(|store| {
        let mut current = store.borrow_mut();
        let previous = current.current.take();
        *current = held;
        if current.current.is_none() {
            current.current = previous;
        }
    });
}

/// The service's inventory in the picker's own rows, read-only.
pub(crate) fn held_voices_from(snapshot: &muse_account::VoicesSnapshot) -> HeldVoices {
    HeldVoices {
        loaded: true,
        requested: false,
        voices: snapshot
            .voices
            .iter()
            .map(|voice| VoiceRow {
                id: voice.id.clone(),
                name: voice.name.clone(),
                description: voice.description.clone(),
                gender: voice.gender.clone(),
                accent: voice.accent.clone(),
                tone: voice.tone.clone(),
            })
            .collect(),
        suggested: snapshot
            .suggested
            .iter()
            .map(|voice| VoiceRow {
                id: voice.id.clone(),
                name: voice.name.clone(),
                ..VoiceRow::default()
            })
            .collect(),
        current: snapshot.current.as_ref().map(|voice| VoiceCurrentView {
            voice_id: voice.voice_id.clone(),
            voice_name: voice.voice_name.clone(),
            sample_line: voice.sample_line.clone(),
            source: voice.source.clone(),
        }),
        note: None,
    }
}

/// Note that a visit asked for the read. The flag is not part of the page's
/// JSON: it only keeps a second visit from asking twice.
pub(crate) fn voices_requested() {
    VOICE_STORE.with(|store| store.borrow_mut().requested = true);
}

/// Repaint an open native Settings page's voice section, if the page is up.
pub(crate) fn repaint_settings_voices() {
    // The weak ref is taken out of the cell before the paint borrows it
    // again to remember the page: one borrow at a time.
    let page =
        SETTINGS_VOICE_PAGE.with(|slot| slot.borrow().as_ref().and_then(|weak| weak.upgrade()));
    if let Some(page) = page {
        paint_settings_voices(&page);
    }
}

thread_local! {
    static SETTINGS_VOICE_PAGE: std::cell::RefCell<Option<gtk4::glib::WeakRef<gtk4::Box>>> =
        const { std::cell::RefCell::new(None) };
}

/// One sentence for the voice section: the active voice, how many the service
/// lists, and which it suggests. A refusal is the app's own sentence, never an
/// empty inventory.
pub(crate) fn voices_sentence(held: &HeldVoices) -> String {
    if let Some(note) = &held.note {
        return note.clone();
    }
    if !held.loaded {
        return "The app has not read the voice inventory yet.".to_owned();
    }
    let mut line = match &held.current {
        Some(current) => format!(
            "Active voice: {} ({}, {}).",
            current.voice_name, current.voice_id, current.source
        ),
        None => "The service named no active voice.".to_owned(),
    };
    line.push_str(&format!(" {} voice(s) available.", held.voices.len()));
    if !held.suggested.is_empty() {
        let names = held
            .suggested
            .iter()
            .map(|voice| voice.name.as_str())
            .collect::<Vec<_>>()
            .join(", ");
        line.push_str(&format!(" Suggested: {names}."));
    }
    line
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
    #[serde(skip)]
    pub requested: bool,
}

thread_local! {
    static ACTIVITY_STORE: std::cell::RefCell<HeldActivity> =
        std::cell::RefCell::new(HeldActivity::default());
    static ACTIVITY_PAGE: std::cell::RefCell<Option<gtk4::glib::WeakRef<gtk4::Box>>> =
        const { std::cell::RefCell::new(None) };
}

/// The held activity log. Empty days and `loaded: false` mean unread, never
/// an account without events.
pub(crate) fn activity_snapshot() -> HeldActivity {
    ACTIVITY_STORE.with(|store| store.borrow().clone())
}

pub(crate) fn activity_requested() {
    ACTIVITY_STORE.with(|store| store.borrow_mut().requested = true);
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
        requested: true,
    }
}

/// One event's row, the words the service sent.
pub(crate) fn activity_row_text(entry: &ActivityRow) -> String {
    let head = if entry.status_title.is_empty() {
        entry.title.clone()
    } else {
        entry.status_title.clone()
    };
    let mut line = head;
    if !entry.status.is_empty() {
        line.push_str(&format!(" \u{00b7} {}", entry.status));
    }
    if !entry.task_label.is_empty() {
        line.push_str(&format!(" \u{00b7} {}", entry.task_label));
    }
    if !entry.subtitle.is_empty() {
        line.push_str(&format!("\n{}", entry.subtitle));
    }
    line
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

/// Repaint an open native Activity page, if it is up.
pub(crate) fn repaint_activity() {
    let page = ACTIVITY_PAGE.with(|slot| slot.borrow().as_ref().and_then(|weak| weak.upgrade()));
    if let Some(page) = page {
        if let Some(list) = named_list(&page, "activity-list") {
            clear_list(&list);
            for day in &activity_snapshot().days {
                let head = gtk4::Label::new(Some(&format!(
                    "{} \u{00b7} {} event(s)",
                    day.date, day.count
                )));
                head.set_xalign(0.0);
                head.set_wrap(true);
                head.add_css_class("dim-label");
                list.append(&head);
                for entry in &day.activities {
                    let row = gtk4::Label::new(Some(&activity_row_text(entry)));
                    row.set_xalign(0.0);
                    row.set_wrap(true);
                    row.set_selectable(true);
                    list.append(&row);
                }
            }
        }
        if let Some(status) = find_widget(page.upcast_ref(), "activity-status")
            .and_then(|widget| widget.downcast::<gtk4::Label>().ok())
        {
            status.set_label(&activity_sentence(&activity_snapshot()));
        }
    }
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
    #[serde(skip)]
    pub requested: bool,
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

thread_local! {
    static CONNECTOR_STORE: std::cell::RefCell<HeldConnectors> =
        std::cell::RefCell::new(HeldConnectors::default());
    static CONNECTOR_DETAIL: std::cell::RefCell<HeldConnectorDetail> =
        std::cell::RefCell::new(HeldConnectorDetail::default());
    static CONNECTOR_PAGE: std::cell::RefCell<Option<gtk4::glib::WeakRef<gtk4::Box>>> =
        const { std::cell::RefCell::new(None) };
    /// The connector whose Disconnect press is armed. Its own arm, so no
    /// other control's press can confirm or cancel it.
    static CONNECTOR_DISCONNECT_ARMED: std::cell::RefCell<Option<String>> =
        const { std::cell::RefCell::new(None) };
    /// The custom connector whose Delete press is armed: its own arm, so a
    /// connector disconnect press never spends it and vice versa.
    static CUSTOM_DELETE_ARMED: std::cell::RefCell<Option<String>> =
        const { std::cell::RefCell::new(None) };
    static CONNECTOR_WRITES: std::cell::RefCell<Vec<ConnectorWrite>> =
        const { std::cell::RefCell::new(Vec::new()) };
}

/// One Connectors write the native page sends: the exact argument the bridge
/// op takes, recorded so a widget test can assert what a press emitted
/// without a live account.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum ConnectorWrite {
    Disconnect { connector_id: String },
    DeleteCustom { name: String },
}

/// One account-signal read the native pages send: the exact bridge op,
/// recorded so a widget test can count presses without a live account.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum SignalRead {
    AccountIdentity,
    ActivityLog,
    Models,
    Spaces,
    Voices,
    Channels,
    Billing,
    InviteBadge,
    Training,
    OnboardingState,
    OnboardingIdentity,
    OnboardingQuestions,
    OnboardingTasks,
    OnboardingVariants,
    ChatThemes,
    ChatUnread,
    System(&'static str),
}

/// The reason the four route-less Settings panes give, word for word on both
/// surfaces. It is the pinned table's answer, not the port's guess: that table
/// carries no route for them, so there is nothing to read and nothing to flip.
pub(crate) const SETTINGS_PANE_NO_ROUTE: &str =
    "No route in the pinned 258-route table: the service exposes no account setting for this pane.";

/// One Settings pane's tab and body: selecting the tab shows the body in the
/// page's stack. The press that selects a route-backed pane is also the press
/// that reads its route -- one request, never a preload.
fn settings_pane(
    stack: &gtk4::Stack,
    panes: &gtk4::FlowBox,
    slug: &'static str,
    label: &str,
) -> (gtk4::Button, gtk4::Box) {
    let body = gtk4::Box::new(gtk4::Orientation::Vertical, 6);
    body.set_widget_name(&format!("settings-pane-{slug}-body"));
    body.add_css_class("settings-pane");
    stack.add_named(&body, Some(&format!("pane-{slug}")));
    let button = gtk4::Button::with_label(label);
    button.set_widget_name(&format!("settings-pane-{slug}"));
    button.add_css_class("settings-pane-tab");
    panes.append(&button);
    let stack_for_press = stack.clone();
    let target = format!("pane-{slug}");
    button.connect_clicked(move |_| {
        stack_for_press.set_visible_child_name(&target);
    });
    (button, body)
}

/// The line a route-backed pane paints: "Not read yet." until the press that
/// opens the pane has answered, and the app's projected sentence after.
fn settings_pane_read(pane: &gtk4::Box, slug: &str) -> gtk4::Label {
    let label = gtk4::Label::new(Some("Not read yet."));
    label.set_widget_name(&format!("settings-pane-{slug}-label"));
    label.set_wrap(true);
    label.set_xalign(0.0);
    label.add_css_class("dim-label");
    pane.append(&label);
    label
}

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

/// The tab whose pane is on screen carries `current`, the class the shell's
/// page puts on its own pill; the other nine drop it, so one tab names the
/// pane instead of ten looking alike.
fn mark_current_pane(tabs: &[gtk4::Button], current: &gtk4::Button) {
    for tab in tabs {
        if tab == current {
            tab.add_css_class("current");
        } else {
            tab.remove_css_class("current");
        }
    }
}

/// The desktop/agent-VM reads the port can reach, in the order the
/// Settings picker offers them.
pub(crate) const SYSTEM_READ_ROUTES: [&str; 13] = [
    "chat.history",
    "config.get",
    "vm.health",
    "vm.enrollment_health",
    "messenger.fb-check",
    "messenger.pin_status",
    "podcasts.episodes.list",
    "podcasts.feed.get",
    "feed.infinite",
    "redteam.mocks.get",
    "redteam.sidecar.tail",
    "check",
    "wallet.get",
];

thread_local! {
    static SIGNAL_READS: std::cell::RefCell<Vec<SignalRead>> =
        const { std::cell::RefCell::new(Vec::new()) };
}

/// One Settings write the native page sends: the exact argument the bridge
/// op takes, recorded so a widget test can assert the press without a live
/// account.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum SettingsWrite {
    Theme { theme_id: String },
    BadgeSeen { badge_version: i64 },
    Training { training_enabled: bool },
    IdeasReset,
    OnboardingReset,
    OnboardingComplete,
    MemoryConsolidate,
    MemoryReindex,
}

thread_local! {
    static IDEAS_RESET_ARMED: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
    static ONBOARD_RESET_ARMED: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

thread_local! {
    static SETTINGS_WRITES: std::cell::RefCell<Vec<SettingsWrite>> =
        const { std::cell::RefCell::new(Vec::new()) };
}

pub(crate) fn record_settings_write(write: SettingsWrite) {
    SETTINGS_WRITES.with(|slot| slot.borrow_mut().push(write));
}

#[cfg(test)]
pub(crate) fn take_settings_writes() -> Vec<SettingsWrite> {
    SETTINGS_WRITES.with(|slot| slot.borrow_mut().drain(..).collect())
}

pub(crate) fn record_signal_read(read: SignalRead) {
    SIGNAL_READS.with(|slot| slot.borrow_mut().push(read));
}

#[cfg(test)]
pub(crate) fn take_signal_reads() -> Vec<SignalRead> {
    SIGNAL_READS.with(|slot| slot.borrow_mut().drain(..).collect())
}

/// One account read behind its own press: the button records its
/// `SignalRead`, asks the client once, and the label paints the projected
/// answer — never a raw payload.
fn connect_account_read<T, W, D>(
    button: &gtk4::Button,
    ctx: &Ctx,
    label: &gtk4::Label,
    read: SignalRead,
    work: W,
    render: D,
) where
    T: Send + 'static,
    W: Fn(muse_account::AccountClient) -> Result<T, muse_account::AccountError>
        + Send
        + Sync
        + 'static,
    D: Fn(&T) -> String + 'static,
{
    let ctx = ctx.clone();
    let label_inner = label.clone();
    let work = std::sync::Arc::new(work);
    let render = std::sync::Arc::new(render);
    button.connect_clicked(move |_| {
        let Some(chat) = ctx.chat.upgrade() else {
            return;
        };
        record_signal_read(read);
        let Some(client) = chat.client_handle() else {
            label_inner.set_text("Link your account first.");
            return;
        };
        let label_for_done = label_inner.clone();
        let work = std::sync::Arc::clone(&work);
        let render = std::sync::Arc::clone(&render);
        super::app::dispatch(
            &chat,
            move || work(client),
            move |_chat, answer| match answer {
                Ok(value) => label_for_done.set_text(&render(&value)),
                Err(_) => label_for_done
                    .set_text("The service did not answer that read. Nothing changed."),
            },
        );
    });
}

/// Reset the account's ideas, armed on the first press and sent on the
/// second. Its own arm, so no other control can spend or cancel it.
fn connect_ideas_reset(button: &gtk4::Button, ctx: &Ctx, label: &gtk4::Label) {
    let ctx = ctx.clone();
    let label_inner = label.clone();
    button.connect_clicked(move |_| {
        if !IDEAS_RESET_ARMED.with(|slot| slot.replace(true)) {
            label_inner.set_text("Press again to delete every idea.");
            return;
        }
        IDEAS_RESET_ARMED.with(|slot| slot.set(false));
        let Some(chat) = ctx.chat.upgrade() else {
            return;
        };
        record_settings_write(SettingsWrite::IdeasReset);
        let Some(client) = chat.client_handle() else {
            label_inner.set_text("Link your account first.");
            return;
        };
        let label_for_done = label_inner.clone();
        super::app::dispatch(
            &chat,
            move || client.ideas_reset(),
            move |_chat, answer| match answer {
                Ok(reset) => label_inner_text(
                    &label_for_done,
                    &format!(
                        "Ideas reset: {} deleted, {} feeds deleted.",
                        reset.ideas_deleted.unwrap_or(0),
                        reset.feeds_deleted.unwrap_or(0)
                    ),
                ),
                Err(_) => label_for_done.set_text("The service did not reset the ideas."),
            },
        );
    });
}

fn label_inner_text(label: &gtk4::Label, text: &str) {
    label.set_text(text);
}

/// Restart onboarding, armed on the first press and sent on the second.
fn connect_onboarding_reset(button: &gtk4::Button, ctx: &Ctx, label: &gtk4::Label) {
    let ctx = ctx.clone();
    let label_inner = label.clone();
    button.connect_clicked(move |_| {
        if !ONBOARD_RESET_ARMED.with(|slot| slot.replace(true)) {
            label_inner.set_text("Press again to restart onboarding.");
            return;
        }
        ONBOARD_RESET_ARMED.with(|slot| slot.set(false));
        let Some(chat) = ctx.chat.upgrade() else {
            return;
        };
        record_settings_write(SettingsWrite::OnboardingReset);
        let Some(client) = chat.client_handle() else {
            label_inner.set_text("Link your account first.");
            return;
        };
        let label_for_done = label_inner.clone();
        super::app::dispatch(
            &chat,
            move || client.onboarding_reset(),
            move |_chat, answer| match answer {
                Ok(reset) => label_for_done.set_text(if reset.ok {
                    "Onboarding restarted."
                } else {
                    "The service did not restart onboarding."
                }),
                Err(_) => label_for_done.set_text("The service did not restart onboarding."),
            },
        );
    });
}

/// Finish onboarding, once per press.
fn connect_onboarding_complete(button: &gtk4::Button, ctx: &Ctx, label: &gtk4::Label) {
    let ctx = ctx.clone();
    let label_inner = label.clone();
    button.connect_clicked(move |_| {
        let Some(chat) = ctx.chat.upgrade() else {
            return;
        };
        record_settings_write(SettingsWrite::OnboardingComplete);
        let Some(client) = chat.client_handle() else {
            label_inner.set_text("Link your account first.");
            return;
        };
        let label_for_done = label_inner.clone();
        super::app::dispatch(
            &chat,
            move || client.onboarding_complete(),
            move |_chat, answer| match answer {
                Ok(done) if done.ok => label_for_done
                    .set_text(&format!("Onboarding completed at {}.", done.completed_at)),
                _ => label_for_done.set_text("The service did not finish onboarding."),
            },
        );
    });
}

/// Ask for a memory maintenance pass, once per press.
fn connect_memory_upkeep(button: &gtk4::Button, ctx: &Ctx, label: &gtk4::Label, reindex: bool) {
    let ctx = ctx.clone();
    let label_inner = label.clone();
    button.connect_clicked(move |_| {
        let Some(chat) = ctx.chat.upgrade() else {
            return;
        };
        record_settings_write(if reindex {
            SettingsWrite::MemoryReindex
        } else {
            SettingsWrite::MemoryConsolidate
        });
        let Some(client) = chat.client_handle() else {
            label_inner.set_text("Link your account first.");
            return;
        };
        let label_for_done = label_inner.clone();
        super::app::dispatch(
            &chat,
            move || {
                if reindex {
                    client.memory_reindex()
                } else {
                    client.memory_consolidate()
                }
            },
            move |_chat, answer| match answer {
                Ok(pass) => label_inner_text(
                    &label_for_done,
                    &format!(
                        "{}: {}",
                        pass.status.as_deref().unwrap_or("unknown"),
                        pass.summary.as_deref().unwrap_or("no summary")
                    ),
                ),
                Err(_) => label_for_done.set_text("The service did not answer."),
            },
        );
    });
}

/// Read one whitelisted system route, once per press, from the picker.
fn connect_system_read(
    button: &gtk4::Button,
    ctx: &Ctx,
    picker: &gtk4::DropDown,
    label: &gtk4::Label,
) {
    let ctx = ctx.clone();
    let picker = picker.clone();
    let label_inner = label.clone();
    button.connect_clicked(move |_| {
        let index = picker.selected() as usize;
        let Some(route) = SYSTEM_READ_ROUTES.get(index).copied() else {
            label_inner.set_text("Pick a route first.");
            return;
        };
        let Some(chat) = ctx.chat.upgrade() else {
            return;
        };
        record_signal_read(SignalRead::System(route));
        let Some(client) = chat.client_handle() else {
            label_inner.set_text("Link your account first.");
            return;
        };
        let label_for_done = label_inner.clone();
        super::app::dispatch(
            &chat,
            move || client.system_read(route),
            move |_chat, answer| match answer {
                Ok(read) => {
                    if read.fields.is_empty() {
                        label_for_done.set_text("The route answered without scalars.");
                    } else {
                        let line = read
                            .fields
                            .iter()
                            .map(|field| format!("{}={}", field.key, field.value))
                            .collect::<Vec<_>>()
                            .join(", ");
                        label_for_done.set_text(&line);
                    }
                }
                Err(_) => label_for_done
                    .set_text("The service did not answer that read. Nothing changed."),
            },
        );
    });
}

/// Change the chat theme to the id typed in the entry, once per press.
fn connect_theme_set(button: &gtk4::Button, ctx: &Ctx, entry: &gtk4::Entry, label: &gtk4::Label) {
    let ctx = ctx.clone();
    let entry = entry.clone();
    let label_inner = label.clone();
    button.connect_clicked(move |_| {
        let theme_id = entry.text().trim().to_owned();
        if theme_id.is_empty() {
            label_inner.set_text("Type a theme id first.");
            return;
        }
        let Some(chat) = ctx.chat.upgrade() else {
            return;
        };
        record_settings_write(SettingsWrite::Theme {
            theme_id: theme_id.clone(),
        });
        let Some(client) = chat.client_handle() else {
            label_inner.set_text("Link your account first.");
            return;
        };
        let label_for_done = label_inner.clone();
        super::app::dispatch(
            &chat,
            move || client.chat_theme_set(&theme_id),
            move |_chat, answer| match answer {
                Ok(set) => {
                    label_for_done.set_text(&format!("Theme is now {}.", set.selected_theme_id))
                }
                Err(_) => label_for_done.set_text("The service did not change the theme."),
            },
        );
    });
}

/// Mark the invite badge seen at the version typed in the entry, once.
fn connect_badge_seen(button: &gtk4::Button, ctx: &Ctx, entry: &gtk4::Entry, label: &gtk4::Label) {
    let ctx = ctx.clone();
    let entry = entry.clone();
    let label_inner = label.clone();
    button.connect_clicked(move |_| {
        let Ok(version) = entry.text().trim().parse::<i64>() else {
            label_inner.set_text("Type the badge version as a number.");
            return;
        };
        let Some(chat) = ctx.chat.upgrade() else {
            return;
        };
        record_settings_write(SettingsWrite::BadgeSeen {
            badge_version: version,
        });
        let Some(client) = chat.client_handle() else {
            label_inner.set_text("Link your account first.");
            return;
        };
        let label_for_done = label_inner.clone();
        super::app::dispatch(
            &chat,
            move || client.invite_badge_seen(version),
            move |_chat, answer| match answer {
                Ok(seen) => label_for_done.set_text(&format!(
                    "Badge seen at version {}.",
                    seen.seen_badge_version
                )),
                Err(_) => label_for_done.set_text("The service did not record the badge as seen."),
            },
        );
    });
}

/// Save the training switch's state, once per press.
fn connect_training_save(
    button: &gtk4::Button,
    ctx: &Ctx,
    switch: &gtk4::Switch,
    label: &gtk4::Label,
) {
    let ctx = ctx.clone();
    let switch = switch.clone();
    let label_inner = label.clone();
    button.connect_clicked(move |_| {
        let enabled = switch.is_active();
        let Some(chat) = ctx.chat.upgrade() else {
            return;
        };
        record_settings_write(SettingsWrite::Training {
            training_enabled: enabled,
        });
        let Some(client) = chat.client_handle() else {
            label_inner.set_text("Link your account first.");
            return;
        };
        let label_for_done = label_inner.clone();
        super::app::dispatch(
            &chat,
            move || client.product_training_set(enabled),
            move |_chat, answer| match answer {
                Ok(set) => label_for_done.set_text(&format!(
                    "Training is now {}.",
                    if set.training_enabled { "on" } else { "off" }
                )),
                Err(_) => {
                    label_for_done.set_text("The service did not change the training preference.")
                }
            },
        );
    });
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

/// Read the account's payment methods, once per press.
fn connect_billing_read(button: &gtk4::Button, ctx: &Ctx, label: &gtk4::Label) {
    let ctx = ctx.clone();
    let label_inner = label.clone();
    button.connect_clicked(move |_| {
        let Some(chat) = ctx.chat.upgrade() else {
            return;
        };
        record_signal_read(SignalRead::Billing);
        let Some(client) = chat.client_handle() else {
            label_inner.set_text("Link your account first.");
            return;
        };
        let label_for_done = label_inner.clone();
        super::app::dispatch(
            &chat,
            move || client.billing(),
            move |_chat, answer| match answer {
                Ok(billing) => label_for_done.set_text(&billing_sentence(&billing.payment_methods)),
                Err(_) => label_for_done.set_text("The wallet could not be read. Nothing changed."),
            },
        );
    });
}

/// The sentence a channel inventory paints: one line per provider, never
/// the raw payload.
fn channels_sentence(channels: &[muse_account::ChannelStatus]) -> String {
    if channels.is_empty() {
        return "No channels read yet.".to_owned();
    }
    let linked = channels.iter().filter(|row| row.linked).count();
    let mut lines = vec![format!("{} channels, {linked} linked", channels.len())];
    for row in channels {
        lines.push(format!(
            "{}: {} ({}), via {}{}",
            row.provider,
            row.status,
            if row.enabled { "enabled" } else { "disabled" },
            row.next_action,
            if row.token_configured {
                ", token configured"
            } else {
                ""
            }
        ));
    }
    lines.join("\n")
}

/// Read the channel inventory, once per press.
fn connect_channels_read(button: &gtk4::Button, ctx: &Ctx, label: &gtk4::Label) {
    let ctx = ctx.clone();
    let label_inner = label.clone();
    button.connect_clicked(move |_| {
        let Some(chat) = ctx.chat.upgrade() else {
            return;
        };
        record_signal_read(SignalRead::Channels);
        let Some(client) = chat.client_handle() else {
            label_inner.set_text("Link your account first.");
            return;
        };
        let label_for_done = label_inner.clone();
        super::app::dispatch(
            &chat,
            move || client.channels_status(),
            move |_chat, answer| match answer {
                Ok(channels) => label_for_done.set_text(&channels_sentence(&channels)),
                Err(_) => {
                    label_for_done.set_text("The channels could not be read. Nothing changed.")
                }
            },
        );
    });
}

/// Read the invite badge, once per press.
fn connect_invite_read(button: &gtk4::Button, ctx: &Ctx, label: &gtk4::Label) {
    let ctx = ctx.clone();
    let label_inner = label.clone();
    button.connect_clicked(move |_| {
        let Some(chat) = ctx.chat.upgrade() else {
            return;
        };
        record_signal_read(SignalRead::InviteBadge);
        let Some(client) = chat.client_handle() else {
            label_inner.set_text("Link your account first.");
            return;
        };
        let label_for_done = label_inner.clone();
        super::app::dispatch(
            &chat,
            move || client.invite_badge(),
            move |_chat, answer| match answer {
                Ok(badge) => label_for_done.set_text(&format!(
                    "Invite badge v{} (seen v{}), unseen redemptions: {}",
                    badge.badge_version,
                    badge.seen_badge_version,
                    if badge.has_unseen_invite_redemptions {
                        "yes"
                    } else {
                        "no"
                    }
                )),
                Err(_) => {
                    label_for_done.set_text("The invite badge could not be read. Nothing changed.")
                }
            },
        );
    });
}

/// Read the product-improvement preference, once per press.
fn connect_training_read(button: &gtk4::Button, ctx: &Ctx, label: &gtk4::Label) {
    let ctx = ctx.clone();
    let label_inner = label.clone();
    button.connect_clicked(move |_| {
        let Some(chat) = ctx.chat.upgrade() else {
            return;
        };
        record_signal_read(SignalRead::Training);
        let Some(client) = chat.client_handle() else {
            label_inner.set_text("Link your account first.");
            return;
        };
        let label_for_done = label_inner.clone();
        super::app::dispatch(
            &chat,
            move || client.product_improvements(),
            move |_chat, answer| match answer {
                Ok(pref) => label_for_done.set_text(&format!(
                    "Product training: {} ({})",
                    if pref.training_enabled {
                        "enabled"
                    } else {
                        "disabled"
                    },
                    pref.objection_status
                )),
                Err(_) => label_for_done
                    .set_text("The training preference could not be read. Nothing changed."),
            },
        );
    });
}

pub(crate) fn record_connector_write(write: ConnectorWrite) {
    CONNECTOR_WRITES.with(|slot| slot.borrow_mut().push(write));
}

#[cfg(test)]
pub(crate) fn take_connector_writes() -> Vec<ConnectorWrite> {
    CONNECTOR_WRITES.with(|slot| slot.borrow_mut().drain(..).collect())
}

/// The word and tooltip one row's Disconnect press wears for the arm. One
/// row at a time: arming a new row takes the word off the old one.
fn connector_disconnect_words(
    armed: Option<&str>,
    id: &str,
) -> (&'static str, Option<&'static str>) {
    if armed == Some(id) {
        (
            "Confirm disconnect",
            Some("Press again to disconnect this connector"),
        )
    } else {
        ("Disconnect", None)
    }
}

/// What one Disconnect press means: the first press arms that connector and
/// sends nothing, the second on the same connector confirms. Its own arm.
pub(crate) fn connector_disconnect_press(id: &str) -> bool {
    CONNECTOR_DISCONNECT_ARMED.with(|armed| {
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

pub(crate) fn connector_disconnect_armed() -> Option<String> {
    CONNECTOR_DISCONNECT_ARMED.with(|armed| armed.borrow().clone())
}

/// The catalog was painted again: an arm does not survive a repaint.
pub(crate) fn connector_disconnect_forget() {
    CONNECTOR_DISCONNECT_ARMED.with(|armed| *armed.borrow_mut() = None);
}

/// The word and tooltip one custom row's Delete press wears for the arm.
fn custom_delete_words(armed: Option<&str>, name: &str) -> (&'static str, Option<&'static str>) {
    if armed == Some(name) {
        (
            "Confirm delete",
            Some("Press again to delete this custom connector"),
        )
    } else {
        ("Delete custom", None)
    }
}

/// What one custom Delete press means: the first press arms that custom
/// connector and sends nothing, the second on the same one confirms. Its own
/// arm, separate from the connector disconnect arm.
pub(crate) fn custom_delete_press(name: &str) -> bool {
    CUSTOM_DELETE_ARMED.with(|armed| {
        let mut armed = armed.borrow_mut();
        if armed.as_deref() == Some(name) {
            *armed = None;
            true
        } else {
            *armed = Some(name.to_owned());
            false
        }
    })
}

pub(crate) fn custom_delete_armed() -> Option<String> {
    CUSTOM_DELETE_ARMED.with(|armed| armed.borrow().clone())
}

pub(crate) fn custom_delete_forget() {
    CUSTOM_DELETE_ARMED.with(|armed| *armed.borrow_mut() = None);
}

pub(crate) fn connectors_snapshot() -> HeldConnectors {
    CONNECTOR_STORE.with(|store| store.borrow().clone())
}

pub(crate) fn connectors_requested() {
    CONNECTOR_STORE.with(|store| store.borrow_mut().requested = true);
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

fn connector_row_view(row: &muse_account::ConnectorRow) -> ConnectorRowView {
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
        requested: true,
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

pub(crate) fn connector_row_text(row: &ConnectorRowView) -> String {
    let mut line = format!("{} \u{00b7} {}", row.name, row.state);
    if row.needs_reauth {
        line.push_str(" \u{00b7} needs reauth");
    }
    if row.is_custom {
        line.push_str(" \u{00b7} custom");
    }
    if !row.description.is_empty() {
        line.push_str(&format!("\n{}", row.description));
    }
    line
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

pub(crate) fn connector_detail_text(detail: &HeldConnectorDetail) -> String {
    if let Some(note) = &detail.note {
        return note.clone();
    }
    let Some(row) = &detail.connector else {
        return String::new();
    };
    let mut lines = vec![format!("{}\n{}", row.name, row.description)];
    lines.push(format!(
        "State: {} \u{00b7} kind: {}",
        row.state, row.management_kind
    ));
    if let Some(action) = &detail.action {
        if action.url.is_empty() {
            lines.push(format!("Connect action: {}", action.r#type));
        } else {
            lines.push(format!(
                "Connect action: {} ({})",
                action.r#type, action.url
            ));
        }
    }
    for section in &detail.sections {
        if !section.label.is_empty() {
            lines.push(section.label.clone());
        }
        for group in &section.groups {
            lines.push(format!("{}:", group.label));
            for method in &group.methods {
                lines.push(format!("  {} \u{00b7} {}", method.label, method.mode));
            }
        }
    }
    lines.join("\n")
}

pub(crate) fn repaint_connectors() {
    let page = CONNECTOR_PAGE.with(|slot| slot.borrow().as_ref().and_then(|weak| weak.upgrade()));
    if let Some(page) = page {
        if let Some(status) = find_widget(page.upcast_ref(), "connectors-status")
            .and_then(|widget| widget.downcast::<gtk4::Label>().ok())
        {
            status.set_label(&connectors_sentence(&connectors_snapshot()));
        }
        if let Some(detail) = find_widget(page.upcast_ref(), "connectors-detail")
            .and_then(|widget| widget.downcast::<gtk4::Label>().ok())
        {
            let text = connector_detail_text(&connector_detail_snapshot());
            detail.set_label(&text);
            detail.set_visible(!text.is_empty());
        }
    }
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
    #[serde(skip)]
    pub requested: bool,
}

thread_local! {
    static FEED_SEARCH_STORE: std::cell::RefCell<HeldFeedSearch> =
        std::cell::RefCell::new(HeldFeedSearch::default());
    static FEED_SEARCH_PAGE: std::cell::RefCell<Option<gtk4::glib::WeakRef<gtk4::Box>>> =
        const { std::cell::RefCell::new(None) };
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
        requested: true,
    }
}

/// The search section's one sentence: what it read, that it is searching,
/// that no query was typed, or the refusal's own words.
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

fn feed_search_row_text(unit: &FeedSearchUnitView) -> String {
    let mut lines = Vec::new();
    let mut meta = String::new();
    if !unit.emoji.is_empty() {
        meta.push_str(&unit.emoji);
        meta.push(' ');
    }
    if !unit.kicker.is_empty() {
        meta.push_str(&unit.kicker);
    }
    if !unit.category.is_empty() {
        if !meta.is_empty() {
            meta.push_str(" \u{00b7} ");
        }
        meta.push_str(&unit.category);
    }
    if !unit.edition_local_date.is_empty() {
        if !meta.is_empty() {
            meta.push_str(" \u{00b7} ");
        }
        meta.push_str(&unit.edition_local_date);
    }
    if unit.seen {
        meta.push_str(" \u{00b7} seen");
    }
    if !meta.is_empty() {
        lines.push(meta);
    }
    lines.push(unit.title.clone());
    if !unit.body_md.is_empty() {
        lines.push(unit.body_md.clone());
    }
    lines.join("\n")
}

/// Paint the held search beside the feed cards, from the widget names the
/// page built rather than the widgets themselves, so a repaint after the
/// page is gone cannot borrow it.
pub(crate) fn repaint_feed_search() {
    let page = FEED_SEARCH_PAGE.with(|slot| slot.borrow().as_ref().and_then(|weak| weak.upgrade()));
    let Some(page) = page else {
        return;
    };
    let held = feed_search_snapshot();
    if let Some(status) = find_widget(page.upcast_ref(), "feed-search-status")
        .and_then(|widget| widget.downcast::<gtk4::Label>().ok())
    {
        let sentence = feed_search_sentence(&held);
        status.set_label(&sentence);
        status.set_visible(!sentence.is_empty());
    }
    let Some(list) = named_list(&page, "feed-search-results") else {
        return;
    };
    clear_list(&list);
    let chat = FEED_SEARCH_CHAT.with(|slot| slot.borrow().as_ref().and_then(|weak| weak.upgrade()));
    for unit in &held.units {
        let button = gtk4::Button::with_label(&feed_search_row_text(unit));
        button.set_has_frame(false);
        button.set_halign(gtk4::Align::Start);
        button.set_tooltip_text(Some("Read this unit (read-only)"));
        if let Some(chat) = &chat {
            let chat = std::rc::Rc::downgrade(chat);
            let id = unit.unit_id.clone();
            button.connect_clicked(move |_| {
                if let Some(chat) = chat.upgrade() {
                    chat.load_feed_unit(id.clone());
                }
            });
        }
        list.append(&button);
    }
    let held = feed_unit_snapshot();
    let text = feed_unit_text(&held);
    if let Some(image) = find_widget(page.upcast_ref(), "feed-unit-image") {
        image.set_visible(
            held.unit
                .as_ref()
                .is_some_and(|unit| !unit.image_url.is_empty()),
        );
    }
    if let Some(heading) = find_widget(page.upcast_ref(), "feed-unit-heading") {
        heading.set_visible(!text.is_empty());
    }
    if let Some(detail) = find_widget(page.upcast_ref(), "feed-unit-detail")
        .and_then(|widget| widget.downcast::<gtk4::Label>().ok())
    {
        detail.set_label(&text);
        detail.set_visible(!text.is_empty());
    }
}

/// One feed unit's detail as both windows print it.
#[derive(Clone, Debug, Default, serde::Serialize)]
pub(crate) struct HeldFeedUnitDetail {
    pub unit: Option<muse_account::FeedUnitDetail>,
    pub note: Option<String>,
}

thread_local! {
    static FEED_UNIT_STORE: std::cell::RefCell<HeldFeedUnitDetail> =
        std::cell::RefCell::new(HeldFeedUnitDetail::default());
    static FEED_SEARCH_CHAT: std::cell::RefCell<Option<std::rc::Weak<crate::app::Chat>>> =
        const { std::cell::RefCell::new(None) };
}

pub(crate) fn feed_unit_snapshot() -> HeldFeedUnitDetail {
    FEED_UNIT_STORE.with(|store| store.borrow().clone())
}

/// One Feed write the native page sends: the exact argument the bridge op
/// takes, recorded so a widget test can assert what a press emitted without
/// a live account.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum FeedWrite {
    Seen { unit_id: String },
    Tap { unit_id: String, kind: String },
    Regenerate,
    Reorder { unit_id: String, position: i64 },
    DeletePrompt { prompt_id: String },
}

thread_local! {
    static FEED_WRITES: std::cell::RefCell<Vec<FeedWrite>> =
        const { std::cell::RefCell::new(Vec::new()) };
    static FEED_PROMPT_ID: std::cell::RefCell<String> =
        const { std::cell::RefCell::new(String::new()) };
}

/// The native controls' one exit: the request is recorded, then the chat
/// panel sends it through the bridge exactly once. The web page's read-only
/// slice never reaches this.
fn send_feed_write(chat: &std::rc::Rc<crate::app::Chat>, write: FeedWrite) {
    FEED_WRITES.with(|slot| slot.borrow_mut().push(write.clone()));
    match write {
        FeedWrite::Seen { unit_id } => chat.feed_seen(unit_id),
        FeedWrite::Tap { unit_id, kind } => chat.feed_tap(unit_id, kind),
        FeedWrite::Regenerate => chat.feed_regenerate(),
        FeedWrite::Reorder { unit_id, position } => chat.feed_reorder(unit_id, position),
        FeedWrite::DeletePrompt { prompt_id } => chat.feed_prompt_delete(prompt_id),
    }
}

#[cfg(test)]
pub(crate) fn take_feed_writes() -> Vec<FeedWrite> {
    FEED_WRITES.with(|slot| slot.borrow_mut().drain(..).collect())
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

pub(crate) fn repaint_feed_unit() {
    repaint_feed_search();
}
