//! Generic CardDAV connector: discovery, contact listing and one contact.
//!
//! * No OAuth. HTTP Basic over TLS only, through the same transport the
//!   calendar connector uses ([`muse_calendar::ReqwestTransport`]).
//! * Passwords are `&str` per call: never stored, never logged, never
//!   embedded in errors, and never part of [`ContactsAccount`].
//! * One write, approval-gated: [`ContactsClient::queue_create`] stages a
//!   vCard locally and sends nothing, and only [`ContactsClient::approve_create`]
//!   issues the single `PUT` of exactly the staged bytes. There is no update
//!   or delete path, so a card is never overwritten.
//!
//! CardDAV is CalDAV's sibling: discovery walks `current-user-principal` →
//! `addressbook-home-set`, listing is an `addressbook-query` REPORT, and one
//! contact is a `GET` of its `.vcf`.

mod client;
mod vcard;
mod xml;

pub use client::{
    AddressBook, ContactDetail, ContactDraft, ContactSummary, ContactsAccount, ContactsClient,
    ContactsError, CreateReceipt, PendingCreate, MAX_CONTACT_BYTES, MAX_RESULTS,
};
pub use muse_calendar::LoopbackTransport;
