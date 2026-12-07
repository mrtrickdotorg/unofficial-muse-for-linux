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
}

impl GtkSurface {
    pub(crate) fn new(
        row: &Rc<ComposerRow>,
        heading: &gtk4::Label,
        delete: &gtk4::Button,
        notice: &gtk4::Label,
        older: &gtk4::Button,
        model: &gtk4::ComboBoxText,
        panel: &gtk4::Box,
    ) -> Self {
        Self {
            row: Rc::downgrade(row),
            heading: heading.clone(),
            delete: delete.clone(),
            notice: notice.clone(),
            older: older.clone(),
            model: model.clone(),
            panel: panel.clone(),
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
}
