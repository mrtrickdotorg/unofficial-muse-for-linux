//! Transcript view for the rewrite: GTK builders for `chat` rows.
//! Structure is built eagerly; rows fill in lazily as history reads
//! land. Everything size-bounded: labels wrap, long texts ellipsize
//! at the widget level, no row ever blocks the main thread.
//!
//! The chat surface wires these builders later in this milestone;
//! until then the live app does not reference them yet.
#![allow(dead_code)]

use super::widget::{describe, glyph_button, live_region};
use adw::prelude::*;
use muse_account::MessageAttachment;

use super::chat::{Role, TranscriptRow};

/// One rendered row, ready to append to the transcript list. Held link
/// cards ride along so an assistant row paints its previews with the
/// row; urls with no held card stay text-only until a fetch lands.
/// `newest` marks the last row of the log, whose words are the
/// transcript's live region: a reply that lands is heard as it lands.
pub fn row_widget(
    row: &TranscriptRow,
    on_option: &std::rc::Rc<dyn Fn(String)>,
    on_react: &std::rc::Rc<dyn Fn(String, String)>,
    on_reply: &std::rc::Rc<dyn Fn(String, String)>,
    previews: &std::collections::HashMap<
        String,
        (muse_account::LinkPreview, Option<std::path::PathBuf>),
    >,
    show_head: bool,
    newest: bool,
) -> gtk4::Widget {
    match row {
        TranscriptRow::DayDivider { label } => {
            let widget = gtk4::Label::new(Some(label));
            widget.set_halign(gtk4::Align::Center);
            widget.set_margin_top(12);
            widget.set_margin_bottom(4);
            widget.add_css_class("dim-label");
            widget.upcast()
        }
        TranscriptRow::Message {
            role,
            text,
            options,
            selected_option,
            attachments,
            sent_at,
            id,
            reply_to,
            ..
        } => {
            let parts = MessageParts {
                role,
                text,
                options,
                selected: selected_option.as_deref(),
                sent_at: sent_at.as_deref(),
                show_head,
                newest,
                attachments,
                id,
                reply_to: reply_to.as_deref(),
            };
            message_widget(&parts, on_option, on_react, on_reply, previews)
        }
        TranscriptRow::Notice { text } => {
            let widget = gtk4::Label::new(Some(text));
            widget.set_halign(gtk4::Align::Center);
            widget.set_wrap(true);
            widget.set_margin_top(8);
            widget.set_margin_bottom(8);
            widget.add_css_class("dim-label");
            if newest {
                live_region(&widget);
            }
            widget.upcast()
        }
    }
}

/// The widget name of the running-status row, so a repaint can find and drop
/// the one it painted instead of tearing the whole log down.
pub const PENDING_WIDGET: &str = "chat-pending";

/// The running status while a send is in flight: one Muse bubble in the place
/// the reply will land, with the toolkit's spinner. Built beside the message
/// rows so it shares their shape -- a reader sees work in progress in the
/// conversation, not a thread that stopped after the question.
pub fn pending_row() -> gtk4::Widget {
    let column = gtk4::Box::new(gtk4::Orientation::Vertical, 4);
    column.set_halign(gtk4::Align::Start);
    column.set_margin_start(12);
    column.set_margin_end(12);
    let head = gtk4::Box::new(gtk4::Orientation::Horizontal, 8);
    let avatar = gtk4::Label::new(Some("✦"));
    avatar.add_css_class("muse-avatar-small");
    let name = gtk4::Label::new(Some("Muse"));
    name.add_css_class("dim-label");
    head.append(&avatar);
    head.append(&name);
    let bubble = gtk4::Box::new(gtk4::Orientation::Horizontal, 10);
    bubble.add_css_class("muse-assistant-text");
    let spinner = gtk4::Spinner::new();
    spinner.set_spinning(true);
    spinner.set_valign(gtk4::Align::Center);
    let words = gtk4::Label::new(Some("Muse is replying…"));
    live_region(&words);
    bubble.append(&spinner);
    bubble.append(&words);
    column.append(&head);
    column.append(&bubble);
    column.upcast()
}

