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
    panel_name: gtk4::Label,
    panel_status: gtk4::Label,
    panel_identity_name: gtk4::Label,
    panel_identity_vm: gtk4::Label,
    panel_approvals: gtk4::ListBox,
    panel_approvals_empty: gtk4::Label,
    panel_decisions: gtk4::ListBox,
    panel_decisions_empty: gtk4::Label,
    panel_policy: gtk4::ListBox,
    panel_policy_empty: gtk4::Label,
    scrolled: gtk4::ScrolledWindow,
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
    pub panel_name: &'a gtk4::Label,
    pub panel_status: &'a gtk4::Label,
    pub panel_identity_name: &'a gtk4::Label,
    pub panel_identity_vm: &'a gtk4::Label,
    pub panel_decisions_empty: &'a gtk4::Label,
    pub panel_policy_empty: &'a gtk4::Label,
    pub panel_policy: &'a gtk4::ListBox,
    pub panel_decisions: &'a gtk4::ListBox,
    pub panel_approvals_empty: &'a gtk4::Label,
    pub panel_approvals: &'a gtk4::ListBox,
    pub scrolled: &'a gtk4::ScrolledWindow,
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
            panel_name: parts.panel_name.clone(),
            panel_status: parts.panel_status.clone(),
            panel_identity_name: parts.panel_identity_name.clone(),
            panel_identity_vm: parts.panel_identity_vm.clone(),
            panel_decisions_empty: parts.panel_decisions_empty.clone(),
            panel_policy_empty: parts.panel_policy_empty.clone(),
            scrolled: parts.scrolled.clone(),
            panel_policy: parts.panel_policy.clone(),
            panel_decisions: parts.panel_decisions.clone(),
            panel_approvals_empty: parts.panel_approvals_empty.clone(),
            panel_approvals: parts.panel_approvals.clone(),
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

    fn paste_picture(&self, on_image: std::rc::Rc<dyn Fn(Option<(Vec<u8>, i32, i32)>)>) -> bool {
        let Some(row) = self.row.upgrade() else {
            return false;
        };
        let clipboard = row.input.clipboard();
        if !clipboard
            .formats()
            .contains_type(gtk4::gdk::Texture::static_type())
        {
            return false;
        }
        gtk4::glib::spawn_future_local(async move {
            match clipboard.read_texture_future().await {
                Ok(Some(texture)) => {
                    let bytes = texture.save_to_png_bytes().to_vec();
                    on_image(Some((bytes, texture.width(), texture.height())));
                }
                _ => on_image(None),
            }
        });
        true
    }

    fn paint_chips(
        &self,
        images: &[crate::composer::StagedImage],
        on_remove: &crate::app::RemoveCallback,
    ) {
        if let Some(row) = self.row.upgrade() {
            row.paint_chips(images, on_remove);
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

    fn panel_name(&self, text: &str) {
        self.panel_name.set_text(text);
    }

    fn panel_status(&self, text: &str, connected: bool) {
        self.panel_status.set_text(text);
        if connected {
            self.panel_status.add_css_class("muse-connected");
        } else {
            self.panel_status.remove_css_class("muse-connected");
        }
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
    fn render_approvals(
        &self,
        list: &muse_account::PendingApprovals,
        decide: &std::rc::Rc<dyn Fn(String, muse_account::Decision)>,
    ) {
        while let Some(child) = self.panel_approvals.first_child() {
            self.panel_approvals.remove(&child);
        }
        self.panel_approvals_empty
            .set_visible(list.pending.is_empty());
        for approval in &list.pending {
            let row = gtk4::ListBoxRow::new();
            row.set_selectable(false);
            let column = gtk4::Box::new(gtk4::Orientation::Vertical, 4);
            let head = gtk4::Label::new(Some(&crate::app::approval_headline(approval)));
            head.set_xalign(0.0);
            head.set_wrap(true);
            head.set_max_width_chars(28);
            column.append(&head);
            if !approval.summary.is_empty() {
                let summary = gtk4::Label::new(Some(&approval.summary));
                summary.set_xalign(0.0);
                summary.set_wrap(true);
                summary.set_lines(3);
                summary.set_max_width_chars(28);
                summary.set_ellipsize(gtk4::pango::EllipsizeMode::End);
                summary.add_css_class("dim-label");
                column.append(&summary);
            }
            for detail in &approval.details {
                let line = gtk4::Label::new(Some(&format!("{}: {}", detail.label, detail.value)));
                line.set_xalign(0.0);
                line.set_wrap(true);
                line.set_max_width_chars(28);
                line.add_css_class("dim-label");
                column.append(&line);
            }
            let buttons = gtk4::Box::new(gtk4::Orientation::Horizontal, 4);
            for decision in muse_account::Decision::all() {
                let press = gtk4::Button::with_label(crate::app::decision_label(decision));
                let decide = decide.clone();
                let approval_id = approval.approval_id.clone();
                press.connect_clicked(move |_| {
                    // The panel has no line for this: a dropped press is
                    // repeatable, and the card stays until a refill says so.
                    decide(approval_id.clone(), decision);
                });
                buttons.append(&press);
            }
            column.append(&buttons);
            row.set_child(Some(&column));
            self.panel_approvals.append(&row);
        }
    }
    fn render_decisions(&self, log: &muse_account::DecisionHistory) {
        while let Some(child) = self.panel_decisions.first_child() {
            self.panel_decisions.remove(&child);
        }
        self.panel_decisions_empty
            .set_visible(log.decisions.is_empty());
        for decided in &log.decisions {
            let row = gtk4::ListBoxRow::new();
            row.set_selectable(false);
            let column = gtk4::Box::new(gtk4::Orientation::Vertical, 4);
            let title = decided
                .display_name
                .as_deref()
                .filter(|text| !text.is_empty())
                .or_else(|| {
                    decided
                        .action_label
                        .as_deref()
                        .filter(|text| !text.is_empty())
                })
                .unwrap_or("(decision)");
            let head = gtk4::Label::new(Some(title));
            head.set_xalign(0.0);
            head.set_wrap(true);
            head.set_max_width_chars(28);
            column.append(&head);
            let verdict = [decided.decision.as_deref(), decided.status.as_deref()]
                .into_iter()
                .flatten()
                .collect::<Vec<_>>()
                .join(" · ");
            if !verdict.is_empty() {
                let line = gtk4::Label::new(Some(&verdict));
                line.set_xalign(0.0);
                line.set_wrap(true);
                line.set_max_width_chars(28);
                line.add_css_class("dim-label");
                column.append(&line);
            }
            if let Some(reason) = decided.decision_reason.as_deref()
                && !reason.is_empty()
            {
                let line = gtk4::Label::new(Some(reason));
                line.set_xalign(0.0);
                line.set_wrap(true);
                line.set_lines(2);
                line.set_max_width_chars(28);
                line.set_ellipsize(gtk4::pango::EllipsizeMode::End);
                line.add_css_class("dim-label");
                column.append(&line);
            }
            row.set_child(Some(&column));
            self.panel_decisions.append(&row);
        }
    }

    fn empty_texts(&self, approvals: &str, decisions: &str, policy: &str) {
        self.panel_approvals_empty.set_text(approvals);
        self.panel_decisions_empty.set_text(decisions);
        self.panel_policy_empty.set_text(policy);
    }
    fn render_policy(
        &self,
        policy: &muse_account::PolicySettings,
        flip: &std::rc::Rc<dyn Fn(String, String)>,
        reset: &std::rc::Rc<dyn Fn(String)>,
    ) {
        while let Some(child) = self.panel_policy.first_child() {
            self.panel_policy.remove(&child);
        }
        let actionable = policy
            .entries
            .iter()
            .filter(|entry| crate::app::Chat::policy_flip(&entry.label, &entry.value).is_some())
            .count()
            + policy.connectors.len();
        self.panel_policy_empty.set_visible(actionable == 0);
        for entry in &policy.entries {
            let row = gtk4::ListBoxRow::new();
            row.set_selectable(false);
            let column = gtk4::Box::new(gtk4::Orientation::Vertical, 4);
            let head = gtk4::Label::new(Some(&format!("{}: {}", entry.label, entry.value)));
            head.set_xalign(0.0);
            head.set_wrap(true);
            head.set_max_width_chars(28);
            column.append(&head);
            if let Some(next_flip) = crate::app::Chat::policy_flip(&entry.label, &entry.value) {
                let flip_next = next_flip.next.clone();
                let press = gtk4::Button::with_label(&format!("Set to {flip_next}"));
                let flip = flip.clone();
                let (label, value) = (entry.label.clone(), flip_next.clone());
                press.connect_clicked(move |_| {
                    // The page's own flip press builds the same call from the
                    // same table; a refusal there is shown, and here the panel
                    // has no notice line to put it in.
                    flip(label.clone(), value.clone());
                });
                column.append(&press);
            }
            row.set_child(Some(&column));
            self.panel_policy.append(&row);
        }
        for connector in &policy.connectors {
            let row = gtk4::ListBoxRow::new();
            row.set_selectable(false);
            let column = gtk4::Box::new(gtk4::Orientation::Vertical, 4);
            let head = gtk4::Label::new(Some(connector));
            head.set_xalign(0.0);
            head.set_wrap(true);
            head.set_max_width_chars(28);
            column.append(&head);
            let press = gtk4::Button::with_label("Reset");
            press.add_css_class("muse-danger");
            let reset = reset.clone();
            let name = connector.clone();
            // Clones are handles to the same row: `armed`
            // rides into the closure while `arm` takes the signal.
            let arm = press.clone();
            let armed = arm.clone();
            arm.connect_clicked(move |_| {
                if armed.label().as_deref() != Some("Confirm reset") {
                    armed.set_label("Confirm reset");
                    return;
                }
                armed.set_label("Reset");
                // The panel has no notice line: a refusal here is silence,
                // and the re-read that follows a landed reset is the proof.
                reset(name.clone());
            });
            column.append(&press);
            row.set_child(Some(&column));
            self.panel_policy.append(&row);
        }
    }

    fn policy_empty(&self, text: &str) {
        self.panel_policy_empty.set_text(text);
    }

    fn mic_label(&self, text: &str) {
        if let Some(row) = self.row.upgrade() {
            row.mic.set_label(text);
        }
    }

    fn at_bottom(&self) -> bool {
        let adjustment = self.scrolled.vadjustment();
        adjustment.value() + adjustment.page_size() >= adjustment.upper() - 2.0
    }

    fn defer_scroll_to_bottom(&self) {
        let weak = self.scrolled.downgrade();
        gtk4::glib::idle_add_local_once(move || {
            if let Some(scrolled) = weak.upgrade() {
                let adjustment = scrolled.vadjustment();
                adjustment.set_value(
                    (adjustment.upper() - adjustment.page_size()).max(adjustment.lower()),
                );
            }
        });
    }

    fn scroll_anchor(&self) -> f64 {
        self.scrolled.vadjustment().upper()
    }

    fn restore_scroll_anchor(&self, anchor: f64) {
        let adjustment = self.scrolled.vadjustment();
        let grown = adjustment.upper() - anchor;
        if grown > 0.0 {
            adjustment.set_value(adjustment.value() + grown);
        }
    }
}
