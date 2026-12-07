//! The Settings page's held state, GTK-free.
//!
//! The payload the React page opens with, the words its presses answer with and
//! the caches the app fills as its own reads land all live here, apart from the
//! widget code that paints them. Nothing in this module touches a GTK type, so
//! the settings surface outlives the retired renderer: the shell window reads
//! exactly the functions the native page called.
//!
//! `pages` re-exports these names, so a caller that still spells
//! `crate::pages::HeldSettings` keeps working while the renderer is deleted.

use crate::pages::SETTINGS_PANE_NO_ROUTE;

pub(crate) const UPDATE_CHECK_LABEL: &str = "Check for updates";
pub(crate) const UPDATE_DOWNLOAD_LABEL: &str = "Download update";
pub(crate) const UPDATE_RESTART_LABEL: &str = "Restart to update";

/// One policy row on the settings page: the service's own label and value,
/// plus the flip the chat panel offers for it. The page is read-only, so the
/// flip is named and never offered -- the words travel as data.
#[derive(Clone, Debug, Default, PartialEq, serde::Serialize)]
pub(crate) struct PolicyRowView {
    pub label: String,
    pub value: String,
    pub flip: Option<String>,
}

/// The policy projection the settings page carries: what the chat panel last
/// read, with the connector names whose grants can be reset there.
#[derive(Clone, Debug, Default, PartialEq, serde::Serialize)]
pub(crate) struct PolicyView {
    pub loaded: bool,
    pub rows: Vec<PolicyRowView>,
    pub connectors: Vec<String>,
    pub withheld: u64,
    pub note: Option<String>,
}

/// The saved account link as the settings page shows it. Paths only: the
/// session jar's contents never reach a page.
#[derive(Clone, Debug, Default, serde::Serialize)]
pub(crate) struct LinkView {
    pub linked: bool,
    pub interpreter: String,
    pub session_folder: String,
}

/// The updater's last state as the settings page shows it. The controls that
/// write carry the native card's own labels, so the page offers the press the
/// window offers, word for word.
#[derive(Clone, Debug, Default, PartialEq, serde::Serialize)]
pub(crate) struct UpdatesView {
    pub appimage: bool,
    pub status: String,
    pub busy: bool,
    /// Whether a verified download is waiting: the action becomes Restart.
    pub staged: bool,
    pub check_label: String,
    pub action_label: Option<String>,
}

/// The Settings page as the web view opens it: three things the page cannot
/// read on its own, each already held by the native side.
#[derive(Clone, Debug, Default, serde::Serialize)]
pub(crate) struct HeldSettings {
    pub link: LinkView,
    pub updates: UpdatesView,
    pub policy: PolicyView,
    /// The voice picker's held inventory: read-only, so the page names voices
    /// without ever selecting one.
    pub voices: HeldVoices,
    /// The sentence the four route-less panes print, so both surfaces say the
    /// service's reason in the same words
    pub pane_note: String,
    /// The Freebuff card's explanation, worded once in `freebuff::CARD_NOTE`:
    /// the native card and the shell print the same string.
    pub freebuff_note: String,
    /// The two small handoffs' words and address, worded once in
    /// `handoffs`: Settings prints the same strings the command answers with.
    pub extension_title: String,
    pub extension_note: String,
    pub extension_url: String,
    pub invite_note: String,
}

thread_local! {
    static SETTINGS_UPDATES: std::cell::RefCell<UpdatesView> =
        std::cell::RefCell::new(UpdatesView::default());
    static SETTINGS_POLICY: std::cell::RefCell<PolicyView> =
        std::cell::RefCell::new(PolicyView::default());
    /// The updater's state where the app keeps it. The Settings page reads this
    /// projection when it exists, so a page opened in the shell window -- which
    /// has no native card to paint -- still offers the check, the download and
    /// the restart instead of an empty section.
    static UPDATES_SOURCE: std::cell::RefCell<
        Option<std::rc::Rc<std::cell::RefCell<crate::update::UpdateCheck>>>,
    > = const { std::cell::RefCell::new(None) };
}

/// Hold the updater's state for the Settings page to read. Called where the app
/// builds its panel, once per process, so both window paths answer from the
/// same state the update presses change.
pub(crate) fn hold_updates(source: std::rc::Rc<std::cell::RefCell<crate::update::UpdateCheck>>) {
    UPDATES_SOURCE.with(|slot| *slot.borrow_mut() = Some(source));
}