/// What one message row needs to paint: the row's own fields plus
/// whether it opens an assistant turn. A struct, not nine
/// parameters.
struct MessageParts<'a> {
    role: &'a Role,
    text: &'a str,
    options: &'a [String],
    selected: Option<&'a str>,
    sent_at: Option<&'a str>,
    show_head: bool,
    newest: bool,
    attachments: &'a [MessageAttachment],
    id: &'a str,
    /// The turn this message answers, already named for display.
    reply_to: Option<&'a str>,
}

fn message_widget(
    parts: &MessageParts,
    on_option: &std::rc::Rc<dyn Fn(String)>,
    on_react: &std::rc::Rc<dyn Fn(String, String)>,
    on_reply: &std::rc::Rc<dyn Fn(String, String)>,
    previews: &std::collections::HashMap<
        String,
        (muse_account::LinkPreview, Option<std::path::PathBuf>),
    >,
) -> gtk4::Widget {
    let MessageParts {
        role,
        text,
        options,
        selected,
        sent_at,
        show_head,
        newest,
        attachments,
        id,
        reply_to,
    } = parts;
    let column = gtk4::Box::new(gtk4::Orientation::Vertical, 4);
    match role {
        Role::User => column.set_halign(gtk4::Align::End),
        _ => column.set_halign(gtk4::Align::Start),
    }
    column.set_margin_start(12);
    column.set_margin_end(12);
    // The web names the assistant above each answer: avatar, name,
    // time. One header opens an assistant turn; follow-up rows in the
    // same turn carry none.
    if matches!(role, Role::Assistant) && *show_head {
        let head = gtk4::Box::new(gtk4::Orientation::Horizontal, 8);
        let avatar = gtk4::Label::new(Some("✦"));
        avatar.add_css_class("muse-avatar-small");
        let name = gtk4::Label::new(Some("Muse"));
        name.add_css_class("dim-label");
        head.append(&avatar);
        head.append(&name);
        column.append(&head);
    }

    // The turn this message answers, named above the bubble the way the
    // composer's quote bar names one. Plain text, one line: the target's
    // own markup is never re-rendered here.
    if let Some(reply) = reply_to {
        let quoted = gtk4::Label::new(Some(&format!("Replying to: {reply}")));
        quoted.set_xalign(0.0);
        quoted.set_ellipsize(gtk4::pango::EllipsizeMode::End);
        quoted.set_max_width_chars(64);
        quoted.add_css_class("muse-reply-to");
        column.append(&quoted);
    }

    let bubble = gtk4::Label::new(None);
    bubble.set_markup(&super::chat::render_markup(text));
    bubble.set_wrap(true);
    bubble.set_wrap_mode(gtk4::pango::WrapMode::WordChar);
    bubble.set_selectable(true);
    bubble.set_xalign(0.0);
    // The web's split: the reader's words in a blue pill, the
    // assistant's in a dark grey bubble. The classes carry the web
    // surfaces; the text itself renders markdown to Pango above.
    if matches!(role, Role::User) {
        bubble.add_css_class("muse-user-bubble");
    } else {
        bubble.add_css_class("muse-assistant-text");
    }
    // The newest turn is the log's live region: one status node whose
    // words change while a reply arrives, instead of a reader hunting
    // the bottom of a thread that filled in behind them.
    if *newest {
        live_region(&bubble);
    }
    column.append(&bubble);

    // The web hangs actions under the answer: a Copy button that
    // writes the response text to the clipboard. Local-only, never
    // a write. Reply stages the row as a quote above the composer,
    // and the send carries that turn's id as the stream's
    // `in_reply_to`; the excerpt stays in the bar.
    let is_assistant = matches!(role, Role::Assistant);
    if is_assistant || matches!(role, Role::User) {
        let actions = gtk4::Box::new(gtk4::Orientation::Horizontal, 8);
        actions.set_halign(gtk4::Align::Start);
        if is_assistant {
            let copy = gtk4::Button::with_label("Copy");
            copy.add_css_class("flat");
            describe(&copy, "Copy response");
            // The row can grow after it is built: a reply that arrives
            // in pieces is rewritten in place, not rebuilt. Both
            // actions therefore read the bubble at press time, so a
            // half-arrived answer is never all that gets copied or
            // quoted.
            let live = bubble.clone();
            copy.connect_clicked(move |button| {
                button.clipboard().set_text(&live.text());
            });
            actions.append(&copy);
            // The web hangs a React action beside Copy: one press
            // toggles a heart on the message through the live-probed
            // reactions.toggle shape. The answer names the new state;
            // the row itself carries no reaction display to go stale.
            let react = glyph_button("❤", "React to this message");
            react.add_css_class("flat");
            {
                let react_on = on_react.clone();
                let id: String = (*id).into();
                react.connect_clicked(move |_| {
                    react_on(id.clone(), "❤".to_owned());
                });
            }
            actions.append(&react);
        }
        let reply = gtk4::Button::with_label("Reply");
        reply.add_css_class("flat");
        describe(&reply, "Reply to this message");
        {
            let reply_on = on_reply.clone();
            let id: String = (*id).into();
            let live = bubble.clone();
            reply.connect_clicked(move |_| {
                reply_on(id.clone(), live.text().to_string());
            });
        }
        actions.append(&reply);
        column.append(&actions);
    }

    if !options.is_empty() {
        // The web stacks options full-width, one row each; the
        // reader's pick carries a check at the row's end. Labels wrap
        // so a long option can never force the transcript wider than
        // the viewport — a button's own label never wraps.
        let choices = gtk4::Box::new(gtk4::Orientation::Vertical, 8);
        for option in options.iter() {
            // The web marks the reader's pick with a check; the class
            // draws the blue edge. Both ride the service's own
            // selected_option, never a local guess.
            let picked = *selected == Some(option.as_str());
            let button = gtk4::Button::new();
            button.add_css_class("muse-option");
            if picked {
                button.add_css_class("muse-option-selected");
            }
            let row = gtk4::Box::new(gtk4::Orientation::Horizontal, 8);
            let label = gtk4::Label::new(Some(option));
            label.set_hexpand(true);
            label.set_xalign(0.0);
            label.set_wrap(true);
            label.set_wrap_mode(gtk4::pango::WrapMode::WordChar);
            row.append(&label);
            if picked {
                let check = gtk4::Label::new(Some("✓"));
                row.append(&check);
            }
            button.set_child(Some(&row));
            let callback = on_option.clone();
            let text = option.clone();
            button.connect_clicked(move |_| callback(text.clone()));
            choices.append(&button);
        }
        column.append(&choices);
    }
    for attachment in attachments.iter() {
        column.append(&attachment_card(attachment));
    }
    // The Mac panel cards linked pages under the assistant's words.
    // Only held cards paint: a url with no fetched card stays a plain
    // link in the text until its fetch lands and repaints the row.
    if !matches!(role, Role::User) {
        for link in super::chat::extract_links(text, 2) {
            if let Some((preview, thumb)) = previews.get(&link) {
                column.append(&link_card(preview, &link, thumb.as_deref()));
            }
        }
    }
    // The web centres one quiet stamp above the reader's turn; the
    // answer below it carries the group's own time. The stamp sits on
    // the full-width row, never on the end-aligned bubble column.
    if matches!(role, Role::User)
        && let Some(time) = super::chat::format_time(*sent_at)
    {
        let outer = gtk4::Box::new(gtk4::Orientation::Vertical, 2);
        let stamp = gtk4::Label::new(Some(&time));
        stamp.set_halign(gtk4::Align::Center);
        stamp.add_css_class("muse-time");
        outer.append(&stamp);
        outer.append(&column);
        return outer.upcast();
    }
    column.upcast()
}

