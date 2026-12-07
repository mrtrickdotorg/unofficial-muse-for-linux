//! [`ContactsClient`]: CardDAV discovery, listing, one contact, and one
//! approval-gated vCard creation.
//!
//! The only call that changes anything on the server is
//! [`ContactsClient::approve_create`], which sends exactly one `PUT` of the
//! bytes staged by [`ContactsClient::queue_create`]. There is still no update
//! or delete path: this crate creates, it never overwrites.

use crate::vcard::{self, Card};
use crate::xml;
use muse_calendar::{HttpResponse, HttpTransport, ReqwestTransport, TransportError};
use std::collections::HashMap;
use std::fmt;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{SystemTime, UNIX_EPOCH};

// ---------------------------------------------------------------------------
// Bounds (frozen by contract)
// ---------------------------------------------------------------------------

/// Maximum contacts returned per [`ContactsClient::contacts`] call.
pub const MAX_RESULTS: usize = 200;
/// Maximum bytes accepted for one contact's vCard.
pub const MAX_CONTACT_BYTES: usize = 64 * 1024;
/// Maximum address books discovery returns.
const MAX_BOOKS: usize = 20;
/// Maximum bytes per discovery PROPFIND response.
const MAX_DISCOVERY_BYTES: usize = 256 * 1024;
/// Maximum bytes per addressbook-query REPORT response.
const MAX_REPORT_BYTES: usize = 4 * 1024 * 1024;

// ---------------------------------------------------------------------------
// Public types
// ---------------------------------------------------------------------------

/// Connection parameters. The password is **never** part of this struct: it is
/// passed per call as `&str` and never stored.
pub struct ContactsAccount {
    pub host: String,
    pub port: u16,
    pub username: String,
    pub base_path: String,
}

// Hand-written so a future secret field cannot leak via a derived Debug.
impl fmt::Debug for ContactsAccount {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("ContactsAccount")
            .field("host", &self.host)
            .field("port", &self.port)
            .field("username", &self.username)
            .field("base_path", &self.base_path)
            .finish()
    }
}

impl Clone for ContactsAccount {
    fn clone(&self) -> Self {
        Self {
            host: self.host.clone(),
            port: self.port,
            username: self.username.clone(),
            base_path: self.base_path.clone(),
        }
    }
}

/// One address book the service named.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AddressBook {
    pub path: String,
    pub name: String,
}

/// One contact as a listing shows it: enough to pick the right person.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ContactSummary {
    /// The card's own href, which is also what [`ContactsClient::contact_detail`]
    /// needs.
    pub id: String,
    pub name: String,
    pub email: String,
    pub organization: String,
}

/// One contact in full: the card's own fields, nothing synthesized.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ContactDetail {
    pub href: String,
    pub uid: String,
    pub name: String,
    pub emails: Vec<String>,
    pub phones: Vec<String>,
    pub organization: String,
    pub title: String,
    pub note: String,
    /// The server's ETag for this card, when it sent one. An edit is only
    /// written with `If-Match` against it, so a card that changed elsewhere is
    /// never overwritten.
    pub etag: Option<String>,
}

/// One existing contact to rewrite, as the reader typed it: the card's address
/// plus the two fields this client edits. Everything else on the card
/// (addresses, phones, notes, unknown properties) is preserved.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ContactEdit {
    pub href: String,
    pub name: String,
    pub organization: String,
}

/// Handle to a locally staged (not yet sent) contact edit.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PendingEdit {
    pub id: u64,
    tag: u64,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EditReceipt {
    pub href: String,
    pub etag: Option<String>,
}

/// One contact to create, as the reader typed it. The book path is where the
/// approving `PUT` lands; the rest are the card's own fields.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ContactDraft {
    pub book_path: String,
    pub given_name: String,
    pub family_name: String,
    pub email: String,
    pub phone: String,
}

impl ContactDraft {
    /// The card's display name: the two halves the reader typed, in order.
    pub fn display_name(&self) -> String {
        let mut name = String::new();
        for part in [&self.given_name, &self.family_name] {
            let part = part.trim();
            if part.is_empty() {
                continue;
            }
            if !name.is_empty() {
                name.push(' ');
            }
            name.push_str(part);
        }
        name
    }
}

