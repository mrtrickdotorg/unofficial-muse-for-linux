//! The one read-only export window the command layer still opens.
//!
//! `WebRoutes`' space export answers by showing the service's HTML in a window
//! of the app's own (`space.preview`), so the builder lives here rather than in
//! the deleted `pages` module. Nothing else in the shell path touches GTK.

use gtk4::prelude::*;

/// A space's exported HTML in its own window. The parent is the transient
/// owner when a GTK row asked; the shell's press has none.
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
        "{} \u{00b7} {} bytes",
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
            let capped = gtk4::Label::new(Some(&format!(
                "\u{2026}(showing the first {LIMIT} characters)"
            )));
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