/// The settings surface as the web view opens it: the link this clone saved,
/// the updater's last answer, and the policy the chat panel last read. The
/// link is read now (it is one small file); the other two come from their own
/// paints, so the page never claims a read the app has not made.
pub(crate) fn settings_snapshot() -> HeldSettings {
    let link = match crate::session::load_saved_link() {
        Some(link) => LinkView {
            linked: true,
            interpreter: link.python.display().to_string(),
            session_folder: link.config_dir.display().to_string(),
        },
        None => LinkView::default(),
    };
    // The live updater state when the app has one: a page that opens before
    // any paint -- the shell window's Settings -- offers the presses the app
    // can actually take. The last paint is the fallback for a clone that never
    // built a panel.
    let updates = UPDATES_SOURCE
        .with(|slot| {
            slot.borrow().as_ref().map(|source| {
                updates_view_from(&source.borrow(), crate::update::running_as_appimage())
            })
        })
        .unwrap_or_else(|| SETTINGS_UPDATES.with(|store| store.borrow().clone()));
    HeldSettings {
        link,
        updates,
        policy: SETTINGS_POLICY.with(|store| store.borrow().clone()),
        voices: voices_snapshot(),
        pane_note: SETTINGS_PANE_NO_ROUTE.to_owned(),
        freebuff_note: crate::freebuff::CARD_NOTE.to_owned(),
        extension_title: crate::handoffs::EXTENSION_TITLE.to_owned(),
        extension_note: crate::handoffs::EXTENSION_NOTE.to_owned(),
        extension_url: crate::handoffs::EXTENSION_URL.to_owned(),
        invite_note: crate::handoffs::INVITE_NOTE.to_owned(),
    }
}

/// Hold the updater's state beside the panel that paints it, so the page and
/// the native section read the same answer. Say whether it changed: a repaint
/// that carries the same answer, such as a visit to Settings, must not nudge a
/// page that already shows it.
pub(crate) fn settings_updates_cache(view: UpdatesView) -> bool {
    SETTINGS_UPDATES.with(|store| {
        let mut store = store.borrow_mut();
        if *store == view {
            return false;
        }
        *store = view;
        true
    })
}

/// Hold the policy the chat panel just painted. `flip` is the panel's own
/// table of accepted flips, so the page names exactly what a press there
/// would offer.
pub(crate) fn held_policy_from(
    policy: &muse_account::PolicySettings,
    flip: impl Fn(&str, &str) -> Option<String>,
) -> PolicyView {
    PolicyView {
        loaded: true,
        rows: policy
            .entries
            .iter()
            .map(|entry| PolicyRowView {
                label: entry.label.clone(),
                value: entry.value.clone(),
                flip: flip(&entry.label, &entry.value),
            })
            .collect(),
        connectors: policy.connectors.clone(),
        withheld: policy.withheld,
        note: None,
    }
}

/// Hold a policy projection, including the link-first and failed states the
/// panel paints instead of a read.
/// Replace the projection and say whether it changed: a repaint that paints
/// the same policy again must not nudge a page that already shows it.
pub(crate) fn settings_policy_cache(view: PolicyView) -> bool {
    SETTINGS_POLICY.with(|store| {
        let mut store = store.borrow_mut();
        if *store == view {
            return false;
        }
        *store = view;
        true
    })
}

pub(crate) fn updates_view_from(state: &crate::update::UpdateCheck, appimage: bool) -> UpdatesView {
    UpdatesView {
        appimage,
        status: state.status.clone(),
        busy: state.busy,
        staged: state.staged.is_some(),
        check_label: UPDATE_CHECK_LABEL.to_owned(),
        action_label: updates_action_label(state),
    }
}

/// The action's label, shared by the panel's button and the page's card: the
/// native rule, Restart once something is staged, Download once something is
/// offered, nothing before either.
pub(crate) fn updates_action_label(state: &crate::update::UpdateCheck) -> Option<String> {
    if state.staged.is_some() {
        Some(UPDATE_RESTART_LABEL.to_owned())
    } else if state.info.is_some() {
        Some(UPDATE_DOWNLOAD_LABEL.to_owned())
    } else {
        None
    }
}