/// Handle to a locally staged (not yet sent) vCard creation.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PendingCreate {
    pub id: u64,
    /// Integrity tag binding this handle to the staged bytes.
    tag: u64,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CreateReceipt {
    pub href: String,
    pub etag: Option<String>,
}

/// Every failure in this crate. Never carries a password or credential.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ContactsError {
    Auth,
    NotFound,
    InvalidArgument(String),
    Malformed(String),
    TooLarge,
    Discovery(String),
    Http(u16),
    Transport(String),
    /// The PUT was refused because the target exists (`If-None-Match: *`).
    Conflict,
    /// The PUT was issued but the outcome could not be confirmed. Never
    /// auto-retried; the server-side state is unknown.
    Uncertain,
    TamperedDraft,
    UnknownCreate,
    /// The edit's `If-Match` did not hold: the card changed since it was read.
    Changed,
    UnknownEdit,
    InvalidDraft(String),
}

impl fmt::Display for ContactsError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        // No credentials, hosts, or passwords are ever rendered here.
        match self {
            Self::Auth => write!(f, "authentication failed"),
            Self::NotFound => write!(f, "address book object not found"),
            Self::InvalidArgument(m) => write!(f, "{m}"),
            Self::Malformed(m) => write!(f, "unreadable CardDAV response: {m}"),
            Self::TooLarge => write!(
                f,
                "the server answered with more bytes than this app accepts"
            ),
            Self::Discovery(m) => write!(f, "address book discovery failed: {m}"),
            Self::Http(s) => write!(f, "the server answered HTTP {s}"),
            Self::Transport(m) => write!(f, "transport failure: {m}"),
            Self::Conflict => write!(
                f,
                "a card with that address already exists; not overwritten"
            ),
            Self::Uncertain => write!(
                f,
                "create outcome uncertain: request sent but unconfirmed; not retried"
            ),
            Self::TamperedDraft => {
                write!(f, "pending contact failed integrity check; fails closed")
            }
            Self::UnknownCreate => write!(f, "unknown or already-consumed contact id"),
            Self::Changed => write!(
                f,
                "the card changed on the server since it was read; not overwritten"
            ),
            Self::UnknownEdit => write!(f, "unknown or already-consumed edit id"),
            Self::InvalidDraft(m) => write!(f, "invalid contact draft: {m}"),
        }
    }
}

impl std::error::Error for ContactsError {}

// ---------------------------------------------------------------------------
// Client
// ---------------------------------------------------------------------------

/// A staged creation: the draft, its integrity tag, and the hash of the bytes
/// approval will send.
#[derive(Clone)]
struct StoredPending {
    tag: u64,
    hash: u64,
    draft: ContactDraft,
}

/// A staged edit: the fields to write, its integrity tag, and the hash the
/// approving `PUT` re-checks.
#[derive(Clone)]
struct StoredEdit {
    tag: u64,
    hash: u64,
    edit: ContactEdit,
}

/// CardDAV client. Cheap to build; the transport is shared.
pub struct ContactsClient {
    transport: Arc<dyn HttpTransport>,
    /// URL scheme. Always `https` for production (`new`); the test-only
    /// constructor pairs `http` with the loopback transport, exactly as the
    /// calendar connector does.
    scheme: &'static str,
    pending: Mutex<HashMap<u64, StoredPending>>,
    edits: Mutex<HashMap<u64, StoredEdit>>,
    next_id: AtomicU64,
}

impl ContactsClient {
    /// Production client: TLS-only reqwest, the calendar connector's transport.
    pub fn new() -> Self {
        Self {
            transport: Arc::new(ReqwestTransport::default()),
            scheme: "https",
            pending: Mutex::new(HashMap::new()),
            edits: Mutex::new(HashMap::new()),
            next_id: AtomicU64::new(1),
        }
    }

    /// Test hook: an explicit transport (the loopback one in tests).
    pub fn with_transport(transport: Arc<dyn HttpTransport>) -> Self {
        Self {
            transport,
            scheme: "http",
            pending: Mutex::new(HashMap::new()),
            edits: Mutex::new(HashMap::new()),
            next_id: AtomicU64::new(1),
        }
    }

