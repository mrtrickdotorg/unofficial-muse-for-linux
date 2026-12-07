//! Generic CardDAV connector: discovery, contact listing and one contact.
//!
//! * No OAuth. HTTP Basic over TLS only, through the same transport the
//!   calendar connector uses ([`muse_calendar::ReqwestTransport`]).
//! * Passwords are `&str` per call: never stored, never logged, never
//!   embedded in errors, and never part of [`ContactsAccount`].
//! * Two writes, both approval-gated: [`ContactsClient::queue_create`] /
//!   [`ContactsClient::approve_create`] stage then PUT one new card with
//!   `If-None-Match: *`, and [`ContactsClient::queue_edit`] /
//!   [`ContactsClient::approve_edit`] stage then PUT an edited card with
//!   `If-Match` on the ETag its own read returned. There is no delete path.
//!
//! CardDAV is CalDAV's sibling: discovery walks `current-user-principal` →
//! `addressbook-home-set`, listing is an `addressbook-query` REPORT, and one
//! contact is a `GET` of its `.vcf`.

mod client;
mod vcard;
mod xml;

pub use client::{
    AddressBook, ContactDetail, ContactDraft, ContactEdit, ContactSummary, ContactsAccount,
    ContactsClient, ContactsError, CreateReceipt, EditReceipt, PendingCreate, PendingEdit,
    MAX_CONTACT_BYTES, MAX_RESULTS,
};
pub use muse_calendar::LoopbackTransport;
