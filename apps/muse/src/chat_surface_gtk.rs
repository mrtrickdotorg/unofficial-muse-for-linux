//! The GTK implementation of [`ChatSurface`](crate::chat_surface::ChatSurface).
//!
//! Kept apart from the trait so the trait itself never names a GTK type: this
//! file is deleted with the renderer, and the headless surface takes over
//! without touching a caller.

use std::rc::{Rc, Weak};

use gtk4::prelude::*;

use crate::chat_surface::ChatSurface;
use crate::composer::{Composer, ComposerRow, ReplyQuote};

pub(crate) struct GtkSurface {
    row: Weak<ComposerRow>,
    heading: gtk4::Label,
    delete: gtk4::Button,
    notice: gtk4::Label,
    older: gtk4::Button,
    model: gtk4::ComboBoxText,
    panel: gtk4::Box,
    transcript: gtk4::ListBox,
}

/// The widgets a GTK surface paints, named once at build time.
pub(crate) struct GtkParts<'a> {
    pub heading: &'a gtk4::Label,
    pub delete: &'a gtk4::Button,
    pub notice: &'a gtk4::Label,
    pub older: &'a gtk4::Button,
    pub model: &'a gtk4::ComboBoxText,
    pub panel: &'a gtk4::Box,
    pub transcript: &'a gtk4::ListBox,
}

impl GtkSurface {
    pub(crate) fn new(row: &Rc<ComposerRow>, parts: GtkParts<'_>) -> Self {
        Self {
            row: Rc::downgrade(row),
            heading: parts.heading.clone(),
            delete: parts.delete.clone(),
            notice: parts.notice.clone(),
            older: parts.older.clone(),
            model: parts.model.clone(),
            panel: parts.panel.clone(),
            transcript: parts.transcript.clone(),
        }
    }
}

impl ChatSurface for GtkSurface {
    fn refresh_composer(&self, composer: &Composer) {
        if let Some(row) = self.row.upgrade() {
            row.refresh(composer);
        }
    }

    fn set_input_text(&self, text: &str) {
        if let Some(row) = self.row.upgrade() {
            row.set_input_text(text);
        }
    }

    fn input_text(&self) -> String {
        self.row
            .upgrade()
            .map(|row| row.input_text())
            .unwrap_or_default()
    }

    fn paint_reply(&self, reply: Option<&ReplyQuote>) {
        if let Some(row) = self.row.upgrade() {
            row.paint_reply(reply);
        }
    }

    fn heading_text(&self, text: &str) {
        self.heading.set_text(text);
    }

    fn delete_label(&self, text: &str) {
        self.delete.set_label(text);
    }

    fn notice(&self, text: &str, visible: bool) {
        self.notice.set_text(text);
        self.notice.set_visible(visible);
    }

    fn older_label(&self, text: &str, sensitive: bool) {
        self.older.set_label(text);
        self.older.set_sensitive(sensitive);
    }

    fn model_reset(&self) {
        self.model.remove_all();
    }

    fn model_add(&self, id: &str) {
        self.model.append_text(id);
    }

    fn model_select(&self, id: Option<&str>) {
        self.model.set_active_id(id);
    }

    fn on_model_changed(&self, picked: std::rc::Rc<dyn Fn(String)>) {
        self.model.connect_changed(move |combo| {
            if let Some(id) = combo.active_id() {
                picked(id.to_string());
            }
        });
    }

    fn panel_shown(&self) -> bool {
        self.panel.is_visible()
    }

    fn show_panel(&self, shown: bool) {
        self.panel.set_visible(shown);
    }

    fn render_rows(
        &self,
        rows: &[crate::chat::TranscriptRow],
        on_option: &std::rc::Rc<dyn Fn(String)>,
        on_react: &std::rc::Rc<dyn Fn(String, String)>,
        on_reply: &std::rc::Rc<dyn Fn(String, String)>,
        previews: &std::collections::HashMap<
            String,
            (muse_account::LinkPreview, Option<std::path::PathBuf>),
        >,
    ) {
        crate::chat_view::populate(
            &self.transcript,
            rows,
            on_option,
            on_react,
            on_reply,
            previews,
        );
    }

    fn rewrite_newest(&self, text: &str) -> bool {
        crate::chat_view::set_newest_text(&self.transcript, text)
    }

    fn pending(&self, showing: bool) {
        let existing = crate::app::pending_child(&self.transcript);
        match (showing, existing) {
            (true, None) => {
                let row = crate::chat_view::pending_row();
                row.set_widget_name(crate::chat_view::PENDING_WIDGET);
                self.transcript.append(&row);
            }
            (false, Some(row)) => self.transcript.remove(&row),
            _ => {}
        }
    }

    fn focus_transcript(&self) -> bool {
        self.transcript.grab_focus()
    }

    fn focus_input(&self) -> bool {
        self.row
            .upgrade()
            .map(|row| row.input.grab_focus())
            .unwrap_or(false)
    }
}