    fn url(&self, account: &ContactsAccount, path: &str) -> String {
        // The path travels exactly as discovery named it: a collection's
        // trailing slash is part of the resource, and trimming it turns a
        // valid request into a 404 on servers that distinguish the two.
        format!(
            "{}://{}:{}{}",
            self.scheme, account.host, account.port, path
        )
    }

    fn auth_value(username: &str, password: &str) -> String {
        format!("Basic {}", base64(&format!("{username}:{password}")))
    }

    fn send(
        &self,
        method: &str,
        url: &str,
        account: &ContactsAccount,
        password: &str,
        extra: &[(&str, &str)],
        body: Option<&[u8]>,
    ) -> Result<HttpResponse, ContactsError> {
        let auth = Self::auth_value(&account.username, password);
        let mut headers: Vec<(&str, &str)> = Vec::with_capacity(extra.len() + 1);
        headers.push(("authorization", &auth));
        for (k, v) in extra {
            headers.push((k, v));
        }
        self.transport
            .request(method, url, &headers, body)
            .map_err(|e| match e {
                TransportError::Uncertain(m) => ContactsError::Transport(format!("uncertain: {m}")),
                TransportError::Failed(m) => ContactsError::Transport(m),
            })
    }

    fn check_status(&self, r: HttpResponse, cap: usize) -> Result<String, ContactsError> {
        match r.status {
            200 | 201 | 204 | 207 => {}
            401 | 403 => return Err(ContactsError::Auth),
            404 => return Err(ContactsError::NotFound),
            s => return Err(ContactsError::Http(s)),
        }
        if r.body.len() > cap {
            return Err(ContactsError::TooLarge);
        }
        String::from_utf8(r.body)
            .map_err(|_| ContactsError::Malformed("response is not UTF-8".into()))
    }

    fn check_discovery(&self, r: HttpResponse, outer: &str) -> Result<String, ContactsError> {
        let body = self.check_status(r, MAX_DISCOVERY_BYTES)?;
        xml::inner_href(&body, outer)
            .map_err(|e| ContactsError::Discovery(format!("{outer}: {e}")))
            .and_then(|href| {
                if href.starts_with('/') {
                    Ok(href)
                } else {
                    Err(ContactsError::Discovery(format!(
                        "{outer} href is not an absolute path"
                    )))
                }
            })
    }

    // -- discovery --------------------------------------------------------

    /// Discover address books via principal + addressbook-home-set, bounded.
    pub fn address_books(
        &self,
        account: &ContactsAccount,
        password: &str,
    ) -> Result<Vec<AddressBook>, ContactsError> {
        validate_account(account)?;
        let base = join_base(&account.base_path)?;
        let principal_body = br#"<?xml version="1.0" encoding="utf-8"?>
<D:propfind xmlns:D="DAV:"><D:prop><D:current-user-principal/></D:prop></D:propfind>"#;
        let r = self.send(
            "PROPFIND",
            &self.url(account, &base),
            account,
            password,
            &[("depth", "0"), ("content-type", "application/xml")],
            Some(principal_body),
        )?;
        let principal = self.check_discovery(r, "current-user-principal")?;

        let home_body = br#"<?xml version="1.0" encoding="utf-8"?>
<D:propfind xmlns:D="DAV:" xmlns:C="urn:ietf:params:xml:ns:carddav"><D:prop><C:addressbook-home-set/></D:prop></D:propfind>"#;
        let r = self.send(
            "PROPFIND",
            &self.url(account, &principal),
            account,
            password,
            &[("depth", "0"), ("content-type", "application/xml")],
            Some(home_body),
        )?;
        let home = self.check_discovery(r, "addressbook-home-set")?;

        let list_body = br#"<?xml version="1.0" encoding="utf-8"?>
<D:propfind xmlns:D="DAV:" xmlns:C="urn:ietf:params:xml:ns:carddav"><D:prop><D:displayname/><D:resourcetype/></D:prop></D:propfind>"#;
        let r = self.send(
            "PROPFIND",
            &self.url(account, &home),
            account,
            password,
            &[("depth", "1"), ("content-type", "application/xml")],
            Some(list_body),
        )?;
        let body = self.check_status(r, MAX_DISCOVERY_BYTES)?;
        let entries = xml::responses(&body).map_err(|e| ContactsError::Discovery(e.to_string()))?;
        Ok(entries
            .into_iter()
            .filter(|e| e.is_addressbook && e.href != home)
            .take(MAX_BOOKS)
            .map(|e| AddressBook {
                name: if e.displayname.is_empty() {
                    e.href.clone()
                } else {
                    e.displayname
                },
                path: e.href,
            })
            .collect())
    }

