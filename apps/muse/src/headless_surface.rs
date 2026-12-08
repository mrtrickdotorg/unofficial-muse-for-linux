//! The headless implementation of [`ChatSurface`](crate::chat_surface::ChatSurface).
//!
//! This is the retirement's end state: the same chat logic, with nothing to
//! paint. Every seam is either a no-op or a boolean the logic can read, and
//! everything a page needs already travels through the session caches
//! (`chat_cache`, `composer_cache`, `publish_composer`), which the logic writes
//! independently of any surface.

use crate::chat_surface::ChatSurface;
use crate::composer::{Composer, ReplyQuote};

#[allow(dead_code)] // Driven by tests until the renderer retires.
pub(crate) struct HeadlessSurface;

#[allow(dead_code)] // Constructed by Chat::headless, which tests drive today.
impl HeadlessSurface {
    /// The surface with nothing to paint: the same chat logic, no widgets and
    /// no GTK on the way.
    pub(crate) fn new() -> Self {
        Self
    }
}

impl ChatSurface for HeadlessSurface {
    fn refresh_composer(&self, _composer: &Composer) {}

    fn set_input_text(&self, _text: &str) {}

    fn paste_picture(&self, _on_image: std::rc::Rc<dyn Fn(Option<(Vec<u8>, i32, i32)>)>) -> bool {
        false
    }

    fn paint_chips(
        &self,
        _images: &[crate::composer::StagedImage],
        _on_remove: &crate::app::RemoveCallback,
    ) {
    }

    fn input_text(&self) -> String {
        String::new()
    }

    fn paint_reply(&self, _reply: Option<&ReplyQuote>) {}

    fn heading_text(&self, _text: &str) {}

    fn delete_label(&self, _text: &str) {}

    fn notice(&self, _text: &str, _visible: bool) {}

    fn panel_name(&self, _text: &str) {}

    fn panel_status(&self, _text: &str, _connected: bool) {}

    fn older_label(&self, _text: &str, _sensitive: bool) {}

    fn model_reset(&self) {}

    fn model_add(&self, _id: &str) {}

    fn model_select(&self, _id: Option<&str>) {}

    fn on_model_changed(&self, _picked: std::rc::Rc<dyn Fn(String)>) {}

    fn panel_shown(&self) -> bool {
        // The panel's own cache carries its state to a page; nothing folds
        // without widgets, so it reads as open rather than lying about a
        // transition the reader could never make.
        true
    }

    fn show_panel(&self, _shown: bool) {}

    fn render_rows(
        &self,
        _rows: &[crate::chat::TranscriptRow],
        _on_option: &std::rc::Rc<dyn Fn(String)>,
        _on_react: &std::rc::Rc<dyn Fn(String, String)>,
        _on_reply: &std::rc::Rc<dyn Fn(String, String)>,
        _previews: &std::collections::HashMap<
            String,
            (muse_account::LinkPreview, Option<std::path::PathBuf>),
        >,
    ) {
    }

    fn rewrite_newest(&self, _text: &str) -> bool {
        // No rows to rewrite: the next `chat_cache` carries the whole log.
        false
    }

    fn pending(&self, _showing: bool) {}

    fn focus_transcript(&self) -> bool {
        false
    }

    fn focus_input(&self) -> bool {
        false
    }

    fn render_panel(&self, _snapshot: &muse_account::TasksSnapshot) {}

    fn render_identity(&self, _identity: Option<&muse_account::AccountIdentity>) {}

    fn render_approvals(
        &self,
        _list: &muse_account::PendingApprovals,
        _decide: &std::rc::Rc<dyn Fn(String, muse_account::Decision)>,
    ) {
    }

    fn render_decisions(&self, _log: &muse_account::DecisionHistory) {}

    fn empty_texts(&self, _approvals: &str, _decisions: &str, _policy: &str) {}

    fn render_policy(
        &self,
        _policy: &muse_account::PolicySettings,
        _flip: &std::rc::Rc<dyn Fn(String, String)>,
        _reset: &std::rc::Rc<dyn Fn(String)>,
    ) {
    }

    fn policy_empty(&self, _text: &str) {}

    fn mic_label(&self, _text: &str) {}

    fn at_bottom(&self) -> bool {
        // A page that follows the newest turn: the React transcript scrolls
        // itself, and the logic's "should I follow" answer is yes.
        true
    }

    fn defer_scroll_to_bottom(&self) {}

    fn scroll_anchor(&self) -> f64 {
        // Nothing scrolls: the anchor is the zero the restore pays nothing for.
        0.0
    }

    fn restore_scroll_anchor(&self, _anchor: f64) {}
}
