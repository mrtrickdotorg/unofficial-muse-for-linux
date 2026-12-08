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
/// The clipboard's answer: the picture's bytes and size, or None when the
/// read failed. One sink type keeps the trait's signature readable.
pub type ImageSink = std::rc::Rc<dyn Fn(Option<(Vec<u8>, i32, i32)>)>;

pub(crate) trait ChatSurface {
    /// The composer's controls follow the composer's state (send/stop, chips).
    fn refresh_composer(&self, composer: &Composer);
    /// Replace the words in the composer's entry.
    fn set_input_text(&self, text: &str);

    /// Offer the clipboard's picture, one time. Returns whether the press was
    /// claimed: only a clipboard that actually holds a picture is read, and
    /// text is never touched. The answer arrives later on the callback.
    fn paste_picture(&self, on_image: ImageSink) -> bool;

    /// Paint the staged picture chips, and wire each × to its name.
    fn paint_chips(
        &self,
        images: &[crate::composer::StagedImage],
        on_remove: &crate::app::RemoveCallback,
    );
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

    /// The panel's headline: who this panel is about.
    fn panel_name(&self, text: &str);

    /// The panel's one line under the name, tinted when the account is
    /// connected.
    fn panel_status(&self, text: &str, connected: bool);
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
    /// Paint the whole transcript from its rows.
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
    );
    /// Rewrite only the newest row's words, when that is all that changed.
    fn rewrite_newest(&self, text: &str) -> bool;
    /// Show or drop the running-status row.
    fn pending(&self, showing: bool);
    /// Put the keyboard in the transcript, or say it would not take it.
    fn focus_transcript(&self) -> bool;
    /// Put the keyboard in the composer's entry, or say it would not take it.
    fn focus_input(&self) -> bool;
    /// Paint the profile panel's scheduled tasks and today's activity.
    fn render_panel(&self, snapshot: &muse_account::TasksSnapshot);
    /// Paint the profile panel's identity block.
    fn render_identity(&self, identity: Option<&muse_account::AccountIdentity>);
    /// Paint the pending approvals, one card per request.
    fn render_approvals(
        &self,
        list: &muse_account::PendingApprovals,
        decide: &std::rc::Rc<dyn Fn(String, muse_account::Decision)>,
    );
    /// Paint the decided past.
    fn render_decisions(&self, log: &muse_account::DecisionHistory);
    /// The empty lists' own words: approvals, decisions, policy.
    fn empty_texts(&self, approvals: &str, decisions: &str, policy: &str);
    /// Paint the durable policy, one row per entry, with the flips and resets
    /// the panel offers.
    fn render_policy(
        &self,
        policy: &muse_account::PolicySettings,
        flip: &std::rc::Rc<dyn Fn(String, String)>,
        reset: &std::rc::Rc<dyn Fn(String)>,
    );
    /// The policy list's own words when it is empty.
    fn policy_empty(&self, text: &str);
    /// The mic pill's own glyph: recording or idle.
    fn mic_label(&self, text: &str);
    /// Whether the transcript shows its newest row.
    fn at_bottom(&self) -> bool;
    /// Move the transcript to the newest row once the layout has caught up
    /// with the rows just painted.
    fn defer_scroll_to_bottom(&self);
    /// The transcript's scroll upper bound, so rows arriving above the
    /// viewport can be paid for without moving the reader's place.
    fn scroll_anchor(&self) -> f64;
    /// Put the transcript back at `anchor`, shifted by however much grew above
    /// it since the anchor was taken.
    fn restore_scroll_anchor(&self, anchor: f64);
}