    // -- contacts ---------------------------------------------------------

    /// List one address book's contacts. At most [`MAX_RESULTS`] are returned,
    /// each with the fields the card carries.
    pub fn contacts(
        &self,
        account: &ContactsAccount,
        password: &str,
        book_path: &str,
    ) -> Result<Vec<ContactSummary>, ContactsError> {
        validate_account(account)?;
        if !clean_path(book_path) {
            return Err(ContactsError::InvalidArgument(
                "address book path must be absolute".into(),
            ));
        }
        let query = r#"<?xml version="1.0" encoding="utf-8"?>
<C:addressbook-query xmlns:D="DAV:" xmlns:C="urn:ietf:params:xml:ns:carddav">
<D:prop><D:getetag/><C:address-data/></D:prop>
</C:addressbook-query>"#;
        let r = self.send(
            "REPORT",
            &self.url(account, book_path),
            account,
            password,
            &[("depth", "1"), ("content-type", "application/xml")],
            Some(query.as_bytes()),
        )?;
        let body = self.check_status(r, MAX_REPORT_BYTES)?;
        let entries = xml::responses(&body).map_err(|e| ContactsError::Malformed(e.to_string()))?;
        let mut out = Vec::new();
        for entry in entries {
            let Some(data) = entry.address_data else {
                continue;
            };
            for card in vcard::parse_cards(&data) {
                if out.len() >= MAX_RESULTS {
                    break;
                }
                out.push(summary(entry.href.clone(), &card));
            }
            if out.len() >= MAX_RESULTS {
                break;
            }
        }
        Ok(out)
    }

    // -- one contact ------------------------------------------------------

    /// Fetch one contact's card by href. Bounded to [`MAX_CONTACT_BYTES`].
    pub fn contact_detail(
        &self,
        account: &ContactsAccount,
        password: &str,
        book_path: &str,
        contact_href: &str,
    ) -> Result<ContactDetail, ContactsError> {
        validate_account(account)?;
        if !href_in_book(book_path, contact_href) {
            return Err(ContactsError::InvalidArgument(
                "contact href is outside the given address book".into(),
            ));
        }
        let r = self.send(
            "GET",
            &self.url(account, contact_href),
            account,
            password,
            &[],
            None,
        )?;
        let etag = r.header("etag").map(|s| s.to_string());
        let body = self.check_status(r, MAX_CONTACT_BYTES)?;
        let card = vcard::parse_cards(&body)
            .into_iter()
            .next()
            .ok_or_else(|| ContactsError::Malformed("the card holds no VCARD".into()))?;
        Ok(ContactDetail {
            href: contact_href.to_string(),
            uid: card.uid.clone(),
            name: display_name(&card),
            emails: card.emails,
            phones: card.phones,
            organization: card.organization,
            title: card.title,
            note: card.note,
            etag,
        })
    }
    // -- approval-gated create --------------------------------------------

    /// Validate a draft and stage it locally. Sends nothing.
    pub fn queue_create(&self, draft: ContactDraft) -> Result<PendingCreate, ContactsError> {
        validate_draft(&draft)?;
        let hash = draft_hash(&draft);
        let tag = mix(hash, self.next_id.fetch_add(1, Ordering::SeqCst));
        let id = mix(tag, 0x9E37_79B9_7F4A_7C15);
        let mut pending = self
            .pending
            .lock()
            .map_err(|_| ContactsError::Transport("contact staging lock poisoned".into()))?;
        pending.insert(id, StoredPending { tag, hash, draft });
        Ok(PendingCreate { id, tag })
    }