/// One attachment card: name plus the largest useful display fields.
/// Bytes and hashes never cross into the client, so there is nothing
/// here that could leak a local path. The card wraps: a long file
/// name must never force the transcript wider than the viewport.
pub fn attachment_card(attachment: &MessageAttachment) -> gtk4::Widget {
    let mut lines = vec![attachment.filename.clone()];
    if let (Some(width), Some(height)) = (attachment.width, attachment.height) {
        lines.push(format!("{width} × {height}"));
    }
    if let Some(size) = attachment.bytes_len {
        lines.push(format!("{} bytes", size));
    }
    if let Some(caption) = attachment.caption.as_deref()
        && !caption.is_empty()
    {
        lines.push(caption.to_owned());
    }
    if let Some(transcription) = attachment.transcription.as_deref()
        && !transcription.is_empty()
    {
        lines.push(transcription.to_owned());
    }
    let card = gtk4::Label::new(Some(&lines.join("\n")));
    card.set_xalign(0.0);
    card.set_wrap(true);
    card.set_wrap_mode(gtk4::pango::WrapMode::WordChar);
    card.add_css_class("card");
    card.upcast()
}

/// One link-preview card: the thumbnail when its artwork fetched,
/// then the title, the description, and the url. A thin answer is a
/// thin card: whatever fields are missing simply do not paint.
pub fn link_card(
    preview: &muse_account::LinkPreview,
    link: &str,
    thumb: Option<&std::path::Path>,
) -> gtk4::Widget {
    let card = gtk4::Box::new(gtk4::Orientation::Horizontal, 10);
    card.add_css_class("muse-link-card");
    if let Some(path) = thumb {
        let picture = gtk4::Picture::for_filename(path);
        picture.set_size_request(96, 96);
        picture.set_can_shrink(true);
        card.append(&picture);
    }
    let facts = gtk4::Box::new(gtk4::Orientation::Vertical, 2);
    facts.set_hexpand(true);
    let title = preview.title.as_deref().unwrap_or(link);
    let headline = gtk4::Label::new(Some(title));
    headline.set_xalign(0.0);
    headline.set_wrap(true);
    headline.add_css_class("muse-link-title");
    facts.append(&headline);
    if let Some(description) = preview.description.as_deref()
        && !description.is_empty()
    {
        let blurb = gtk4::Label::new(Some(description));
        blurb.set_xalign(0.0);
        blurb.set_wrap(true);
        blurb.set_lines(3);
        blurb.set_ellipsize(gtk4::pango::EllipsizeMode::End);
        facts.append(&blurb);
    }
    let source = gtk4::Label::new(Some(preview.site_name.as_deref().unwrap_or(link)));
    source.set_xalign(0.0);
    source.set_ellipsize(gtk4::pango::EllipsizeMode::End);
    source.add_css_class("dim-label");
    facts.append(&source);
    card.append(&facts);
    card.upcast()
}

