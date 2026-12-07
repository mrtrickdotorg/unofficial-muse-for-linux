//! The one indirection between the chat state and whatever paints it.
//!
//! `Chat`'s logic is the app's primary path, and it used to reach into the
//! window's widgets directly. Each of those reaches becomes a method here:
//! today the GTK surface paints the widgets it was built with, and the
//! headless surface (the retirement's end state) writes the same state into the
//! caches the React page reads. Adding a seam here is how a widget dependency
//! leaves the logic, one call at a time.

use crate::composer::{Composer, ReplyQuote};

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
    /// The conversation's heading.
    fn heading_text(&self, text: &str);
    /// The delete turn's own label.
    fn delete_label(&self, text: &str);
    /// The one-line notice under the transcript.
    fn notice(&self, text: &str, visible: bool);
    /// The older-history button: its label and whether it takes a press.
    fn older_label(&self, text: &str, sensitive: bool);
    /// Empty the model picker before it is refilled.
    fn model_reset(&self);
    /// Add one model id to the picker, in the account's order.
    fn model_add(&self, id: &str);
    /// Select a model in the picker.
    fn model_select(&self, id: Option<&str>);
    /// Take one press of the picker: the id it now shows.
    fn on_model_changed(&self, picked: std::rc::Rc<dyn Fn(String)>);
    /// Whether the profile panel is standing open.
    fn panel_shown(&self) -> bool;
    /// Open or fold the profile panel.
    fn show_panel(&self, shown: bool);
}