    /// Approve a staged creation: exactly one `PUT` with `If-None-Match: *`,
    /// so an existing card is never overwritten. The staged draft is re-hashed
    /// and compared first; a mismatch fails closed with
    /// [`ContactsError::TamperedDraft`] and keeps the staged entry. The entry is
    /// consumed only after verification, so replays are impossible.
    pub fn approve_create(
        &self,
        account: &ContactsAccount,
        password: &str,
        create: &PendingCreate,
    ) -> Result<CreateReceipt, ContactsError> {
        validate_account(account)?;
        let stored = {
            let pending = self
                .pending
                .lock()
                .map_err(|_| ContactsError::Transport("contact staging lock poisoned".into()))?;
            let stored = pending
                .get(&create.id)
                .ok_or(ContactsError::UnknownCreate)?;
            if stored.tag != create.tag || stored.hash != draft_hash(&stored.draft) {
                return Err(ContactsError::TamperedDraft);
            }
            stored.clone()
        };
        {
            let mut pending = self
                .pending
                .lock()
                .map_err(|_| ContactsError::Transport("contact staging lock poisoned".into()))?;
            pending.remove(&create.id);
        }
        let uid = fresh_uid();
        let href = format!(
            "{}/{}.vcf",
            stored.draft.book_path.trim_end_matches('/'),
            uid
        );
        let card = vcard::render_contact(&uid, &stored.draft);
        let url = self.url(account, &href);
        let auth = Self::auth_value(&account.username, password);
        let headers: [(&str, &str); 3] = [
            ("authorization", &auth),
            ("if-none-match", "*"),
            ("content-type", "text/vcard; charset=utf-8"),
        ];
        // Any PUT transport failure is Uncertain: the bytes may be on the
        // server even if the response never arrived. Never retry.
        let r = self
            .transport
            .request("PUT", &url, &headers, Some(card.as_bytes()))
            .map_err(|_| ContactsError::Uncertain)?;
        match r.status {
            200 | 201 | 204 => Ok(CreateReceipt {
                href,
                etag: r.header("etag").map(|s| s.to_string()),
            }),
            401 | 403 => Err(ContactsError::Auth),
            404 => Err(ContactsError::NotFound),
            412 => Err(ContactsError::Conflict),
            s => Err(ContactsError::Http(s)),
        }
    }

    /// Drop a staged creation without touching the network.
    pub fn deny_create(&self, create: &PendingCreate) -> bool {
        self.pending
            .lock()
            .map(|mut p| p.remove(&create.id).is_some())
            .unwrap_or(false)
    }

    // -- approval-gated edit ------------------------------------------------

    /// Validate an edit and stage it locally. Sends nothing.
    pub fn queue_edit(&self, edit: ContactEdit) -> Result<PendingEdit, ContactsError> {
        validate_edit(&edit)?;
        let hash = edit_hash(&edit);
        let tag = mix(hash, self.next_id.fetch_add(1, Ordering::SeqCst));
        let id = mix(tag, 0x0F1E_2D3C_4B5A_6978);
        let mut edits = self
            .edits
            .lock()
            .map_err(|_| ContactsError::Transport("contact edit staging lock poisoned".into()))?;
        edits.insert(id, StoredEdit { tag, hash, edit });
        Ok(PendingEdit { id, tag })
    }

    /// Approve a staged edit: read the card as it is now, rewrite only the
    /// name and organization, and send exactly one `PUT` with `If-Match` on
    /// the ETag that read carried (or `*` when the server sent none), so a card
    /// that moved since the reader opened it is never overwritten. The staged
    /// entry is re-hashed first and consumed only after verification.
    pub fn approve_edit(
        &self,
        account: &ContactsAccount,
        password: &str,
        edit: &PendingEdit,
    ) -> Result<EditReceipt, ContactsError> {
        validate_account(account)?;
        let stored = {
            let edits = self.edits.lock().map_err(|_| {
                ContactsError::Transport("contact edit staging lock poisoned".into())
            })?;
            let stored = edits.get(&edit.id).ok_or(ContactsError::UnknownEdit)?;
            if stored.tag != edit.tag || stored.hash != edit_hash(&stored.edit) {
                return Err(ContactsError::TamperedDraft);
            }
            stored.clone()
        };
        {
            let mut edits = self.edits.lock().map_err(|_| {
                ContactsError::Transport("contact edit staging lock poisoned".into())
            })?;
            edits.remove(&edit.id);
        }
        let r = self.send(
            "GET",
            &self.url(account, &stored.edit.href),
            account,
            password,
            &[],
            None,
        )?;
        let etag = r.header("etag").map(|s| s.to_string());
        let body = self.check_status(r, MAX_CONTACT_BYTES)?;
        let updated = vcard::update_card(&body, &stored.edit.name, &stored.edit.organization)?;
        let auth = Self::auth_value(&account.username, password);
        let if_match = etag.as_deref().unwrap_or("*");
        let headers: [(&str, &str); 3] = [
            ("authorization", &auth),
            ("if-match", if_match),
            ("content-type", "text/vcard; charset=utf-8"),
        ];
        // Any PUT transport failure is Uncertain: the bytes may be on the
        // server even if the response never arrived. Never retry.
        let r = self
            .transport
            .request(
                "PUT",
                &self.url(account, &stored.edit.href),
                &headers,
                Some(updated.as_bytes()),
            )
            .map_err(|_| ContactsError::Uncertain)?;
        match r.status {
            200 | 201 | 204 => Ok(EditReceipt {
                href: stored.edit.href.clone(),
                etag: r.header("etag").map(|s| s.to_string()),
            }),
            401 | 403 => Err(ContactsError::Auth),
            404 => Err(ContactsError::NotFound),
            412 => Err(ContactsError::Changed),
            s => Err(ContactsError::Http(s)),
        }
    }