/// The message bubble inside a built row: the label the reader's words
/// or the answer's words are painted into. Pre-order, so the bubble is
/// reached before the action buttons that follow it.
fn bubble_in(row: &gtk4::Widget) -> Option<gtk4::Label> {
    let mut stack = vec![row.clone()];
    while let Some(widget) = stack.pop() {
        let is_bubble =
            widget.has_css_class("muse-assistant-text") || widget.has_css_class("muse-user-bubble");
        if is_bubble && let Ok(label) = widget.clone().downcast::<gtk4::Label>() {
            return Some(label);
        }
        let mut children: Vec<gtk4::Widget> = Vec::new();
        let mut child = widget.first_child();
        while let Some(next) = child {
            children.push(next.clone());
            child = next.next_sibling();
        }
        for child in children.into_iter().rev() {
            stack.push(child);
        }
    }
    None
}

/// Rewrite the newest turn's words where they are, leaving the rows
/// above untouched. A reply that arrives in pieces keeps its row and
/// its widgets this way: the words change under the reader instead of
/// a second turn taking the first one's place, which is what makes the
/// growing turn's live region speak. Answers false when the newest row
/// has no bubble (a notice, a divider, an empty log), so the caller
/// rebuilds instead of guessing.
pub fn set_newest_text(list: &gtk4::ListBox, text: &str) -> bool {
    let Some(row) = list.last_child() else {
        return false;
    };
    let Some(bubble) = bubble_in(&row) else {
        return false;
    };
    bubble.set_markup(&super::chat::render_markup(text));
    true
}

/// Replace the transcript list contents with freshly built rows.
pub fn populate(
    list: &gtk4::ListBox,
    rows: &[TranscriptRow],
    on_option: &std::rc::Rc<dyn Fn(String)>,
    on_react: &std::rc::Rc<dyn Fn(String, String)>,
    on_reply: &std::rc::Rc<dyn Fn(String, String)>,
    previews: &std::collections::HashMap<
        String,
        (muse_account::LinkPreview, Option<std::path::PathBuf>),
    >,
) {
    while let Some(child) = list.first_child() {
        list.remove(&child);
    }
    // One assistant header opens each assistant turn: a row shows it
    // when the row before it was not an assistant row.
    let mut prev_assistant = false;
    let newest = rows.len().saturating_sub(1);
    for (index, row) in rows.iter().enumerate() {
        let assistant = matches!(
            row,
            TranscriptRow::Message {
                role: Role::Assistant,
                ..
            }
        );
        list.append(&row_widget(
            row,
            on_option,
            on_react,
            on_reply,
            previews,
            assistant && !prev_assistant,
            index == newest,
        ));
        prev_assistant = assistant;
    }
}

