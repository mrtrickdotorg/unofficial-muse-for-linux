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
    panel_schedules: gtk4::ListBox,
    panel_sched_head: gtk4::Label,
    panel_today: gtk4::ListBox,
    panel_identity_name: gtk4::Label,
    panel_identity_vm: gtk4::Label,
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
    pub panel_schedules: &'a gtk4::ListBox,
    pub panel_sched_head: &'a gtk4::Label,
    pub panel_today: &'a gtk4::ListBox,
    pub panel_identity_name: &'a gtk4::Label,
    pub panel_identity_vm: &'a gtk4::Label,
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
            panel_schedules: parts.panel_schedules.clone(),
            panel_sched_head: parts.panel_sched_head.clone(),
            panel_today: parts.panel_today.clone(),
            panel_identity_name: parts.panel_identity_name.clone(),
            panel_identity_vm: parts.panel_identity_vm.clone(),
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

    fn render_panel(&self, snapshot: &muse_account::TasksSnapshot) {
        while let Some(child) = self.panel_schedules.first_child() {
            self.panel_schedules.remove(&child);
        }
        let count = snapshot.schedules.len();
        self.panel_sched_head.set_text(&match count {
            1 => "1 scheduled task".to_owned(),
            _ => format!("{count} scheduled tasks"),
        });
        let now = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|span| span.as_secs() as i64)
            .unwrap_or(0);
        for schedule in &snapshot.schedules {
            let line = gtk4::Box::new(gtk4::Orientation::Vertical, 2);
            let title = gtk4::Label::new(Some(&schedule.title));
            title.set_xalign(0.0);
            title.set_wrap(true);
            title.set_max_width_chars(28);
            let next = gtk4::Label::new(Some(&crate::pages::next_run_label(
                schedule.next_run_at_utc,
                now,
            )));
            next.set_xalign(0.0);
            next.add_css_class("dim-label");
            line.append(&title);
            line.append(&next);
            self.panel_schedules
                .append(&crate::app::panel_row("alarm-symbolic", &line));
        }
        while let Some(child) = self.panel_today.first_child() {
            self.panel_today.remove(&child);
        }
        let today = crate::app::local_today();
        let mut section: Option<&str> = None;
        for agent in &snapshot.agents {
            let day = agent
                .created_at
                .as_deref()
                .and_then(|stamp| stamp.split_once('T').map(|(date, _)| date));
            let bucket = crate::app::activity_bucket(day, &today);
            if section != Some(bucket) {
                let head = gtk4::Label::new(Some(bucket));
                head.set_halign(gtk4::Align::Start);
                head.add_css_class("muse-panel-bucket");
                let head_row = gtk4::ListBoxRow::new();
                head_row.set_selectable(false);
                head_row.add_css_class("muse-panel-heading");
                head_row.set_child(Some(&head));
                self.panel_today.append(&head_row);
                section = Some(bucket);
            }
            let line = gtk4::Box::new(gtk4::Orientation::Vertical, 2);
            let prompt = if agent.prompt.is_empty() {
                "(activity)".to_owned()
            } else {
                agent.prompt.clone()
            };
            let what = gtk4::Label::new(Some(&prompt));
            what.set_xalign(0.0);
            what.set_wrap(true);
            what.set_lines(2);
            what.set_max_width_chars(28);
            what.set_ellipsize(gtk4::pango::EllipsizeMode::End);
            line.append(&what);
            if let Some(status) = agent.status.as_deref()
                && !status.is_empty()
            {
                let state = gtk4::Label::new(Some(status));
                state.set_xalign(0.0);
                state.add_css_class("dim-label");
                line.append(&state);
            }
            self.panel_today
                .append(&crate::app::panel_row("system-run-symbolic", &line));
        }
    }

    fn render_identity(&self, identity: Option<&muse_account::AccountIdentity>) {
        match identity {
            Some(id) => {
                self.panel_identity_name
                    .set_text(if id.identity_name.is_empty() {
                        "(unnamed)"
                    } else {
                        &id.identity_name
                    });
                self.panel_identity_vm
                    .set_text(&format!("Device {}", id.vm_id));
            }
            None => {
                self.panel_identity_name
                    .set_text("Link your account first.");
                self.panel_identity_vm.set_text("");
            }
        }
    }
}