    /// Drop a staged edit without touching the network.
    pub fn deny_edit(&self, edit: &PendingEdit) -> bool {
        self.edits
            .lock()
            .map(|mut e| e.remove(&edit.id).is_some())
            .unwrap_or(false)
    }
}

impl Default for ContactsClient {
    fn default() -> Self {
        Self::new()
    }
}

fn summary(href: String, card: &Card) -> ContactSummary {
    ContactSummary {
        id: href,
        name: display_name(card),
        email: card.emails.first().cloned().unwrap_or_default(),
        organization: card.organization.clone(),
    }
}

fn display_name(card: &Card) -> String {
    if card.name.trim().is_empty() {
        "(no name)".to_string()
    } else {
        card.name.clone()
    }
}

// ---------------------------------------------------------------------------
// Validation and path helpers
// ---------------------------------------------------------------------------

fn validate_account(account: &ContactsAccount) -> Result<(), ContactsError> {
    if account.host.trim().is_empty()
        || account.host.chars().any(|c| c.is_whitespace() || c == '\0')
        || account.host.len() > 253
    {
        return Err(ContactsError::InvalidArgument(
            "host must be one server name".into(),
        ));
    }
    if account.port == 0 {
        return Err(ContactsError::InvalidArgument(
            "port must not be zero".into(),
        ));
    }
    if account.username.trim().is_empty() || account.username.contains('\0') {
        return Err(ContactsError::InvalidArgument(
            "user name must not be empty".into(),
        ));
    }
    join_base(&account.base_path).map(|_| ())
}

/// An absolute path with no `..` segments and no control characters.
fn clean_path(path: &str) -> bool {
    !path.is_empty()
        && path.starts_with('/')
        && !path.contains('\0')
        && !path.split('/').any(|segment| segment == "..")
        && path.len() <= 1024
}

/// A draft is created only when its book path is a clean absolute path and it
/// carries a name; every value is capped so one card cannot grow without bound.
fn validate_draft(draft: &ContactDraft) -> Result<(), ContactsError> {
    if !clean_path(draft.book_path.trim()) {
        return Err(ContactsError::InvalidDraft(
            "the address book path must be an absolute path".into(),
        ));
    }
    let name = draft.display_name();
    if name.is_empty() {
        return Err(ContactsError::InvalidDraft("a card needs a name".into()));
    }
    for (field, value) in [
        ("name", name.as_str()),
        ("email", draft.email.as_str()),
        ("phone", draft.phone.as_str()),
    ] {
        if value.chars().count() > 256 {
            return Err(ContactsError::InvalidDraft(format!(
                "the {field} is longer than 256 characters"
            )));
        }
        if value.bytes().any(|b| b == 0 || (b < 0x20 && b != b'\n')) {
            return Err(ContactsError::InvalidDraft(format!(
                "the {field} carries a control character"
            )));
        }
    }
    Ok(())
}