#[cfg(test)]
mod tests {
    use super::super::chat::build_rows;
    use super::*;

    fn history() -> Vec<muse_account::HistoryMessage> {
        vec![
            muse_account::HistoryMessage {
                message_id: "a".to_owned(),
                seq: 0,
                role: "user".to_owned(),
                text: "hi".to_owned(),
                timestamp: Some("2026-11-10T12:00:00Z".to_owned()),
                status: None,
                options: Vec::new(),
                selected_option: None,
                attachments: Vec::new(),
                reply_to_message_id: None,
                reply_to_text: None,
            },
            muse_account::HistoryMessage {
                message_id: "b".to_owned(),
                seq: 1,
                role: "assistant".to_owned(),
                text: "hello back".to_owned(),
                timestamp: Some("2026-11-10T12:01:00Z".to_owned()),
                status: None,
                options: Vec::new(),
                selected_option: None,
                attachments: Vec::new(),
                reply_to_message_id: None,
                reply_to_text: None,
            },
        ]
    }

    /// Every button labeled `label` under a widget, however nested.
    fn find_buttons(root: &gtk4::Widget, label: &str) -> Vec<gtk4::Button> {
        let mut found = Vec::new();
        let mut child = root.first_child();
        while let Some(next) = child {
            if let Ok(button) = next.clone().downcast::<gtk4::Button>()
                && button.label().as_deref() == Some(label)
            {
                found.push(button);
            }
            found.extend(find_buttons(&next, label));
            child = next.next_sibling();
        }
        found
    }

