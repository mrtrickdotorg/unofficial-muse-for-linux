//! The held state the shell reads through the `pages` seam.
//!
//! The GTK page builders that used to live here are deleted with the renderer
//! (see `docs/gtk-retirement.md`). What remains is GTK-free state only: the
//! surfaces' stores re-exported here so the command layer keeps one import
//! path, plus the stores this module has always owned.

pub(crate) use crate::account_state::*;
pub(crate) use crate::surface_state::*;

thread_local! {
    /// What Quick Chat has handed to the app's send path, bounded so a long
    /// session cannot grow it. The widget test read this to prove one press is
    /// one message; the headless surface keeps the store for the same proof.
    pub(crate) static QUICK_SENDS: std::cell::RefCell<Vec<String>> =
        const { std::cell::RefCell::new(Vec::new()) };
}

thread_local! {
    pub(crate) static ACTIVITY_STORE: std::cell::RefCell<HeldActivity> =
        std::cell::RefCell::new(HeldActivity::default());
}

thread_local! {
    pub(crate) static CONNECTOR_STORE: std::cell::RefCell<HeldConnectors> =
        std::cell::RefCell::new(HeldConnectors::default());
    pub(crate) static CONNECTOR_DETAIL: std::cell::RefCell<HeldConnectorDetail> =
        std::cell::RefCell::new(HeldConnectorDetail::default());
    /// The connector whose Disconnect press is armed. Its own arm, so no
    /// other control's press can confirm or cancel it.
    pub(crate) static CONNECTOR_DISCONNECT_ARMED: std::cell::RefCell<Option<String>> =
        const { std::cell::RefCell::new(None) };
    /// The custom connector whose Delete press is armed: its own arm, so a
    /// connector disconnect press never spends it and vice versa.
    pub(crate) static CUSTOM_DELETE_ARMED: std::cell::RefCell<Option<String>> =
        const { std::cell::RefCell::new(None) };
    pub(crate) static CONNECTOR_WRITES: std::cell::RefCell<Vec<ConnectorWrite>> =
        const { std::cell::RefCell::new(Vec::new()) };
}

thread_local! {
    pub(crate) static FEED_SEARCH_STORE: std::cell::RefCell<HeldFeedSearch> =
        std::cell::RefCell::new(HeldFeedSearch::default());
}

impl HeldSignin {
    /// The page's own starting state: what the app detects and where it would
    /// save, so the shell opens on the same defaults the old form did.
    pub(crate) fn opening() -> Self {
        Self {
            python: super::session::detect_python()
                .map(|path| path.display().to_string())
                .unwrap_or_default(),
            folder: super::session::account_dir()
                .map(|path| path.display().to_string())
                .unwrap_or_default(),
            consent: false,
            status: String::new(),
            error: String::new(),
            browser_open: false,
            title: SIGNIN_TITLE.to_owned(),
            hint: SIGNIN_HINT.to_owned(),
            consent_sentence: SIGNIN_CONSENT.to_owned(),
            connect_label: SIGNIN_CONNECT.to_owned(),
            browser_label: SIGNIN_BROWSER.to_owned(),
            cancel_label: SIGNIN_CANCEL.to_owned(),
            choose_label: SIGNIN_CHOOSE.to_owned(),
        }
    }
}