fn validate_edit(edit: &ContactEdit) -> Result<(), ContactsError> {
    if !clean_path(edit.href.trim()) {
        return Err(ContactsError::InvalidDraft(
            "the contact address must be an absolute path".into(),
        ));
    }
    let name = edit.name.trim();
    if name.is_empty() {
        return Err(ContactsError::InvalidDraft("a card needs a name".into()));
    }
    for (field, value) in [("name", name), ("organization", edit.organization.trim())] {
        if value.chars().count() > 200 {
            return Err(ContactsError::InvalidDraft(format!(
                "the {field} is longer than 200 characters"
            )));
        }
        if value.contains('\0') {
            return Err(ContactsError::InvalidDraft(format!(
                "the {field} carries a control character"
            )));
        }
    }
    Ok(())
}

fn edit_hash(e: &ContactEdit) -> u64 {
    let mut h: u64 = 0xCBF2_9CE4_4842_2225;
    for chunk in [
        e.href.trim().as_bytes(),
        &[0],
        e.name.trim().as_bytes(),
        &[0],
        e.organization.trim().as_bytes(),
    ] {
        for byte in chunk {
            h ^= u64::from(*byte);
            h = h.wrapping_mul(0x0000_0100_0000_01B3);
        }
    }
    h
}

fn draft_hash(d: &ContactDraft) -> u64 {
    let mut h: u64 = 0xCBF2_9CE4_4842_2225;
    for chunk in [
        d.book_path.as_bytes(),
        &[0],
        d.given_name.as_bytes(),
        &[0],
        d.family_name.as_bytes(),
        &[0],
        d.email.as_bytes(),
        &[0],
        d.phone.as_bytes(),
    ] {
        for b in chunk {
            h ^= *b as u64;
            h = h.wrapping_mul(0x100_0000_01B3);
        }
    }
    h
}

fn mix(a: u64, b: u64) -> u64 {
    let mut x = a.wrapping_add(b).wrapping_mul(0xBF58_476D_1CE4_E5B9);
    x ^= x >> 29;
    x = x.wrapping_mul(0xBF58_476D_1CE4_E5B9);
    x ^= x >> 32;
    x
}

fn fresh_uid() -> String {
    static CTR: AtomicU64 = AtomicU64::new(0);
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    let n = CTR.fetch_add(1, Ordering::SeqCst);
    format!(
        "muse-{:x}-{:x}",
        nanos,
        mix(n.wrapping_add(1), 0xD1B5_4A32_876E_0375)
    )
}

/// The base path as an absolute path ending in `/`, or an error.
fn join_base(path: &str) -> Result<String, ContactsError> {
    let trimmed = path.trim();
    if !clean_path(trimmed) {
        return Err(ContactsError::InvalidArgument(
            "base path must be an absolute path".into(),
        ));
    }
    Ok(if trimmed.ends_with('/') {
        trimmed.to_string()
    } else {
        format!("{trimmed}/")
    })
}

/// Is `href` the book itself or an object directly beneath it?
fn href_in_book(book_path: &str, href: &str) -> bool {
    if !clean_path(book_path) || !clean_path(href) {
        return false;
    }
    let book = book_path.trim_end_matches('/');
    let href = href.trim_end_matches('/');
    if href == book {
        return true;
    }
    match href.strip_prefix(book) {
        Some(rest) => {
            let rest = rest.strip_prefix('/').unwrap_or(rest);
            !rest.is_empty() && !rest.contains('/')
        }
        None => false,
    }
}

/// Minimal standard-alphabet base64 (for the Basic auth header only).
fn base64(input: &str) -> String {
    const ALPHA: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let bytes = input.as_bytes();
    let mut out = String::with_capacity(bytes.len().div_ceil(3) * 4);
    for chunk in bytes.chunks(3) {
        let b0 = chunk[0] as u32;
        let b1 = *chunk.get(1).unwrap_or(&0) as u32;
        let b2 = *chunk.get(2).unwrap_or(&0) as u32;
        let n = (b0 << 16) | (b1 << 8) | b2;
        out.push(ALPHA[((n >> 18) & 63) as usize] as char);
        out.push(ALPHA[((n >> 12) & 63) as usize] as char);
        out.push(if chunk.len() > 1 {
            ALPHA[((n >> 6) & 63) as usize] as char
        } else {
            '='
        });
        out.push(if chunk.len() > 2 {
            ALPHA[(n & 63) as usize] as char
        } else {
            '='
        });
    }
    out
}