    /// Needs a display: run under `xvfb-run --test-threads=1`. The
    /// suite's only `gtk::init`: GTK binds init to the calling thread,
    /// so every widget assertion lives in this one test.
    #[test]
    #[ignore]
    fn transcript_renders_one_widget_per_row() {
        gtk4::init().expect("gtk init");
        let rows = build_rows(&history());
        let list = gtk4::ListBox::new();
        let on_option: std::rc::Rc<dyn Fn(String)> = std::rc::Rc::new(|_| {});
        let previews = std::collections::HashMap::new();
        let on_react: std::rc::Rc<dyn Fn(String, String)> = std::rc::Rc::new(|_, _| {});
        let on_reply: std::rc::Rc<dyn Fn(String, String)> = std::rc::Rc::new(|_, _| {});
        populate(&list, &rows, &on_option, &on_react, &on_reply, &previews);
        let mut count = 0;
        let mut child = list.first_child();
        while child.is_some() {
            count += 1;
            child = child.and_then(|visible| visible.next_sibling());
        }
        assert_eq!(count, rows.len());

        // The assistant row carries one Copy button; the user row
        // carries none. Both rows carry Reply (quote staging only).
        let copies = find_buttons(list.upcast_ref(), "Copy");
        assert_eq!(copies.len(), 1);
        assert_eq!(copies[0].tooltip_text().as_deref(), Some("Copy response"));
        let replies = find_buttons(list.upcast_ref(), "Reply");
        assert_eq!(replies.len(), 2);

        // A reply that grows keeps its widgets: the newest turn is
        // rewritten where it stands, never rebuilt.
        newest_row_is_rewritten_in_place();
        assert_eq!(
            replies[0].tooltip_text().as_deref(),
            Some("Reply to this message")
        );

        // Wide content must never force a row wider than the
        // transcript column: long file names wrap, long options wrap.
        // An over-wide row used to shove the whole transcript past the
        // viewport with no horizontal scrollbar to reach it. Rows live
        // inside an 800px clamp, so no row may demand more than that.
        let wide_option = "A very long option button label that describes an entire action in one breath and keeps going past any reasonable width".to_owned();
        let wide = vec![
            muse_account::HistoryMessage {
                message_id: "wide-a".to_owned(),
                seq: 0,
                role: "assistant".to_owned(),
                text: "http://chaosco.app/, last crawled Nov 19. That is the plain-HTTP version."
                    .to_owned(),
                timestamp: Some("2026-11-19T12:00:00Z".to_owned()),
                status: None,
                options: vec![wide_option],
                selected_option: None,
                attachments: vec![muse_account::MessageAttachment {
                    filename: "x".repeat(220),
                    mime_type: None,
                    kind: None,
                    bytes_len: None,
                    width: None,
                    height: None,
                    caption: None,
                    transcription: None,
                    sha256: None,
                }],
                reply_to_message_id: None,
                reply_to_text: None,
            },
            muse_account::HistoryMessage {
                message_id: "wide-b".to_owned(),
                seq: 1,
                role: "user".to_owned(),
                text: "https://chaosco.app/sitemap.xml already ends with the right line."
                    .to_owned(),
                timestamp: Some("2026-11-19T12:01:00Z".to_owned()),
                status: None,
                options: Vec::new(),
                selected_option: None,
                attachments: Vec::new(),
                reply_to_message_id: None,
                reply_to_text: None,
            },
        ];
        let wide_rows = build_rows(&wide);
        let wide_list = gtk4::ListBox::new();
        populate(
            &wide_list, &wide_rows, &on_option, &on_react, &on_reply, &previews,
        );
        let wide_scrolled = gtk4::ScrolledWindow::new();
        wide_scrolled.set_policy(gtk4::PolicyType::Never, gtk4::PolicyType::Automatic);
        wide_scrolled.set_child(Some(&wide_list));
        let wide_window = gtk4::Window::new();
        wide_window.set_default_size(900, 600);
        wide_window.set_child(Some(&wide_scrolled));
        wide_window.present();
        super::super::app::pump_gtk(200);
        let mut child = wide_list.first_child();
        while let Some(next) = child {
            let (min_w, ..) = next.measure(gtk4::Orientation::Horizontal, -1);
            assert!(
                min_w <= 800,
                "row demands more than the transcript column: min={min_w}"
            );
            child = next.next_sibling();
        }
        wide_window.close();

        let built = super::super::composer::ComposerRow::build();
        let mut composer = super::super::composer::Composer::new();
        composer.set_text("hi");
        built.refresh(&composer);
        assert!(built.send.is_sensitive());
        assert!(built.send.is_visible());
        assert!(!built.stop.is_sensitive());
        assert!(!built.stop.is_visible());
        composer.begin_send();
        built.refresh(&composer);
        assert!(!built.send.is_sensitive());
        assert!(!built.send.is_visible());
        assert!(built.stop.is_sensitive());
        assert!(built.stop.is_visible());

        // A held card paints beside the row; a thin answer paints
        // only what it carries.
        let preview = muse_account::LinkPreview {
            title: Some("Ovenbird Cookware".to_owned()),
            description: Some("Cast iron goods".to_owned()),
            image_url: None,
            url: Some("https://example.com/pot".to_owned()),
            site_name: Some("example.com".to_owned()),
            keys: vec!["title".to_owned()],
        };
        let card = link_card(&preview, "https://example.com/pot", None);
        let facts = card
            .downcast::<gtk4::Box>()
            .expect("card is a box")
            .last_child()
            .expect("card has facts");
        assert!(facts.first_child().is_some());

        // Every page builds and refills without an account, the way a
        // sidebar click reaches it: structure first, live reads only
        // with a chat attached. A wrong downcast or a missed nested
        // lookup panics here instead of in the reader's session.
        let pages = super::super::pages::Ctx {
            chat: std::rc::Weak::new(),
            stack: gtk4::Stack::new(),
            sidebar: gtk4::ListBox::new(),
            history: gtk4::ListBox::new(),
            profile_name: gtk4::Label::new(None),
            rail: Vec::new(),
            show_signin: std::rc::Rc::new(|| {}) as std::rc::Rc<dyn Fn()>,
            updates: std::rc::Rc::new(std::cell::RefCell::new(
                super::super::update::UpdateCheck::default(),
            )),
        };
        for name in super::super::pages::PAGES {
            super::super::pages::show(&pages, name);
            assert!(pages.stack.child_by_name(name).is_some());
        }
        // Every bundled rail glyph loads: a missing resource paints a
        // blank button, so the suite fails instead of the reader
        // staring at an empty rail.
        super::super::register_icons();
        for glyph in [
            "menu", "chat", "search", "library", "ideas", "tasks", "shapes", "monitor", "new",
            "download",
        ] {
            let image =
                gtk4::Image::from_resource(&format!("/org/kythos/MuseLinux/icons/{glyph}.svg"));
            image.set_pixel_size(20);
            assert!(image.paintable().is_some(), "rail glyph loads: {glyph}");
        }
        // A widget frame builds without taking the process down: the
        // feed mounts these for live graphics, so construction itself
        // has to be probe-safe on a bare display.
        // Reply stages its quote without taking the process down: the
        // quote bar paints from the same composer the button just
        // borrowed, so a borrow held across the repaint panics here
        // instead of in the reader's session.
        let (reply_chat, _ui) = super::super::app::Chat::build(
            gtk4::ListBox::new(),
            super::super::composer::ComposerRow::build(),
        );
        reply_chat.stage_reply("m1".to_owned(), "the quoted words".to_owned());
        reply_chat.stage_reply("".to_owned(), "no id, no quote".to_owned());
        super::super::app::verify_chat_scroll_navigation();
        let _frame = super::super::widget::widget_frame("<b>hi</b>", Some("fallback"));

        // The Library unshare repaint, for the same one-init reason:
        // its assertions build widgets too, so they live here beside
        // the rest instead of initializing GTK a second time.
        super::super::pages::tests::a_press_rewords_every_row_from_the_one_arm();
    }

