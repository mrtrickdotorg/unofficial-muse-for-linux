//! The one indirection between the chat state and whatever paints it.
//!
//! `Chat`'s logic is the app's primary path, and it used to reach into the
//! composer's widgets directly. Each of those reaches becomes a method here:
//! today the GTK surface paints the row it was built with, and the headless
//! surface (the retirement's end state) writes the same state into the caches
//! the React page reads. Adding a seam here is how a widget dependency leaves
//! the logic, one call at a time.

use std::rc::{Rc, Weak};

use crate::composer::{Composer, ComposerRow, ReplyQuote};

/// What the chat's logic may ask of its surface. No GTK type appears in the
/// trait: a surface that paints and one that only holds state are both
/// implementations of the same words.
pub(crate) trait ChatSurface {
    /// The composer's controls follow the composer's state (send/stop, chips).
    fn refresh_composer(&self, composer: &Composer);
    /// Replace the words in the composer's entry.
    fn set_input_text(&self, text: &str);
    /// The words currently in the composer's entry.
    fn input_text(&self) -> String;
    /// Paint the staged quote above the entry, or clear it.
    fn paint_reply(&self, reply: Option<&ReplyQuote>);
}

/// The GTK surface: the composer row this process built, reached weakly so the
/// surface never keeps the widgets alive on its own.
pub(crate) struct GtkSurface {
    row: Weak<ComposerRow>,
}

impl GtkSurface {
    pub(crate) fn new(row: &Rc<ComposerRow>) -> Self {
        Self {
            row: Rc::downgrade(row),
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
}
