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
}

impl GtkSurface {
    pub(crate) fn new(
        row: &Rc<ComposerRow>,
        heading: &gtk4::Label,
        delete: &gtk4::Button,
        notice: &gtk4::Label,
        older: &gtk4::Button,
    ) -> Self {
        Self {
            row: Rc::downgrade(row),
            heading: heading.clone(),
            delete: delete.clone(),
            notice: notice.clone(),
            older: older.clone(),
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
}