    /// The newest turn is rewritten where it stands, never rebuilt: a
    /// reply that arrives in pieces keeps its row, its bubble and the
    /// status role a reader is listening to, and only the words change.
    /// The live app decides this from the history fingerprint; the
    /// rewrite itself is `set_newest_text`, so that is what this pins.
    ///
    /// Not its own `#[test]`: GTK may be initialized from one thread
    /// only, libtest gives every test its own thread, and a second
    /// initializing test panics before it asserts anything. It runs
    /// from the suite's one GTK test, beside the other widget checks.
    fn newest_row_is_rewritten_in_place() {
        let mut messages = history();
        messages[1].text = "hel".to_owned();
        let rows = build_rows(&messages);
        let list = gtk4::ListBox::new();
        let on_option: std::rc::Rc<dyn Fn(String)> = std::rc::Rc::new(|_| {});
        let on_react: std::rc::Rc<dyn Fn(String, String)> = std::rc::Rc::new(|_, _| {});
        let on_reply: std::rc::Rc<dyn Fn(String, String)> = std::rc::Rc::new(|_, _| {});
        let previews = std::collections::HashMap::new();
        populate(&list, &rows, &on_option, &on_react, &on_reply, &previews);

        fn row_count(list: &gtk4::ListBox) -> usize {
            let mut count = 0;
            let mut child = list.first_child();
            while child.is_some() {
                count += 1;
                child = child.and_then(|row| row.next_sibling());
            }
            count
        }

        let first_row = list.first_child().expect("first row");
        let newest = list.last_child().expect("newest row");
        let bubble = bubble_in(&newest).expect("newest bubble");
        let rows_before = row_count(&list);
        assert_eq!(bubble.text().as_str(), "hel");
        assert_eq!(bubble.accessible_role(), gtk4::AccessibleRole::Status);

        // The same id, more words: what a reply streaming in looks
        // like to the view.
        assert!(set_newest_text(&list, "hello back, and then some"));

        let newest_after = list.last_child().expect("newest row");
        assert_eq!(
            newest_after.as_ptr(),
            newest.as_ptr(),
            "the newest row was rebuilt instead of rewritten"
        );
        assert_eq!(
            list.first_child().expect("first row").as_ptr(),
            first_row.as_ptr(),
            "a row above the newest turn was rebuilt"
        );
        assert_eq!(row_count(&list), rows_before, "the list was rebuilt");
        let bubble_after = bubble_in(&newest_after).expect("newest bubble");
        assert_eq!(
            bubble_after.as_ptr(),
            bubble.as_ptr(),
            "the bubble was replaced instead of rewritten"
        );
        assert_eq!(bubble_after.text().as_str(), "hello back, and then some");
        assert_eq!(
            bubble_after.accessible_role(),
            gtk4::AccessibleRole::Status,
            "the live region lost its role when the words changed"
        );
    }
}