/// One voice row on the Settings page: the service's own fields, so the picker
/// cannot describe a voice the service did not name.
#[derive(Clone, Debug, Default, PartialEq, Eq, serde::Serialize)]
pub(crate) struct VoiceRow {
    pub id: String,
    pub name: String,
    pub description: String,
    pub gender: String,
    pub accent: String,
    pub tone: String,
}

/// The active voice as the Settings page shows it.
#[derive(Clone, Debug, Default, PartialEq, Eq, serde::Serialize)]
pub(crate) struct VoiceCurrentView {
    pub voice_id: String,
    pub voice_name: String,
    pub sample_line: String,
    pub source: String,
}

/// The voice picker as the web view opens it. `loaded` is the difference
/// between an account that offers no voices and a page that has not read the
/// inventory yet, which empty rows alone cannot make.
#[derive(Clone, Debug, Default, serde::Serialize)]
pub(crate) struct HeldVoices {
    pub loaded: bool,
    pub voices: Vec<VoiceRow>,
    pub suggested: Vec<VoiceRow>,
    pub current: Option<VoiceCurrentView>,
    /// The last read's failure, kept beside whatever rows are held.
    pub note: Option<String>,
    /// Whether a visit already asked for the read, so a page that reopens
    /// before it lands does not ask twice.
    #[serde(skip)]
    pub requested: bool,
}

thread_local! {
    static VOICE_STORE: std::cell::RefCell<HeldVoices> =
        std::cell::RefCell::new(HeldVoices::default());
}

/// The held voice inventory. Empty rows and `loaded: false` mean the page has
/// not read the service yet, never that the account offers no voices.
pub(crate) fn voices_snapshot() -> HeldVoices {
    VOICE_STORE.with(|store| store.borrow().clone())
}

/// Replace the held inventory with one read, keeping the current voice when the
/// answer did not carry one: the picker would otherwise say the account has no
/// active voice after a read that simply did not name it.
pub(crate) fn voices_cache(held: HeldVoices) {
    VOICE_STORE.with(|store| {
        let mut current = store.borrow_mut();
        let previous = current.current.take();
        *current = held;
        if current.current.is_none() {
            current.current = previous;
        }
    });
}

/// The service's inventory in the picker's own rows, read-only.
pub(crate) fn held_voices_from(snapshot: &muse_account::VoicesSnapshot) -> HeldVoices {
    HeldVoices {
        loaded: true,
        requested: false,
        voices: snapshot
            .voices
            .iter()
            .map(|voice| VoiceRow {
                id: voice.id.clone(),
                name: voice.name.clone(),
                description: voice.description.clone(),
                gender: voice.gender.clone(),
                accent: voice.accent.clone(),
                tone: voice.tone.clone(),
            })
            .collect(),
        suggested: snapshot
            .suggested
            .iter()
            .map(|voice| VoiceRow {
                id: voice.id.clone(),
                name: voice.name.clone(),
                ..VoiceRow::default()
            })
            .collect(),
        current: snapshot.current.as_ref().map(|voice| VoiceCurrentView {
            voice_id: voice.voice_id.clone(),
            voice_name: voice.voice_name.clone(),
            sample_line: voice.sample_line.clone(),
            source: voice.source.clone(),
        }),
        note: None,
    }
}

/// One sentence for the voice section: the active voice, how many the service
/// lists, and which it suggests. A refusal is the app's own sentence, never an
/// empty inventory.
pub(crate) fn voices_sentence(held: &HeldVoices) -> String {
    if let Some(note) = &held.note {
        return note.clone();
    }
    if !held.loaded {
        return "The app has not read the voice inventory yet.".to_owned();
    }
    let mut line = match &held.current {
        Some(current) => format!(
            "Active voice: {} ({}, {}).",
            current.voice_name, current.voice_id, current.source
        ),
        None => "The service named no active voice.".to_owned(),
    };
    line.push_str(&format!(" {} voice(s) available.", held.voices.len()));
    if !held.suggested.is_empty() {
        let names = held
            .suggested
            .iter()
            .map(|voice| voice.name.as_str())
            .collect::<Vec<_>>()
            .join(", ");
        line.push_str(&format!(" Suggested: {names}."));
    }
    line
}

/// Note that a visit asked for the read. The flag is not part of the page's
/// JSON: it only keeps a second visit from asking twice.
pub(crate) fn voices_requested() {
    VOICE_STORE.with(|store| store.borrow_mut().requested = true);
}
